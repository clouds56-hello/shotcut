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
    let detail = if sections.is_empty()
      || (rows.len() <= TAPE_THUMBNAILS && rows.len() as f32 * 14. <= width)
    {
      Detail::Clips
    } else if sections.len() <= TAPE_THUMBNAILS && sections.len() as f32 * 9. <= width {
      Detail::Recordings
    } else {
      Detail::Samples
    };
    let height = match (compact, detail) {
      (true, Detail::Clips) => 21.,
      (false, Detail::Clips) => 37.,
      (true, _) => 28.,
      (false, _) => 40.,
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
    Self {
      detail,
      rows,
      sections,
      width,
      height,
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
        let tiles = if width < 6. {
          vec![]
        } else {
          grid
            .tiles(range.clone(), |time| time, cell)
            .unwrap_or_else(|| {
              let start = range.start.max(view.start());
              let end = range.end.min(view.end());
              vec![Tile {
                source_ms: start + (end - start) / 2,
                left: 0.,
                width,
              }]
            })
        };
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
