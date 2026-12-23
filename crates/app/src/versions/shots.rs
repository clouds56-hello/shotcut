//! Navigate a comparison by placement without replacing the component
//! list or changing the playhead when a different pair finishes loading.
use super::*;
use crate::library::ShotSide;
use review_core::{ChangedShot, ChangedUse, Time};

#[derive(Default)]
pub(super) struct FilmChanges {
  sequence: Option<Id>,
  job: Option<Job<ShotIndex>>,
  index: Option<ShotIndex>,
  error: Option<String>,
  selected: Option<(Id, ShotSide)>,
}

/// A deliberate inspection stays on this placement during playback.
/// Keep the previous list handle so that unfiltering restores the reader.
pub(super) struct ShotFilter {
  sequence: Id,
  placement: Id,
  prior: gpui::UniformListScrollHandle,
}

struct ShotIndex {
  rows: Vec<ChangedShot>,
  by_id: BTreeMap<Id, usize>,
}

impl ShotIndex {
  fn new(mut rows: Vec<ChangedShot>, changes: &[ComponentChange]) -> Self {
    // Keep the main camera near the top even if the scene contains
    // hundreds of affected inputs. Keep the original addresses and
    // preserve component order within each group.
    use review_core::Part;
    for row in &mut rows {
      let owner = |id: &Id| {
        [&row.before, &row.after]
          .into_iter()
          .flatten()
          .any(|side| &side.shot == id)
      };
      row.components.sort_by_key(|&i| {
        let at = &changes[i].at;
        if owner(&at.object) {
          match at.part {
            Part::Camera => 0,
            Part::Lens => 1,
            Part::Tracking | Part::Motion => 2,
            Part::TimeMap | Part::Post | Part::Grade => 3,
            _ => 4,
          }
        } else if matches!(
          at.part,
          Part::Placement | Part::PlacementSource | Part::Transition | Part::ShotOrder
        ) {
          5
        } else {
          6
        }
      });
    }
    let by_id = rows
      .iter()
      .enumerate()
      .map(|(i, s)| (s.placement.clone(), i))
      .collect();
    Self { rows, by_id }
  }
  fn row(&self, id: &Id) -> Option<&ChangedShot> {
    self.rows.get(*self.by_id.get(id)?)
  }
}

pub struct ShotLink<'a> {
  pub row: &'a ChangedShot,
  pub side: &'a ChangedUse,
  pub source: ShotSide,
  pub at: Time,
  pub active: bool,
}

impl<'a> ShotLink<'a> {
  fn new(m: &Model, row: &'a ChangedShot, choice: Option<ShotSide>) -> Option<Self> {
    let source = choice.unwrap_or_else(|| {
      if row.after.as_ref().is_some_and(|s| s.at.is_some()) {
        ShotSide::B
      } else {
        ShotSide::A
      }
    });
    let side = match source {
      ShotSide::A => row.before.as_ref()?,
      ShotSide::B => row.after.as_ref()?,
    };
    let center = side.at?;
    let current = if source == ShotSide::A {
      m.position(true)
        .and_then(Result::ok)
        .filter(|p| p.cut.placement == row.placement)
        .map(|p| p.at)
    } else {
      Some(m.at)
    };
    let here = current.filter(|&at| side.covers(at));
    Some(Self {
      row,
      side,
      source,
      at: here.unwrap_or(center),
      active: m.source.is_none()
        && here.is_some()
        && (source == ShotSide::A
          || m
            .timeline_cut()
            .is_some_and(|cut| cut.placement == row.placement)),
    })
  }
}

pub struct ShotCursor<'a> {
  pub target: ShotLink<'a>,
  pub previous: Option<ShotLink<'a>>,
  pub next: Option<ShotLink<'a>>,
  pub count: usize,
  pub index: usize,
}

impl FilmChanges {
  pub fn pending(&self) -> bool {
    self.job.is_some()
  }

  fn poll(&mut self) -> bool {
    let Some(result) = Job::take(&mut self.job) else {
      return false;
    };
    match result {
      Ok(index) => self.index = Some(index),
      Err(e) => self.error = Some(format!("{e:#}")),
    }
    true
  }

