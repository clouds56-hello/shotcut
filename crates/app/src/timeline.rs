//! Shared geometry for thumbnail scheduling, the playhead, and hit testing.
use crate::{model::Model, preview::Tile};
use anyhow::{Result, ensure};
use gpui::Window;
use review_core::{Id, Time};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
  pub zoom: f32,
  /// First visible position as a fraction of the whole sequence.
  pub start: f32,
}
impl Default for Viewport {
  fn default() -> Self {
    Self {
      zoom: 1.,
      start: 0.,
    }
  }
}

impl Viewport {
  pub fn new(zoom: f32, start: f32) -> Result<Self> {
    ensure!(
      (1.0..=256.).contains(&zoom) && start.is_finite(),
      "unsupported timeline zoom or position"
    );
    Ok(Self {
      zoom,
      start: start.clamp(0., 1. - 1. / zoom),
    })
  }
  pub fn centered(self, at: f32, factor: f32) -> Self {
    let zoom = (self.zoom * factor).clamp(1., 256.);
    Self::new(zoom, at - 0.5 / zoom).unwrap_or_default()
  }
  pub fn follow(&mut self, m: &Model) {
    let x = fraction(m);
    let offset = (x - self.start) * self.zoom;
    if !(0.0..=1.).contains(&offset) {
      *self = Self::new(self.zoom, x - 0.22 / self.zoom).unwrap_or_default();
    }
  }
}
pub fn fraction(m: &Model) -> f32 {
  let end = m.total().as_seconds();
  if end == 0. {
    0.
  } else {
    (m.at.as_seconds() / end) as f32
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Layout {
  pub view: Viewport,
  pub label: f32,
  pub width: f32,
  pub height: f32,
}
pub struct Cell {
  pub index: usize,
  pub left: f32,
  pub width: f32,
  pub overlap: bool,
  pub tiles: Vec<CellTile>,
}

pub struct CellTile {
  pub left: f32,
  pub width: f32,
  pub incoming: Tile,
  pub outgoing: Option<Tile>,
}
impl Layout {
  pub fn from_window(w: &Window) -> Self {
    let size = w.viewport_size();
    let label = if f32::from(size.width) < 1100. {
      79.
    } else {
      105.
    };
    Self {
      view: Viewport::default(),
      label,
      width: (f32::from(size.width) - label - 30.).max(1.),
      height: if f32::from(size.height) < 730. {
        57.
      } else {
        74.
      },
    }
  }
  pub fn scaled(self) -> f32 {
    self.width * self.view.zoom
  }
  pub fn x(self, fraction: f32) -> f32 {
    (fraction - self.view.start) * self.scaled()
  }
  pub fn track_height(&self, m: &Model) -> f32 {
    if m.shared_timeline() {
      (self.height * 0.76).max(48.)
    } else {
      self.height
    }
  }
  pub fn cells(&self, m: &Model, reference: bool) -> Vec<Cell> {
    let cuts = if reference {
      m.reference_cuts().unwrap_or_default()
    } else {
      &m.cuts
    };
    let mut out = vec![];
    let total = m.total().as_seconds();
    if total <= 0. || self.width <= 0. {
      return out;
    }
    let first = cuts.partition_point(|cut| {
      cut
        .span
        .end()
        .is_ok_and(|t| t.as_seconds() <= f64::from(self.view.start) * total)
    });
    for (index, cut) in cuts.iter().enumerate().skip(first) {
      let left = self.x((cut.span.start.as_seconds() / total) as f32);
      if left >= self.width {
        break;
      }
      let start = cut.transition.as_ref().map_or(Time::ZERO, |t| t.duration);
      let tail = cuts
        .get(index + 1)
        .and_then(|next| next.transition.as_ref())
        .map_or(Time::ZERO, |t| t.duration);
      let solo = cut
        .span
        .duration
        .minus(tail)
        .and_then(|d| d.minus(start))
        .unwrap_or_default();
      // An overlap occupies one region with two synchronized filmstrips.
      // Partition the rest so the same interval never appears twice.
      for (overlap, offset, duration) in [(true, Time::ZERO, start), (false, start, solo)] {
        if duration == Time::ZERO {
          continue;
        }
        let to_x = |time: Time| self.scaled() * (time.as_seconds() / total) as f32;
        let x = left + to_x(offset);
        let width = (to_x(duration) - if overlap { 1. } else { 3. }).max(1.);
        if x + width < 0. || x >= self.width {
          continue;
        }
        let available = (width - 4.).max(1.);
        let tile_height = (self.track_height(m) - 25.) / if overlap { 2. } else { 1. };
        let count = (available / (tile_height * 16. / 9.))
          .round()
          .clamp(1., if overlap { 160. } else { 99. }) as u32;
        let step = available / count as f32;
        let mut tiles = vec![];
        let previous = overlap.then(|| &cuts[index - 1]);
        for i in 0..count {
          let start = i as f32 * step;
          if x + start + step < 0. || x + start > self.width {
            continue;
          }
          let at = duration
            .portion(u64::from(2 * i + 1), 2 * count)
            .unwrap_or_default();
          let incoming = Tile {
            reference,
            id: cut.shot.clone(),
            time: Some(offset.plus(at).unwrap_or(offset)),
          };
          let outgoing = previous.map(|prior| {
            let tail = prior.span.duration.minus(duration).unwrap_or_default();
            Tile {
              reference,
              id: prior.shot.clone(),
              time: Some(tail.plus(at).unwrap_or(tail)),
            }
          });
          tiles.push(CellTile {
            left: start,
            width: step,
            incoming,
            outgoing,
          });
        }
        out.push(Cell {
          index,
          left: x,
          width,
          tiles,
          overlap,
        });
      }
    }
    out
  }
  pub fn shots(&self, m: &Model) -> Vec<Id> {
    self
      .cells(m, false)
      .iter()
      .filter(|cell| cell.width > 5.)
      .flat_map(|cell| {
        let incoming = m.cuts[cell.index].shot.clone();
        let outgoing = cell.overlap.then(|| m.cuts[cell.index - 1].shot.clone());
        std::iter::once(incoming).chain(outgoing)
      })
      .collect()
  }
  pub fn tiles(&self, m: &Model) -> Vec<Tile> {
    [false, true]
      .into_iter()
      .filter(|reference| !*reference || m.shared_timeline())
      .flat_map(|reference| self.cells(m, reference))
      .filter(|cell| cell.width > 5.)
      .flat_map(|cell| cell.tiles)
      .flat_map(|t| std::iter::once(t.incoming).chain(t.outgoing))
      .collect()
  }
}

/// Pack authored screen overlays into rows once per edit. A row remains
/// stable across zooms and only the visible part needs to be painted.
pub struct OverlaySpan {
  pub owner: Id,
  pub layer: Id,
  pub start: Time,
  pub end: Time,
}

pub fn overlay_rows(
  project: &review_core::Project,
  sequence: Option<&Id>,
  cuts: &[review_core::Cut],
) -> Result<Vec<Vec<OverlaySpan>>> {
  use std::{cmp::Reverse, collections::BinaryHeap};
  let Some(sequence) = sequence else {
    return Ok(Vec::new());
  };
  let mut items = Vec::new();
  let mut collect = |owner: &Id, start: Time| -> Result<()> {
    for layer in project
      .get(owner)?
      .object
      .post()
      .iter()
      .filter_map(review_core::Effect::overlay)
    {
      items.push(OverlaySpan {
        owner: owner.clone(),
        layer: layer.id.clone(),
        start: start.plus(layer.span.start)?,
        end: start.plus(layer.span.end()?)?,
      });
    }
    Ok(())
  };
  collect(sequence, Time::ZERO)?;
  for cut in cuts {
    collect(&cut.shot, cut.span.start)?;
  }
  items.sort_by_key(|block| block.start);
  let mut rows: Vec<Vec<OverlaySpan>> = vec![];
  let mut ends = BinaryHeap::<Reverse<(Time, usize)>>::new();
  for block in items {
    let row = if ends
      .peek()
      .is_some_and(|Reverse((end, _))| *end <= block.start)
    {
      let Reverse((_, i)) = ends.pop().unwrap();
      i
    } else {
      rows.push(vec![]);
      rows.len() - 1
    };
    ends.push(Reverse((block.end, row)));
    rows[row].push(block);
  }
  Ok(rows)
}

/// Allocate two rows only where two timed shots really overlap. Keep the
/// rows stable across scrubbing, zoom and changes to the active shot.
pub fn speed_rows(project: &review_core::Project, cuts: &[review_core::Cut]) -> Vec<Vec<usize>> {
  let mut rows: Vec<Vec<usize>> = vec![];
  for (index, cut) in cuts.iter().enumerate() {
    if !project
      .shot(&cut.shot)
      .is_ok_and(|s| !s.time_map.is_empty())
    {
      continue;
    }
    if let Some(row) = rows.iter_mut().find(|row| {
      row
        .last()
        .is_none_or(|i| cuts[*i].span.end().is_ok_and(|t| t <= cut.span.start))
    }) {
      row.push(index);
    } else {
      rows.push(vec![index]);
    }
  }
  rows
}
