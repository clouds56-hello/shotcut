//! History works on the snapshots shown in the monitor. Only an explicit
//! update review freezes the working side. Ordinary A/B follows the editor.
mod changes;
mod shots;
use crate::job::Job;
use crate::model::{Model, Reference, ReferenceSource};
use anyhow::{Context, Result, ensure};
use changes::Comparison;
pub use changes::{ChangeScope, SourceChange, SourceDifference};
pub(crate) use changes::{FrameChanges, FrameLevel};
use review_core::{
  Address, ChangeSource, ComponentChange, Id, Occurrence, Project, Resolution, Side,
};
use review_store::{HistoryInfo, RebasePlan, RebaseTarget, Snapshot};
use serde_json::{Value, json};
pub use shots::ShotLink;
use std::{
  collections::{BTreeMap, BTreeSet},
  sync::Arc,
};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Write {
  Undo,
  Redo,
  Update,
  Color,
}

impl Write {
  pub fn label(self) -> &'static str {
    match self {
      Self::Undo => "Undo",
      Self::Redo => "Redo",
      Self::Update => "Update working file",
      Self::Color => "Adjust color",
    }
  }
}

pub enum Loaded {
  Reference(Reference),
  Proposal(Box<RebasePlan>),
  Written(Box<Snapshot>, Write),
}

pub struct Proposal {
  pub target: RebaseTarget,
  pub published: Arc<Project>,
  pub combined: Option<Arc<Project>>,
  pub changes: Vec<ComponentChange>,
  pub unresolved: usize,
  pub problem: Option<String>,
  pub prior: Option<Reference>,
  pub show_combined: bool,
}

impl Proposal {
  pub fn new(plan: RebasePlan, previous: Option<Reference>) -> Self {
    let mut changes = plan.result.changes;
    // Stable order keeps the inspector still as conflicts are resolved.
    changes.sort_by_key(|change| match change.source {
      ChangeSource::Conflict => 0,
      ChangeSource::Published => 1,
      ChangeSource::Working => 2,
      ChangeSource::Both => 3,
    });
    Self {
      target: plan.target,
      published: Arc::new(plan.published),
      show_combined: plan.result.preview.is_some(),
      combined: plan.result.preview.map(Arc::new),
      changes,
      unresolved: plan.result.unresolved,
      problem: plan.result.problem,
      prior: previous,
    }
  }
  pub fn reference(&self) -> Reference {
    let combined = self.combined.as_ref().filter(|_| self.show_combined);
    Reference {
      source: ReferenceSource::Update {
        target: self.target.clone(),
        combined: combined.is_some(),
      },
      project: combined.unwrap_or(&self.published).clone(),
    }
  }
  pub fn resolutions(&self) -> Vec<Resolution> {
    self
      .changes
      .iter()
      .filter_map(|c| {
        Some(Resolution {
          at: c.at.clone(),
          take: c.choice?,
        })
      })
      .collect()
  }
}

pub struct Destination {
  pub usage: Occurrence,
  pub reference: bool,
  pub earlier: Option<review_core::Span>,
  /// Present only for a layer directly inside the taking shot.
  pub layer: Option<Id>,
}

impl Destination {
  /// A visit can target the placement removed from B or the surviving
  /// version on B. Both ranges matter when comparing a moved placement.
  pub fn covers(&self, m: &Model, reference: bool, at: Option<review_core::Time>) -> bool {
    if m.sequence.as_ref() != Some(&self.usage.sequence) {
      return false;
    }
    let Some(at) = at else { return false };
    let span = if self.reference == reference {
      self.usage.span
    } else if let Some(earlier) = self.earlier {
      earlier
    } else {
      return false;
    };
    span.local(at).ok().flatten().is_some()
  }
}

/// Match uses by placement and route. A moved placement has two start times
/// but one row. A deleted placement remains a first-class destination on A.
fn destinations(a: &Project, b: &Project, change: &ComponentChange) -> Result<Vec<Destination>> {
  let key = |u: &Occurrence| {
    (
      u.sequence.clone(),
      u.placement.clone(),
      u.shot.is_some(),
      u.post.clone(),
      u.grade.clone(),
      u.layers.clone(),
      u.layer_owners.clone(),
      u.binding.clone(),
    )
  };
  let mut previous = a
    .change_uses(change)?
    .into_iter()
    .map(|u| (key(&u), u))
    .collect::<BTreeMap<_, _>>();
  let mut entries = vec![];
  let mut seen = BTreeSet::new();
  for usage in b.change_uses(change)? {
    let k = key(&usage);
    if !seen.insert(k.clone()) {
      continue;
    }
    let earlier = previous.remove(&k).map(|u| u.span);
    let layer = usage.shot.as_ref().and_then(|shot| {
      let source = &b.shot(shot).ok()?.source;
      let object = &b.get(source).ok()?.object;
      let layer = usage.layers.first()?;
      (usage.post.is_none() && object.stage().is_some() && object.layer(layer).is_some())
        .then(|| layer.clone())
    });
    entries.push(Destination {
      usage,
      layer,
      reference: false,
      earlier,
    });
  }
  let mut removed = previous.into_values().collect::<Vec<_>>();
  removed.sort_by(|l, r| (&l.sequence, l.span.start).cmp(&(&r.sequence, r.span.start)));
  entries.extend(removed.into_iter().map(|usage| Destination {
    usage,
    layer: None,
    reference: true,
    earlier: None,
  }));
  Ok(entries)
}