  fn cursor(&self, m: &Model, pinned: Option<&Id>) -> Option<ShotCursor<'_>> {
    let data = self.index.as_ref()?;
    let rows = &data.rows;
    let n = rows.len();
    if n == 0 {
      return None;
    }
    // A removal and its replacement can share exactly the same time.
    // Keep a deliberate visit to either side while both remain visible.
    let selected = self
      .selected
      .as_ref()
      .filter(|(id, _)| pinned.is_none_or(|p| p == id))
      .and_then(|(id, side)| {
        let i = *data.by_id.get(id)?;
        ShotLink::new(m, &rows[i], Some(*side))
          .filter(|l| l.active)
          .map(|l| (i, l))
      });
    let live = m
      .timeline_cut()
      .and_then(|cut| data.by_id.get(&cut.placement).copied());
    let old = m
      .position(true)
      .and_then(Result::ok)
      .and_then(|p| data.by_id.get(&p.cut.placement).copied())
      .filter(|&i| rows[i].destination().is_some_and(|(a, _, _)| a));
    let index = selected
      .as_ref()
      .map(|x| x.0)
      .or_else(|| pinned.and_then(|id| data.by_id.get(id).copied()))
      .or(live)
      .or(old)
      .unwrap_or_else(|| {
        let i = rows.partition_point(|row| {
          row
            .destination()
            .is_some_and(|(_, side, _)| side.span.start < m.at)
        });
        i.min(n - 1)
      });
    let link = |i: usize| ShotLink::new(m, &rows[i], None);
    Some(ShotCursor {
      target: selected.map(|x| x.1).or_else(|| link(index))?,
      previous: (n > 1).then(|| link((index + n - 1) % n)).flatten(),
      next: (n > 1).then(|| link((index + 1) % n)).flatten(),
      count: n,
      index,
    })
  }
}

impl Versions {
  // Compute only the film in use. Resetting a pair drops the receiver,
  // so the next snapshot cannot inherit a previous film's result.
  pub(super) fn follow_shots(&mut self, m: &Model) -> bool {
    if self.shot_filter.is_some() && !self.comparing() && self.filtered_placement(m).is_none() {
      self.drop_shot_filter();
    }
    let seq = self.available_sequence(m).filter(|_| !m.preview_pair());
    if seq == self.shots.sequence.as_ref() {
      if !self.shots.poll() {
        return false;
      }
      if self.shot_filter.is_some() {
        if self.filtered_changes(m).is_none() {
          self.drop_shot_filter();
        }
        self.reveal_focus(m);
      }
      return true;
    }
    self.shots = FilmChanges::default();
    if let (Some(sequence), Some(Pair(a, b))) = (seq, &self.pair) {
      let a = a.clone();
      let b = b.clone();
      let sequence = sequence.clone();
      let changes = self.comparison.rows.clone();
      self.shots.sequence = Some(sequence.clone());
      self.shots.job = Some(Job::start(move || {
        Ok(ShotIndex::new(
          a.changed_shots(&b, &sequence, &changes)?,
          &changes,
        ))
      }));
    }
    true
  }

  fn film_changes(&self, m: &Model) -> Option<&FilmChanges> {
    if self.proposal.is_some()
      || m.preview_pair()
      || self.busy()
      || self.shots.sequence.as_ref() != m.sequence.as_ref()
      || !self.pair.as_ref()?.matches(m)
    {
      return None;
    }
    self.shots.sequence.as_ref()?;
    Some(&self.shots)
  }

  /// The link leads to a known working placement. Count the whole
  /// comparison there, including differences that only exist in A.
  pub fn placement_changes(&self, m: &Model, placement: &Id) -> Option<usize> {
    if !self.current_comparison(m) {
      return None;
    }
    if self.comparison.rows.is_empty() {
      return Some(0);
    }
    let index = self.film_changes(m)?.index.as_ref()?;
    Some(index.row(placement).map_or(0, |row| row.components.len()))
  }

