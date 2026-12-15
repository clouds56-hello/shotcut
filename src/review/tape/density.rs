//! Choose the amount of detail for the Clips tape without changing its clock.
//! Recording bands are contiguous runs, never a regrouping of the playlist.
use super::*;
use crate::{
  review::filmstrip::{FrameGrid, Tile},
  thumbnails::TAPE_THUMBNAILS,
};
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Detail {
  Clips,
  Recordings,
  Samples,
}

pub(super) struct Overview {
  pub detail: Detail,
  pub rows: Range<usize>,
  pub sections: Range<usize>,
  pub width: f32,
  pub height: f32,
  pub lane_height: f32,
  pub view: Viewport,
  pub lane: Lane,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Lane {
  None,
  Waveforms,
  Recordings,
  Ruler,
}

pub(super) struct Band {
  pub number: Option<usize>,
  pub rows: Range<usize>,
  pub range: Range<u64>,
  pub left: f32,
  pub width: f32,
  // The grid samples the tape clock. Resolve each time to a source frame
  // only after sampling, since a band can cross many disjoint source ranges.
  pub tiles: Vec<Tile>,
}

impl Overview {
  pub fn new(map: &TapeMap, view: Viewport, width: f32, compact: bool, audio: bool) -> Self {
    let rows = map.visible_entries(view.start(), view.end());
    let sections = match (
      map.recording_section(rows.start),
      rows
        .clone()
        .next_back()
        .and_then(|r| map.recording_section(r)),
    ) {
      (Some(first), Some(last)) => first.number..last.number + 1,
      _ => 0..0,
    };
    let clips_fit = |count: usize| count <= TAPE_THUMBNAILS && count as f32 * 14. <= width;
    let detail = if sections.is_empty() || clips_fit(rows.len()) {
      Detail::Clips
    } else if sections.len() <= TAPE_THUMBNAILS && sections.len() as f32 * 9. <= width {
      Detail::Recordings
    } else {
      Detail::Samples
    };
    let lane = if audio && rows.len() <= waveforms::MAX_VISIBLE {
      Lane::Waveforms
    } else if detail == Detail::Recordings && sections.len() > 1 {
      Lane::Recordings
    } else if audio {
      Lane::Ruler
    } else {
      Lane::None
    };
    let lane_height = match (lane, compact) {
      (Lane::None, _) => 0.,
      (Lane::Ruler, _) => lanes::RULER,
      (Lane::Waveforms, true) => 12.,
      (Lane::Waveforms, false) => 18.,
      (Lane::Recordings, true) => 17.,
      (Lane::Recordings, false) => 20.,
    };
    // Size the panel from the complete filtered tape. As the user zooms,
    // the filmstrip takes any space freed by shorter labels or waveforms.
    // Short tapes always have a single lane type and can stay compact.
    let height = if clips_fit(map.entries().len()) {
      if compact { 21. } else { 37. }
    } else {
      let total = if compact { 45. } else { 60. };
      total - lane_height
    };
    Self {
      detail,
      rows,
      sections,
      width,
      height,
      lane_height,
      view,
      lane,
    }
  }

  pub fn bands(&self, map: &TapeMap) -> Vec<Band> {
    let view = self.view;
    let cell = (self.height - 2.) * 16. / 9.;
    match self.detail {
      Detail::Clips => return vec![],
      Detail::Samples => {
        return vec![Band {
          number: None,
          rows: self.rows.clone(),
          range: view.start()..view.end(),
          left: 0.,
          width: self.width,
          tiles: FrameGrid::recording(view, 0, self.width, cell),
        }];
      }
      Detail::Recordings => {}
    }
    let mut grid = FrameGrid::new(view, self.width, TAPE_THUMBNAILS - self.sections.len());
    grid.fill_shots(self.height);
    let x = |time| (view.fraction(time) as f32 * self.width).round();
    self
      .sections
      .clone()
      .filter_map(|number| {
        let section = map.recording(number)?;
        let range = map.recording_range(&section);
        let left = x(range.start);
        let width = x(range.end) - left;
        if width < 1. {
          return None;
        }
        let tiles = grid.band(range.clone(), width, cell);
        Some(Band {
          number: Some(number),
          rows: section.first..section.next.unwrap_or(map.entries().len()),
          range,
          left,
          width,
          tiles,
        })
      })
      .collect()
  }
}
