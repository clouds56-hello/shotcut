//! A sequence lists placements, including repeated uses of a single shot.
//! Keep it separate from the searchable collection of unique shot objects.
use crate::model::Model;
use gpui::{ScrollStrategy, UniformListScrollHandle, point, px};
use review_core::{Cut, Id, Project, ShotFeature, ShotOverview, ShotSetup, Time, Timing};
use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShotSide {
  A,
  #[default]
  B,
}

impl ShotSide {
  pub fn primary(m: &Model) -> Self {
    if m.reference_only() { Self::A } else { Self::B }
  }

  pub fn named(self) -> &'static str {
    match self {
      Self::A => "A",
      Self::B => "B",
    }
  }
}

/// Frame inputs are a closer look at the displayed picture. Closing
/// that inspection should take the reader back to the same list.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum BrowserPage {
  #[default]
  Collections,
  Order(ShotSide),
  Inputs(Option<ShotSide>),
}

impl BrowserPage {
  pub fn inputs(self) -> bool {
    matches!(self, Self::Inputs(_))
  }
  pub fn order(self) -> Option<ShotSide> {
    match self {
      Self::Order(side) | Self::Inputs(Some(side)) => Some(side),
      _ => None,
    }
  }
  pub fn set_inputs(&mut self, open: bool) {
    *self = if open {
      Self::Inputs(self.order())
    } else {
      self.order().map_or(Self::Collections, Self::Order)
    };
  }
}

pub struct ShotList<'a> {
  pub side: ShotSide,
  pub sequence: &'a Id,
  project: &'a Project,
  pub cuts: &'a [Cut],
  pub overview: &'a ShotOverview,
  pub active: Option<usize>,
  step: Time,
}

#[derive(Serialize)]
pub struct Card<'a> {
  pub number: usize,
  pub placement: &'a Id,
  pub shot: &'a Id,
  pub name: &'a str,
  pub start: Time,
  pub duration: Time,
  pub at: Time,
  pub local: Time,
  pub zoom: Option<f64>,
  pub setup: &'a ShotSetup,
  #[serde(flatten)]
  pub timing: Option<Timing>,
}

impl<'a> ShotList<'a> {
  pub fn open(m: &'a Model, side: ShotSide) -> Option<Self> {
    let sequence = m.sequence.as_ref()?;
    let project = match side {
      ShotSide::A if m.shared_timeline() && !m.preview_pair() => &m.reference.as_ref()?.project,
      ShotSide::B if !m.reference_only() => &m.project,
      _ => return None,
    };
    let cuts = project.cut_list(sequence).ok()?;
    let cut = if side == ShotSide::primary(m) {
      m.timeline_cut()
    } else {
      project.cut_at(sequence, m.at).ok()
    };
    let active = cut.and_then(|c| project.shot_position(sequence, &c.placement));
    let step = project.sequence(sequence).ok()?.frame_duration;
    Some(Self {
      side,
      sequence,
      project,
      cuts,
      overview: project.shot_overview(sequence).ok()?,
      active,
      step,
    })
  }

  pub fn rows(&self, feature: Option<ShotFeature>) -> review_core::ShotRows<'a> {
    self.overview.rows(feature)
  }

  pub fn index(&self, placement: &Id) -> Option<usize> {
    self.project.shot_position(self.sequence, placement)
  }

  pub fn card(&self, index: usize) -> Option<Card<'a>> {
    let cut = self.cuts.get(index)?;
    let shot = self.project.shot(&cut.shot).ok()?;
    let at = poster(self.cuts, index, self.step);
    let local = at.sample_since(cut.span.start).ok()?;
    let zoom = self.project.camera_zoom_at(shot, local).ok();
    let timing = shot.timing(local).ok();
    Some(Card {
      number: index + 1,
      placement: &cut.placement,
      shot: &cut.shot,
      name: &self.project.get(&cut.shot).ok()?.name,
      start: cut.span.start,
      duration: cut.span.duration,
      at,
      local,
      zoom,
      setup: self.overview.setup(index)?,
      timing,
    })
  }
}

// Center the picture in the solo interval, clear of the fades on both
// sides. Prefer a frame of the output grid. A shorter insert still has
// a real instant, and two touching transitions have a single clean point.
fn poster(cuts: &[Cut], i: usize, step: Time) -> Time {
  let cut = &cuts[i];
  let start = i
    .checked_sub(1)
    .and_then(|j| cuts[j].span.end().ok())
    .unwrap_or(cut.span.start);
  let end = cuts
    .get(i + 1)
    .map_or_else(|| cut.span.end().unwrap_or(start), |c| c.span.start);
  step.middle_frame(start, end)
}

pub const CARD_HEIGHT: f32 = 75.;

type Top = (Id, usize, f32);

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Reading {
  pub side: ShotSide,
  sequence: Option<Id>,
  top: Option<Top>,
  unfiltered_top: Option<Top>,
  pub opened_hidden: bool,
  feature: Option<ShotFeature>,
}