struct Pair(Arc<Project>, Arc<Project>);
impl Pair {
  fn matches(&self, m: &Model) -> bool {
    m.reference
      .as_ref()
      .is_some_and(|r| Arc::ptr_eq(&r.project, &self.0))
      && Arc::ptr_eq(&m.project, &self.1)
  }
}

#[derive(Default)]
pub struct Versions {
  pub exports_open: bool,
  pub movie: crate::review::MovieSearch,
  pub export_scroll: gpui::UniformListScrollHandle,
  pub change_scroll: gpui::UniformListScrollHandle,
  pub proposal: Option<Proposal>,
  pub deferred: Option<Snapshot>,
  pub error: Option<String>,
  pub notice: Option<String>,
  pub writing: Option<Write>,
  load: Option<Job<Loaded>>,
  pair: Option<Pair>,
  compare: Option<Job<Comparison>>,
  comparison: Comparison,
  shots: shots::FilmChanges,
  shot_filter: Option<shots::ShotFilter>,
  scope: Option<ChangeScope>,
  pub focus: Option<Address>,
  links: Option<Job<Vec<Destination>>>,
  pub destinations: Vec<Destination>,
  pub usage_error: Option<String>,
}

pub fn updates(info: &HistoryInfo, base: Uuid) -> Vec<(Id, Uuid, usize)> {
  let mut depth = BTreeMap::from([(base, 0)]);
  // Revisions are returned in append order. A parent precedes its children.
  for r in &info.revisions {
    if let Some(count) = r.parent.and_then(|p| depth.get(&p)).copied() {
      depth.insert(r.id, count + 1);
    }
  }
  info
    .branches
    .iter()
    .filter_map(|(branch, head)| {
      let count = *depth.get(head)?;
      (count > 0).then(|| (branch.clone(), *head, count))
    })
    .collect()
}

