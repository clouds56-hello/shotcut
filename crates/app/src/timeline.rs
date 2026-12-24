//! Shared geometry for thumbnail scheduling, the playhead, and hit testing.
use crate::{model::Model, preview::Tile};
use anyhow::{Result, ensure};
use gpui::Window;
use review_core::{Id, Time};
mod camera;
mod height;
pub use height::Heights;
mod keys;
mod optics;
pub use camera::{CameraTrack, CurveTrack};
pub use optics::LensReview;
mod speed;
pub use speed::{SpeedProfile, SpeedTrack};
mod scene;
pub use scene::{SceneLane, SceneLanes};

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
  /// Reserve one tenth of the visible ruler on each side at interior
  /// cuts. At the ends of the sequence shift the excess space inwards.
  pub fn fit_range(span: review_core::Span, total: Time) -> Result<Self> {
    ensure!(
      span.duration > Time::ZERO && span.end()? <= total,
      "invalid timeline range"
    );
    let length = total.as_seconds();
    let width = span.duration.as_seconds() / length;
    let center = span.start.as_seconds() / length + width / 2.;
    let zoom = (0.8 / width).clamp(1., 256.) as f32;
    Self::new(zoom, (center - 0.5 / f64::from(zoom)) as f32)
  }

  pub fn centered(self, at: f32, factor: f32) -> Self {
    let zoom = (self.zoom * factor).clamp(1., 256.);
    Self::new(zoom, at - 0.5 / zoom).unwrap_or_default()
  }
  pub fn follow(&mut self, x: f32) {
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
  pub window_height: f32,
}
pub struct Cell {
  pub index: usize,
  pub left: f32,
  pub width: f32,
  pub overlap: bool,
  pub detailed: bool,
  pub tiles: Vec<CellTile>,
}

pub struct CellTile {
  pub left: f32,
  pub width: f32,
  pub incoming: Tile,
  pub outgoing: Option<Tile>,
}
/// Keep samples anchored to the authored interval when panning. Only
/// enumerate the visible slots, even if a single shot fills 256 screens.
/// A sample represents the middle of its slot. Its time is relative to
/// this interval, before applying a trim or speed curve.
pub fn strip_samples(
  duration: Time,
  width: f32,
  target: f32,
  viewport: std::ops::Range<f32>,
) -> impl Iterator<Item = (f32, f32, Time)> {
  let count = (width / target).round().clamp(1., 1_000_000.) as u32;
  let step = width / count as f32;
  let first = ((viewport.start / step).floor() as u32).min(count);
  let end = ((viewport.end / step).ceil() as u32).min(count);
  (first..end).filter_map(move |i| {
    let numerator = u64::from(2 * i + 1);
    let denominator = 2 * count;
    // A fine source clock can exhaust the rational scale. Round down
    // on that clock instead of repeatedly showing the beginning.
    let at = duration
      .portion(numerator, denominator)
      .or_else(|_| {
        let ticks = u128::from(duration.ticks()) * u128::from(numerator) / u128::from(denominator);
        Time::new(ticks as u64, duration.scale())
      })
      .ok()?;
    Some((i as f32 * step, step, at))
  })
}

pub struct Filmstrip {
  pub detailed: bool,
  /// Complete slot bounds, relative to the shot interval, and its local
  /// sample time. The viewport selects slots without resizing their images.
  pub samples: Vec<(f32, f32, Time)>,
}

/// Once individual output frames are wider than the picture slots, use
/// the sequence grid instead. Keep each sample at the beginning of its
/// frame even if the viewport only intersects its right edge.
pub fn filmstrip(
  origin: Time,
  duration: Time,
  frame: Option<Time>,
  width: f32,
  target: f32,
  visible: std::ops::Range<f32>,
) -> Filmstrip {
  let pixels = f64::from(width) / duration.as_seconds();
  let Some(step) = frame.filter(|t| t.as_seconds() * pixels >= f64::from(target)) else {
    return Filmstrip {
      detailed: false,
      samples: strip_samples(duration, width, target, visible).collect(),
    };
  };
  let from = visible.start.max(0.);
  let until = visible.end.min(width);
  if until <= from {
    return Filmstrip {
      detailed: true,
      samples: vec![],
    };
  }
  let index =
    |px: f32| ((origin.as_seconds() + f64::from(px) / pixels) / step.as_seconds()).floor() as u64;
  let edge = |i: u64| {
    step
      .times(i)
      .ok()
      .map(|time| time.max(origin).sample_since(origin).unwrap_or_default())
  };
  let mut samples = vec![];
  for i in index(from)..=index(until) {
    let (Some(at), Some(next)) = (edge(i), edge(i.saturating_add(1))) else {
      continue;
    };
    let left = (at.as_seconds() * pixels) as f32;
    let right = ((next.as_seconds() * pixels) as f32).min(width);
    if right > from && left < until && right > left && at < duration {
      samples.push((left, right - left, at));
    }
  }
  Filmstrip {
    detailed: true,
    samples,
  }
}