  pub fn shot_change_count(&self, m: &Model, placement: &Id, reference: bool) -> Option<usize> {
    let row = self.film_changes(m)?.index.as_ref()?.row(placement)?;
    let side = if reference {
      row.before.as_ref()?
    } else {
      row.after.as_ref()?
    };
    side.at.map(|_| row.components.len())
  }

  pub fn shot_cursor(&self, m: &Model) -> Option<ShotCursor<'_>> {
    self.film_changes(m)?.cursor(m, self.filtered_placement(m))
  }

  pub fn finding_shots(&self) -> bool {
    self.shots.pending() || self.comparing() || self.busy()
  }

  pub fn shot_error(&self, m: &Model) -> Option<&str> {
    self.film_changes(m)?.error.as_deref()
  }

  pub fn shot_target(
    &self,
    m: &Model,
    sequence: &Id,
    placement: &Id,
    choice: Option<ShotSide>,
  ) -> Result<ShotLink<'_>> {
    ensure!(
      m.sequence.as_ref() == Some(sequence),
      "The selected sequence changed"
    );
    let target = self
      .film_changes(m)
      .and_then(|s| s.index.as_ref())
      .and_then(|shots| shots.row(placement))
      .and_then(|row| ShotLink::new(m, row, choice))
      .context("Choose a shot in the current comparison")?;
    Ok(target)
  }

  pub fn remember_shot(&mut self, m: &Model, placement: Id, side: ShotSide) -> Result<()> {
    if let Some(filter) = &mut self.shot_filter
      && filter.placement != placement
    {
      filter.placement = placement.clone();
      self.focus(None, m)?;
      self.change_scroll = Default::default();
    }
    self.shots.selected = Some((placement, side));
    Ok(())
  }

  pub fn filtered_placement(&self, m: &Model) -> Option<&Id> {
    let pin = self.shot_filter.as_ref()?;
    (self.available_sequence(m) == Some(&pin.sequence) && !m.preview_pair())
      .then_some(&pin.placement)
  }

  pub(super) fn filtered_changes(&self, m: &Model) -> Option<&[usize]> {
    let id = self.filtered_placement(m)?;
    if self.shots.sequence.as_ref() != m.sequence.as_ref() {
      return None;
    }
    self
      .shots
      .index
      .as_ref()?
      .row(id)
      .map(|row| row.components.as_slice())
  }

  pub(super) fn drop_shot_filter(&mut self) {
    if let Some(pin) = self.shot_filter.take() {
      self.change_scroll = pin.prior;
    }
  }

  pub fn filter_shot(&mut self, m: &Model, sequence: Id, placement: Option<Id>) -> Result<()> {
    ensure!(
      m.sequence.as_ref() == Some(&sequence),
      "The selected sequence changed"
    );
    ensure!(self.proposal.is_none(), "Finish the update review first");
    if let Some(id) = &placement {
      self.shot_target(m, &sequence, id, None)?;
    }
    if self.filtered_placement(m) == placement.as_ref() {
      return Ok(());
    }
    self.focus(None, m)?;
    self.drop_shot_filter();
    if let Some(placement) = placement {
      self.shot_filter = Some(ShotFilter {
        sequence,
        placement,
        prior: std::mem::take(&mut self.change_scroll),
      });
    }
    Ok(())
  }

  pub(super) fn shots_status(&self, m: &Model) -> Option<Value> {
    let shots = self.film_changes(m)?;
    let entry = shots.cursor(m, self.filtered_placement(m)).map(|cursor| {
      let link = cursor.target;
      json!({
        "placement":link.row.placement,"shot":link.side.shot,"number":link.side.number,
        "side":link.source,"at":link.at,"active":link.active,
        "components":link.row.components.len(),
        "index":cursor.index,"previous":cursor.previous.map(|p| &p.row.placement),
        "next":cursor.next.map(|p|&p.row.placement)
      })
    });
    Some(json!({
      "sequence":shots.sequence,"count":shots.index.as_ref().map(|s|s.rows.len()),
      "pending":shots.pending(),"error":shots.error,"target":entry,
    }))
  }
}