impl Versions {
  pub fn start(
    &mut self,
    write: Option<Write>,
    task: impl FnOnce() -> Result<Loaded> + Send + 'static,
  ) -> Result<()> {
    ensure!(
      self.writing.is_none(),
      "Wait for the current working file change"
    );
    self.writing = write;
    self.notice = None;
    self.error = None;
    self.load = Some(Job::start(task));
    Ok(())
  }
  pub fn cancel_read(&mut self) -> Result<()> {
    ensure!(self.writing.is_none(), "Finishing the working file change");
    self.load = None;
    self.error = None;
    Ok(())
  }
  pub fn arrival(&mut self) -> Option<Result<Loaded>> {
    let result = Job::take(&mut self.load)?;
    self.writing = None;
    Some(result)
  }
  pub fn busy(&self) -> bool {
    self.load.is_some()
  }
  pub fn comparing(&self) -> bool {
    self.compare.is_some()
  }
  pub fn finding(&self) -> bool {
    self.links.is_some()
  }
  pub fn changes(&self) -> &[ComponentChange] {
    self
      .proposal
      .as_ref()
      .map_or(self.comparison.rows.as_ref(), |u| u.changes.as_slice())
  }
  pub fn stale(&self, m: &Model) -> Option<&'static str> {
    let u = self.proposal.as_ref()?;
    let token = self
      .deferred
      .as_ref()
      .map_or(m.status.token, |s| s.status.token);
    if token != u.target.token {
      return Some("The working file changed. These pictures are frozen.");
    }
    if m
      .info
      .as_ref()
      .and_then(|h| h.branches.get(&u.target.branch))
      != Some(&u.target.head)
    {
      return Some("The branch moved or disconnected. These pictures are frozen.");
    }
    None
  }
  pub fn resolve(
    &self,
    at: Address,
    take: Option<Side>,
  ) -> Result<(RebaseTarget, Vec<Resolution>)> {
    let u = self.proposal.as_ref().context("Open an update first")?;
    ensure!(
      u.changes
        .iter()
        .any(|c| c.at == at && c.source == ChangeSource::Conflict),
      "Choose a conflict in this review"
    );
    let mut resolutions = u.resolutions();
    resolutions.retain(|v| v.at != at);
    if let Some(take) = take {
      resolutions.push(Resolution { at, take });
    }
    Ok((u.target.clone(), resolutions))
  }

  pub fn focus(&mut self, at: Option<Address>, m: &Model) -> Result<()> {
    ensure!(
      at.as_ref()
        .is_none_or(|at| self.changes().iter().any(|c| c.at == *at)),
      "Choose a change in this comparison"
    );
    if at.is_none()
      && let Some(previous) = &self.focus
      && let Some(i) = self.change_list(m).iter().position(|c| &c.at == previous)
    {
      self
        .change_scroll
        .scroll_to_item(i, gpui::ScrollStrategy::Nearest);
    }
    self.focus = at;
    self.reveal_focus(m);
    self.load_destinations(m);
    Ok(())
  }

  pub fn load_destinations(&mut self, m: &Model) {
    self.destinations.clear();
    self.links = None;
    self.usage_error = None;
    if let Some(at) = &self.focus
      && let Some(change) = self.changes().iter().find(|c| c.at == *at).cloned()
    {
      let b = m.project.clone();
      let Some(a) = m.reference.as_ref().map(|r| r.project.clone()) else {
        return;
      };
      self.links = Some(Job::start(move || destinations(&a, &b, &change)));
    }
  }

  pub fn reset_pair(&mut self) {
    self.pair = None;
    self.compare = None;
    self.comparison = Comparison::default();
    self.shots = shots::FilmChanges::default();
    self.shot_filter = None;
    self.scope = None;
    self.change_scroll = Default::default();
    self.focus = None;
    self.destinations.clear();
    self.links = None;
    self.usage_error = None;
  }

  pub fn follow(&mut self, m: &Model, visible: bool) -> bool {
    let mut changed = false;
    if self.proposal.is_none() {
      let valid = self.pair.as_ref().is_some_and(|p| p.matches(m));
      if !valid && self.pair.is_some() {
        let filter = self.shot_filter.take();
        let focus = self.focus.take();
        let scope = self.scope;
        let scroll = std::mem::take(&mut self.change_scroll);
        self.reset_pair();
        self.shot_filter = filter;
        self.change_scroll = scroll;
        self.focus = focus;
        self.scope = scope;
        changed = true;
      }
      if !valid
        && (visible || !m.preview_pair())
        && let Some(reference) = &m.reference
      {
        let a = reference.project.clone();
        let b = m.project.clone();
        self.pair = Some(Pair(a.clone(), b.clone()));
        self.compare = Some(Job::start(move || Ok(Comparison::between(&a, &b))));
        changed = true;
      }
      if let Some(result) = Job::take(&mut self.compare) {
        match result {
          Ok(changes) => {
            self.comparison = changes;
            if let Some(at) = &self.focus
              && !self.changes().iter().any(|c| &c.at == at)
            {
              self.focus = None;
            }
            self.reveal_focus(m);
            self.load_destinations(m);
          }
          Err(e) => self.error = Some(e.to_string()),
        }
        changed = true;
      }
    }
    changed |= self.follow_shots(m);
    if let Some(result) = Job::take(&mut self.links) {
      match result {
        Ok(rows) => self.destinations = rows,
        Err(e) => self.usage_error = Some(e.to_string()),
      }
      changed = true;
    }
    changed
  }
  pub fn at_playhead(&self, m: &Model) -> Option<[bool; 2]> {
    if self.focus.is_none()
      || self.finding()
      || self.usage_error.is_some()
      || self.destinations.is_empty()
      || m.source.is_some()
    {
      return None;
    }
    Some([true, false].map(|a| {
      let at = m.position(a).and_then(Result::ok).map(|p| p.at);
      self.destinations.iter().any(|d| d.covers(m, a, at))
    }))
  }

  pub fn status(&self, m: &Model) -> Value {
    let plan = self.proposal.as_ref();
    let sequence = self.scoped_sequence(m);
    let list = self.change_list(m);
    json!({
      "pending":self.busy() || self.comparing() || self.finding()||self.shots.pending(),
      "shots":self.shots_status(m),
      "writing":self.writing.map(Write::label),
      "at_playhead":self.at_playhead(m).map(|[a,b]|json!({"a":a,"b":b})),
      "reference_destinations":self.destinations.iter().filter(|d|d.reference).count(),
      "scope_sequence":sequence,"scope_placement":self.filtered_placement(m),"list_count":list.len(),
      "count":self.changes().len(),"focus":self.focus,"destinations":self.destinations.len(),
      "error":self.error.as_ref().or(self.usage_error.as_ref()),"notice":self.notice,
      "target":plan.map(|p|&p.target),"unresolved":plan.map(|p|p.unresolved),
      "problem":plan.and_then(|p|p.problem.as_deref()),
      "combined":plan.map(|p|p.show_combined),
      "stale":self.stale(m),
      "waiting_generation":self.deferred.as_ref().map(|s|s.status.generation),
    })
  }
}