pub fn sequence_grid(m: &Model, reference: bool) -> Option<Time> {
  let project = if reference {
    &m.reference.as_ref()?.project
  } else {
    &m.project
  };
  Some(project.sequence(m.sequence.as_ref()?).ok()?.frame_duration)
}

impl Layout {
  pub const MARGIN: f32 = 15.;

  pub fn track_left(self) -> f32 {
    self.label + Self::MARGIN
  }

  /// Window coordinate of sequence time zero, possibly far offscreen.
  pub fn origin(self) -> f32 {
    self.track_left() + self.x(0.)
  }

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
      width: (f32::from(size.width) - label - 2. * Self::MARGIN).max(1.),
      window_height: size.height.into(),
    }
  }
  pub fn scaled(self) -> f32 {
    self.width * self.view.zoom
  }
  pub fn x(self, fraction: f32) -> f32 {
    (fraction - self.view.start) * self.scaled()
  }
  /// Both gestures use the visible track rectangle, without the lane names.
  /// A positive scroll delta moves existing content towards the right.
  pub fn pan(self, pixels: f32) -> Viewport {
    let left = self.view.start - pixels / self.scaled();
    Viewport::new(self.view.zoom, left).unwrap_or(self.view)
  }

  pub fn zoom_at(self, window_x: f32, factor: f32) -> Viewport {
    let anchor = ((window_x - self.track_left()) / self.width).clamp(0., 1.);
    let zoom = (self.view.zoom * factor).clamp(1., 256.);
    let left = self.view.start + anchor * (self.view.zoom.recip() - zoom.recip());
    Viewport::new(zoom, left).unwrap_or(self.view)
  }

  pub fn heights(self, m: &Model) -> Heights {
    Heights::from_window(self.window_height, m)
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
    let picture_height = self.heights(m).picture();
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
        let tile_height = picture_height / if overlap { 2. } else { 1. };
        let mut tiles = vec![];
        let previous = overlap.then(|| &cuts[index - 1]);
        let origin = cut.span.start.sample_plus(offset).unwrap_or(cut.span.start);
        let film = filmstrip(
          origin,
          duration,
          sequence_grid(m, reference),
          to_x(duration),
          tile_height * 16. / 9.,
          -x..(self.width - x).min(width),
        );
        for (start, step, at) in film.samples {
          let incoming = Tile {
            reference,
            ..Tile::live(
              cut.shot.clone(),
              Some(offset.sample_plus(at).unwrap_or(offset)),
            )
          };
          let outgoing = previous.map(|prior| {
            let tail = prior.span.duration.minus(duration).unwrap_or_default();
            Tile {
              reference,
              ..Tile::live(
                prior.shot.clone(),
                Some(tail.sample_plus(at).unwrap_or(tail)),
              )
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
          detailed: film.detailed,
        });
      }
    }
    out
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
pub struct LayerStrip {
  /// Links to the scene and its clock projection. A screen overlay
  /// uses the clock of its own local interval instead.
  pub interval: Option<(usize, usize)>,
  pub owner: Id,
  pub layer: Id,
  pub start: Time,
  pub end: Time,
}

pub fn overlay_rows(
  project: &review_core::Project,
  sequence: Option<&Id>,
  cuts: &[review_core::Cut],
) -> Result<Vec<Vec<LayerStrip>>> {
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
      items.push(LayerStrip {
        interval: None,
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
  let mut rows: Vec<Vec<LayerStrip>> = vec![];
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

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn fit_shot_preserves_context_and_clamps_at_both_ends() {
    let fit = |start, duration| {
      let span = review_core::Span {
        start: Time::millis(start),
        duration: Time::millis(duration),
      };
      Viewport::fit_range(span, Time::millis(10_000))
    };
    let middle = fit(4_000, 2_000).unwrap();
    assert_eq!(middle.zoom, 4.);
    assert_eq!(middle.start, 0.375);
    assert_eq!(fit(0, 2_000).unwrap().start, 0.);
    assert_eq!(fit(8_000, 2_000).unwrap().start, 0.75);
    assert_eq!(fit(0, 10_000).unwrap(), Viewport::default());
    assert_eq!(fit(5_000, 1).unwrap().zoom, 256.);
    assert!(fit(5_000, 0).is_err());
    assert!(fit(8_500, 2_000).is_err());
  }

  #[test]
  fn browsing_keeps_the_pointer_on_the_same_instant_until_a_boundary() {
    let mut l = Layout {
      label: 105.,
      width: 980.,
      ..Default::default()
    };
    for x in [120., 350., 682., 1100.] {
      let at = (x - l.track_left()) / l.width;
      for factor in [3.75, 1.06, 4096., 1.2, 0.7, 0.] {
        l.view = l.zoom_at(x, factor);
        assert!((l.track_left() + l.x(at) - x).abs() < 0.03);
      }
      assert_eq!(l.view, Viewport::default());
    }
    assert_eq!(l.pan(-720.), Viewport::default());
    l.view = l.zoom_at(610., 4.);
    let x = l.x(0.5);
    l.view = l.pan(-147.);
    assert!((l.x(0.5) - (x - 147.)).abs() < 0.001);
    assert_eq!(l.pan(10000.).start, 0.);
    assert_eq!(l.pan(-10000.).start, 0.75);
    assert_eq!(l.zoom_at(300., 100.).zoom, 256.);
    assert_eq!(l.zoom_at(610., f32::NAN), l.view);
    assert_eq!(l.pan(f32::NAN), l.view);
  }

  #[test]
  fn a_clipped_strip_preserves_output_frame_boundaries_and_trimmed_ends() {
    let ms = Time::millis;
    let film = |step, visible| filmstrip(ms(10), ms(85), Some(ms(step)), 850., 48., visible);
    let whole = film(40, 0. ..850.);
    assert!(whole.detailed);
    let all = whole.samples;
    assert_eq!(
      all,
      vec![
        (0., 300., ms(0)),
        (300., 400., ms(30)),
        (700., 150., ms(70))
      ]
    );
    // An edge of the viewport must never become a new frame boundary.
    assert_eq!(film(40, 560. ..799.).samples, all[1..]);
    assert_eq!(film(40, 360. ..422.).samples, all[1..2]);
    assert_eq!(film(40, 300. ..700.).samples, all[1..2]);
    assert_eq!(film(20, 0. ..850.).samples.len(), 5);
    assert!(film(20, 850. ..920.).samples.is_empty());
    assert!(!film(4, 0. ..850.).detailed);
    let step = Time::new(1001, 30000).unwrap();
    let span = step.times(10).unwrap();
    let a = filmstrip(
      step.times(51).unwrap(),
      span,
      Some(step),
      2000.,
      32.,
      420. ..850.,
    );
    assert_eq!(
      a.samples.iter().map(|t| t.2).collect::<Vec<_>>(),
      [2, 3, 4].map(|i| step.times(i).unwrap())
    );
  }

  #[test]
  fn deep_zoom_samples_stay_local_and_stable_as_the_strip_scrolls() {
    let d = Time::seconds(256);
    let shown = |left| strip_samples(d, 256000., 50., left..left + 1000.).collect::<Vec<_>>();
    let first = shown(190000.);
    assert_eq!(first.len(), 20);
    assert_eq!(first[0].2, Time::millis(190025));
    assert_eq!(first[19].2, Time::millis(190975));
    assert_eq!(first[1..], shown(190050.)[0..19]);
    let edge = shown(255969.);
    assert_eq!(edge.len(), 1);
    assert_eq!(edge[0].2, Time::millis(255975));
    assert!(shown(256000.).is_empty());
    let fine = Time::new(3_000_000_001, 3_528_000_000).unwrap();
    let samples = strip_samples(fine, 256000., 50., 255000. ..256000.).collect::<Vec<_>>();
    assert_eq!(samples.len(), 20);
    assert!(
      samples
        .iter()
        .all(|s| s.2 > Time::millis(840) && s.2 < fine)
    );
    assert!(samples.windows(2).all(|p| p[0].2 < p[1].2));
  }
}
