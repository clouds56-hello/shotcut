//! Temporary, cut-bound frame checks. A page covers at most ten seconds.
//! An input spanning several shots is decoded once per page. Each cue
//! belongs to the shot containing the first frame of the change.
use super::*;
use std::{
  collections::{BTreeMap, VecDeque},
  sync::OnceLock,
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct PageKey {
  subject: Subject,
  first: u64,
}

#[derive(Clone, Debug, Serialize)]
pub(in crate::review) struct Cue {
  pub start_ms: u64,
  pub end_ms: u64,
  pub before_ms: u64,
  pub after_ms: u64,
  pub frame_count: usize,
  pub region: [f32; 4],
  pub kind: &'static str,
  pub peak: f32,
}

impl Cue {
  pub(super) fn of(span: &Span, change: &continuity::Change) -> Self {
    Self {
      start_ms: span.sample_time(change.frames.start),
      end_ms: span.sample_time(change.frames.end),
      before_ms: span.sample_time(change.frames.start - 1),
      after_ms: span.sample_time(change.frames.end),
      frame_count: change.frames.len(),
      region: change.region,
      kind: if change.transparent {
        "transparent"
      } else {
        "return"
      },
      peak: change.peak,
    }
  }
}

struct Segment {
  range: Range<u64>,
  pages: Vec<PageKey>,
}

struct Page {
  span: Span,
  // Do not retain decoded pictures or the per-frame plot in this cache.
  result: Option<Result<Vec<Cue>, ()>>,
}

#[derive(Default)]
pub(in crate::review) struct Checks {
  rows: BTreeMap<usize, BTreeMap<usize, Segment>>,
  pages: HashMap<PageKey, Page>,
  pending: VecDeque<PageKey>,
  // The board, each thumbnail and the socket share a snapshot. Reading
  // playback state should not walk every input or allocate cue lists.
  summary: OnceLock<Summary>,
}

#[derive(Default)]
struct Summary {
  rows: BTreeMap<usize, Totals>,
  totals: Totals,
}

#[derive(Default, Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub(in crate::review) struct Totals {
  pub inputs: usize,
  pub ready: usize,
  pub unavailable: usize,
  pub pending: usize,
  pub changes: usize,
  pub transparent: usize,
}

#[derive(Default)]
pub(in crate::review) struct Checked<'a> {
  pub pending: bool,
  pub unavailable: bool,
  pub cues: Vec<&'a Cue>,
}

impl Checked<'_> {
  pub fn status(&self) -> &'static str {
    if self.pending {
      "scanning"
    } else if self.unavailable {
      "unavailable"
    } else {
      "ready"
    }
  }
}

impl Totals {
  pub fn merge(&mut self, other: &Totals) {
    self.inputs += other.inputs;
    self.ready += other.ready;
    self.pending += other.pending;
    self.unavailable += other.unavailable;
    self.changes += other.changes;
    self.transparent += other.transparent;
  }

  fn add(&mut self, item: &Checked<'_>) {
    self.inputs += 1;
    if item.pending {
      self.pending += 1;
    } else if item.unavailable {
      self.unavailable += 1;
    } else {
      self.ready += 1;
    }
    self.changes += item.cues.len();
    self.transparent += item.cues.iter().filter(|c| c.kind == "transparent").count();
  }
}

impl Checks {
  pub fn busy(&self) -> bool {
    !self.pending.is_empty()
  }

  pub fn include(
    &mut self,
    row: usize,
    slot: usize,
    shot_id: &str,
    placement: Option<&str>,
    full: Range<u64>,
    range: Range<u64>,
  ) {
    let subject = placement.map_or_else(
      || Subject::Primary(shot_id.to_owned()),
      |id| Subject::Placement(id.to_owned()),
    );
    self.add(row, slot, subject, full, range)
  }

  fn add(
    &mut self,
    row: usize,
    slot: usize,
    subject: Subject,
    full: Range<u64>,
    range: Range<u64>,
  ) {
    self.summary.take();
    let mut at = range.start;
    let mut pages = Vec::new();
    while let Some(span) = Span::at(full.clone(), at, Mode::Continuity) {
      if span.time(0) >= range.end {
        break;
      }
      let next = span.next_ms;
      let key = PageKey {
        subject: subject.clone(),
        first: span.frames.start,
      };
      self.pages.entry(key.clone()).or_insert_with(|| {
        self.pending.push_back(key.clone());
        Page { span, result: None }
      });
      pages.push(key);
      let Some(t) = next.filter(|&t| t > at && t < range.end) else {
        break;
      };
      at = t;
    }
    self
      .rows
      .entry(row)
      .or_default()
      .insert(slot, Segment { range, pages });
  }

  pub fn mark_unavailable(&mut self, row: usize, slot: usize, range: Range<u64>) {
    self.summary.take();
    self.rows.entry(row).or_default().insert(
      slot,
      Segment {
        range,
        pages: Vec::new(),
      },
    );
  }

  pub fn refresh(&mut self, row: usize) {
    if let Some(segments) = self.rows.get(&row) {
      self.summary.take();
      for key in segments.values().flat_map(|item| &item.pages) {
        if let Some(page) = self.pages.get_mut(key)
          && page.result.take().is_some()
        {
          self.pending.push_back(key.clone());
        }
      }
    }
  }

  pub fn stop(&mut self) {
    // A tick covers a whole shot. Never show it for just the inputs that
    // happened to finish first. Completed pages are reusable on restart.
    self.summary.take();
    self.rows.retain(|_, row| {
      row
        .values()
        .flat_map(|item| &item.pages)
        .all(|key| self.pages[key].result.is_some())
    });
    for key in self.pending.drain(..) {
      self.pages.remove(&key);
    }
  }