#[derive(Default)]
pub struct OrderScroll {
  pub scroll: UniformListScrollHandle,
  pub visible: Range<usize>,
  pub manual: bool,
  pub feature: Option<ShotFeature>,
  pub choosing: bool,
  pub opened_hidden: bool,
  sequence: Option<Id>,
  side: ShotSide,
  centered: bool,
  top: Option<Top>,
  unfiltered_top: Option<Top>,
  restore: bool,
}

impl OrderScroll {
  pub(super) fn save(&self, side: ShotSide) -> Reading {
    Reading {
      side,
      sequence: self.sequence.clone(),
      top: self.top.clone(),
      unfiltered_top: self.unfiltered_top.clone(),
      feature: self.feature,
      opened_hidden: self.opened_hidden,
    }
  }

  pub(super) fn resume(&mut self, saved: Reading) {
    *self = Self {
      sequence: saved.sequence,
      side: saved.side,
      manual: saved.top.is_some(),
      top: saved.top,
      unfiltered_top: saved.unfiltered_top,
      feature: saved.feature,
      opened_hidden: saved.opened_hidden,
      restore: true,
      ..Default::default()
    };
  }

  pub fn filter(&mut self, feature: Option<ShotFeature>) {
    self.choosing = false;
    if self.feature == feature {
      return;
    }
    if self.feature.is_none() {
      self.unfiltered_top = self.top.take();
    }
    self.feature = feature;
    self.follow();
    self.scroll = Default::default();
    self.visible = 0..0;
    if feature.is_none() {
      self.top = self.unfiltered_top.take();
      self.manual = self.top.is_some();
      self.restore = self.manual;
    }
  }

  pub fn follow(&mut self) {
    self.manual = false;
    self.top = None;
    self.centered = false;
    self.restore = false;
  }

  /// Moving the playhead should never fight a reader who has scrolled
  /// away. On a reorder keep that reader's first placement in view.
  pub fn prepare(&mut self, list: &ShotList<'_>) {
    if self.sequence.as_ref() != Some(list.sequence) || self.side != list.side {
      let same_film = self.sequence.as_ref() == Some(list.sequence);
      *self = Self {
        feature: if same_film { self.feature } else { None },
        sequence: Some(list.sequence.clone()),
        side: list.side,
        opened_hidden: self.opened_hidden,
        ..Default::default()
      };
    }
    let rows = list.rows(self.feature);
    if rows.is_empty() {
      self.follow();
      self.visible = 0..0;
      return;
    }
    if self.manual {
      if let Some((ref placement, old, inset)) = self.top
        && (self.restore
          || rows
            .index(old)
            .is_none_or(|index| &list.cuts[index].placement != placement))
      {
        let i = list
          .index(placement)
          .and_then(|index| rows.row(index))
          .unwrap_or_else(|| old.min(rows.len() - 1));
        let inset = if (0. ..CARD_HEIGHT).contains(&inset) {
          inset
        } else {
          0.
        };
        let mut state = self.scroll.0.borrow_mut();
        state.deferred_scroll_to_item = None;
        state
          .base_handle
          .set_offset(point(px(0.), -px(i as f32 * CARD_HEIGHT + inset)));
      }
      let y = f32::from(-self.scroll.0.borrow().base_handle.offset().y).max(0.);
      let i = ((y / CARD_HEIGHT) as usize).min(rows.len() - 1);
      self.top = rows
        .index(i)
        .map(|index| (list.cuts[index].placement.clone(), i, y % CARD_HEIGHT));
    } else if let Some(i) = list.active.and_then(|index| rows.row(index)) {
      if self.centered {
        // The row can be clipped when the timeline grows, without any
        // change to the active placement. GPUI checks the new bounds
        // during layout. Nearest leaves fully visible rows untouched.
        self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
      } else {
        self.scroll.scroll_to_item_strict(i, ScrollStrategy::Center);
        self.centered = true;
      }
    }
    self.restore = false;
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use review_core::Span;

  fn cuts(spans: &[(u64, u64)]) -> Vec<Cut> {
    spans
      .iter()
      .enumerate()
      .map(|(i, &(start, end))| Cut {
        placement: format!("use-{i}").parse().unwrap(),
        shot: "repeated".parse().unwrap(),
        span: Span {
          start: Time::millis(start),
          duration: Time::millis(end - start),
        },
        transition: None,
      })
      .collect()
  }

  #[test]
  fn favor_a_frame_clear_of_both_joins() {
    let list = cuts(&[(0, 3100), (2500, 4000), (3810, 5000)]);
    let sample = |i| poster(&list, i, Time::millis(40));
    assert_eq!(sample(0), Time::millis(1240));
    assert_eq!(sample(1), Time::millis(3440));
    assert_eq!(sample(2), Time::millis(4480));
  }

  #[test]
  fn a_tiny_insert_still_has_its_own_picture() {
    let mid = |first, last| {
      poster(
        &cuts(&[(0, first), (90, 250), (last, 300)]),
        1,
        Time::millis(40),
      )
    };
    assert_eq!(mid(155, 162), Time::millis(160));
    assert_eq!(mid(141, 151), Time::millis(146));
    assert_eq!(mid(150, 150), Time::millis(150));
  }
}
