//! Shared geometry for thumbnail scheduling, the playhead, and hit testing.
use crate::{model::Model, preview::Tile};
use anyhow::{Result, ensure};
use gpui::Window;
use review_core::Id;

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
  pub tiles: Vec<(f32, f32, Tile)>,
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
  pub fn cells(&self, m: &Model) -> Vec<Cell> {
    let mut out = vec![];
    let total = m.total().as_seconds();
    if total <= 0. || self.width <= 0. {
      return out;
    }
    let first = m.cuts.partition_point(|cut| {
      cut
        .span
        .end()
        .is_ok_and(|t| t.as_seconds() <= f64::from(self.view.start) * total)
    });
    for (index, cut) in m.cuts.iter().enumerate().skip(first) {
      let left = self.x((cut.span.start.as_seconds() / total) as f32);
      if left >= self.width {
        break;
      }
      let width = (self.scaled() * (cut.span.duration.as_seconds() / total) as f32 - 3.).max(1.);
      let available = (width - 5.).max(1.);
      let count = (available / ((self.height - 25.) * 16. / 9.))
        .round()
        .clamp(1., 99.) as usize;
      let span = available / count as f32;
      let mut tiles = vec![];
      for i in 0..count {
        let x = i as f32 * span;
        if left + x + span < 0. || left + x > self.width {
          continue;
        }
        let percent = ((i as f32 + 0.5) * 100. / count as f32)
          .round()
          .clamp(1., 99.) as u8;
        tiles.push((x, span, Tile(cut.shot.clone(), percent)));
      }
      out.push(Cell {
        index,
        left,
        width,
        tiles,
      });
    }
    out
  }
  pub fn shots(&self, m: &Model) -> Vec<Id> {
    self
      .cells(m)
      .iter()
      .filter(|cell| cell.width > 5.)
      .map(|cell| m.cuts[cell.index].shot.clone())
      .collect()
  }
  pub fn tiles(&self, m: &Model) -> Vec<Tile> {
    self
      .cells(m)
      .into_iter()
      .filter(|cell| cell.width > 20.)
      .flat_map(|cell| cell.tiles.into_iter().map(|(_, _, key)| key))
      .collect()
  }
}