  fn target(&self, picture: &Arc<()>) -> Option<Target> {
    let key = self.pending.front()?;
    Some(Target {
      subject: key.subject.clone(),
      picture: picture.clone(),
      mode: Mode::Continuity,
      span: self.pages.get(key)?.span.clone(),
    })
  }

  fn finish(&mut self, target: &Target, result: Result<Readings, String>) {
    let Some(key) = self.pending.front() else {
      return;
    };
    if key.subject != target.subject || key.first != target.span.frames.start {
      return;
    }
    let page = self.pages.get_mut(key).expect("pending page");
    page.result = Some(
      result
        .ok()
        .and_then(|reading| reading.report)
        .map(|report| {
          report
            .changes
            .iter()
            .map(|change| Cue::of(&page.span, change))
            .collect()
        })
        .ok_or(()),
    );
    self.pending.pop_front();
    self.summary.take();
  }

  fn read<'a>(&'a self, segment: &'a Segment) -> Checked<'a> {
    let mut item = Checked {
      unavailable: segment.pages.is_empty(),
      ..Default::default()
    };
    for key in &segment.pages {
      match &self.pages[key].result {
        None => item.pending = true,
        Some(Err(())) => item.unavailable = true,
        Some(Ok(cues)) => item.cues.extend(
          cues
            .iter()
            .filter(|cue| segment.range.contains(&cue.start_ms)),
        ),
      }
    }
    item
  }

  pub fn input(&self, row: usize, slot: usize) -> Option<Checked<'_>> {
    Some(self.read(self.rows.get(&row)?.get(&slot)?))
  }

  fn summary(&self) -> &Summary {
    self.summary.get_or_init(|| {
      let mut snapshot = Summary::default();
      for (row, _, item) in self.entries() {
        snapshot.rows.entry(row).or_default().add(&item);
        snapshot.totals.add(&item);
      }
      snapshot
    })
  }

  pub fn row(&self, row: usize) -> Option<Totals> {
    self.summary().rows.get(&row).copied()
  }

  pub fn entries(&self) -> impl Iterator<Item = (usize, usize, Checked<'_>)> {
    self.rows.iter().flat_map(move |(&row, inputs)| {
      inputs
        .iter()
        .map(move |(&slot, segment)| (row, slot, self.read(segment)))
    })
  }

  pub fn count(&self) -> usize {
    self.rows.len()
  }

  pub fn rows(&self) -> impl Iterator<Item = (usize, Totals)> + '_ {
    self.summary().rows.iter().map(|(&r, &t)| (r, t))
  }

  pub fn totals(&self) -> Totals {
    self.summary().totals
  }
}

impl Review {
  fn queued_picture(&self, picture: &Arc<()>) -> bool {
    let matches =
      |t: &tape::SourceTape| Arc::ptr_eq(t.picture_token(), picture) && t.checks().busy();
    matches(&self.tape) || self.tabs.values().any(|tab| matches(&tab.tape))
  }

  // One background decoder for all tabs. Checks stay on their own tape.
  // If playback needs it, drop this page and start it again after pausing.
  pub(in crate::review) fn pump_checks(&mut self, cx: &mut Context<Self>) {
    if self.snapshot.playing {
      self.inspections.batch = None;
      return;
    }
    if let Some(scan) = &self.inspections.batch {
      if self.queued_picture(&scan.target.picture) {
        return;
      }
      self.inspections.batch = None;
    }
    if self
      .inspections
      .visible
      .as_ref()
      .is_some_and(|s| s.result.is_none())
    {
      return;
    }
    let candidate = |t: &tape::SourceTape| t.checks().target(t.picture_token());
    let next = candidate(&self.tape)
      .map(|target| (None, target))
      .or_else(|| {
        self
          .tabs
          .iter()
          .find_map(|(id, tab)| candidate(&tab.tape).map(|target| (Some(id.to_owned()), target)))
      });
    if let Some((parked, target)) = next {
      self.launch_scan(target, parked.as_deref(), Owner::Batch, cx);
    }
  }

  pub(super) fn finish_check(
    &mut self,
    target: &Target,
    result: Result<Readings, String>,
    cx: &mut Context<Self>,
  ) {
    let current = std::iter::once(&mut self.tape)
      .chain(self.tabs.values_mut().map(|tab| &mut tab.tape))
      .find(|t| Arc::ptr_eq(&target.picture, t.picture_token()));
    if let Some(tape) = current {
      tape.checks_mut().finish(target, result);
    }
    self.pump_checks(cx);
    cx.notify();
  }

  pub(in crate::review) fn cancel_checks(
    &mut self,
    parked: Option<&str>,
    clear: bool,
    cx: &mut Context<Self>,
  ) {
    let picture = self.edit_view(parked).tape.picture_token();
    if self
      .inspections
      .batch
      .as_ref()
      .is_some_and(|scan| Arc::ptr_eq(&scan.target.picture, picture))
    {
      self.inspections.batch = None;
    }
    let checks = self.edit_tape_mut(parked).1.checks_mut();
    if clear {
      *checks = Checks::default()
    } else {
      checks.stop();
    }
    self.pump_checks(cx);
    cx.notify();
  }

  pub(in crate::review) fn checks_status(&self, tape: &tape::SourceTape) -> &'static str {
    let checks = tape.checks();
    if checks.busy() {
      if self.snapshot.playing {
        "deferred"
      } else if self
        .inspections
        .batch
        .as_ref()
        .is_some_and(|s| Arc::ptr_eq(&s.target.picture, tape.picture_token()))
      {
        "scanning"
      } else {
        "queued"
      }
    } else if checks.rows.is_empty() {
      "idle"
    } else {
      "ready"
    }
  }
}

#[cfg(test)]
mod tests;
