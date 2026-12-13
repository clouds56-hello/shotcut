//! Derived tracks share the video strip's viewport, playhead and hit tests.
use super::*;
use gpui::{PathBuilder, fill, point};

pub(super) const GUTTER: f32 = 66.;
pub(super) const RULER: f32 = 21.;
const SPEED: u32 = 0x97b9ff;
const MUSIC: u32 = 0xd4baff;

#[derive(Clone, Copy)]
pub(super) struct Lanes {
  pub camera: f32,
  pub speed: f32,
  pub ruler: f32,
}

impl Lanes {
  pub fn new(sequence: bool, compact: bool) -> Self {
    match (sequence, compact) {
      (false, _) => Self {
        camera: 0.,
        speed: 0.,
        ruler: 0.,
      },
      (true, true) => Self {
        camera: 18.,
        speed: 24.,
        ruler: RULER,
      },
      (true, false) => Self {
        camera: 26.,
        speed: 36.,
        ruler: RULER,
      },
    }
  }
  pub fn height(self) -> f32 {
    self.camera + self.speed
  }
  pub fn labels(self, video: f32, music: f32) -> Div {
    div().flex_none().w(px(GUTTER)).text_size(px(11.)).children(
      [
        ("Time", self.ruler, MUTED),
        ("Video", video, TEXT),
        ("Camera", self.camera, ACCENT),
        ("Speed", self.speed, SPEED),
        ("Music", music, MUSIC),
      ]
      .into_iter()
      .filter(|(_, h, _)| *h > 0.)
      .map(|(label, h, color)| {
        div()
          .h(px(h))
          .flex()
          .items_center()
          .text_color(rgb(color))
          .child(label)
      }),
    )
  }
}

fn spacing(span: u64, width: f32) -> u64 {
  let min_ms = (span as f64 * 76. / f64::from(width.max(1.))).ceil() as u64;
  let mut base = 100u64;
  loop {
    for multiplier in [1, 2, 5] {
      let step = base.saturating_mul(multiplier);
      if step >= min_ms {
        return step;
      }
    }
    base = base.saturating_mul(10);
  }
}

pub(super) fn ruler(view: Viewport, width: f32) -> Div {
  let major = spacing(view.end() - view.start(), width);
  let step = major / 5;
  let first = view.start().div_ceil(step);
  let last = view.end() / step;
  div()
    .absolute()
    .top_0()
    .left_0()
    .right_0()
    .h(px(RULER))
    .bg(rgb(0x16191d))
    .overflow_hidden()
    .children((first..=last).map(|i| {
      let t = i * step;
      let x = (view.fraction(t) as f32 * width).round();
      let label = if major < 1000 {
        format_time(t)
      } else {
        format!("{:02}:{:02}", t / 60000, (t / 1000) % 60)
      };
      let big = i % 5 == 0;
      div()
        .absolute()
        .left(px(x))
        .bottom_0()
        .h(px(if big { 8. } else { 4. }))
        .w(px(1.))
        .bg(rgb(if big { MUTED } else { BORDER }))
        .when(big && width - x > 50., |d| {
          d.child(
            div()
              .absolute()
              .left(px(4.))
              .bottom(px(2.))
              .text_size(px(10.))
              .text_color(rgb(MUTED))
              .w(px(70.))
              .child(label),
          )
        })
    }))
}

// Give acceleration and deceleration equal room around 1×, leaving a
// separate baseline below the slowest legal rate for held frames.
fn speed_y(rate: f64) -> f32 {
  if rate == 0. {
    return 0.95;
  }
  let stops = rate.log2() as f32;
  0.48 - 0.39 * stops / (stops.abs() + 0.65)
}

struct Segment {
  start: f32,
  end: f32,
  active: bool,
  camera: Option<u32>,
  keys: Vec<f32>,
  curve: Vec<(f32, f32)>,
  rate_keys: Vec<(f32, f32)>,
  speed: u32,
}

impl Review {
  pub(super) fn motion_lanes(&self, lanes: Lanes, width: f32, top: f32, active: usize) -> Div {
    let viewport = self.tape.viewport;
    let timing = self.tape.timing();
    let x = |t| viewport.fraction(t) as f32 * width;
    let segments = self
      .tape
      .map
      .visible_entries(viewport.start(), viewport.end())
      .filter_map(|row| {
        let entry = &self.tape.map.entries()[row];
        let s = self.tape.recipe.shots.get(self.shot_id(entry.index));
        let span = timing.dominant_range(row);
        let begin = span.start.max(viewport.start());
        let end = span.end.min(viewport.end());
        if begin >= end || x(end) - x(begin) < 0.5 {
          return None;
        }
        let chosen = active == row;
        let mut keys = Vec::new();
        let camera = s.and_then(|s| {
          let path = s.camera.as_ref()?;
          for t in path.output_keys(timing, row, &entry.source) {
            if (begin..=end).contains(&t) && keys.last().is_none_or(|&last| x(t) - last >= 6.) {
              keys.push(x(t));
            }
          }
          Some(if s.bypass.camera {
            MUTED
          } else if chosen {
            ACCENT
          } else {
            0x57a7a4
          })
        });
        let retimed = timing.retimed(row);
        let steps = if retimed {
          (x(end) - x(begin)).ceil() as u64
        } else {
          1
        };
        let curve = (0..=steps)
          .map(|n| {
            let fraction = n as f64 / steps as f64;
            let t = begin as f64 + (end - begin) as f64 * fraction;
            let rate = if retimed {
              timing.rate_at(row, t.min((end - 1) as f64))
            } else {
              1.
            };
            (
              x(begin) + (x(end) - x(begin)) * fraction as f32,
              speed_y(rate),
            )
          })
          .collect();
        let rate_keys = s
          .into_iter()
          .flat_map(|s| &s.speed.keyframes)
          .filter(|key| entry.source.contains(&key.source_ms))
          .filter_map(|key| {
            let t = timing.position(row, key.source_ms)?;
            (begin..end)
              .contains(&t)
              .then(|| (x(t), speed_y(timing.rate_at(row, t as f64))))
          })
          .collect();
        Some(Segment {
          start: x(begin),
          end: x(end),
          active: chosen,
          camera,
          keys,
          curve,
          rate_keys,
          speed: if s.is_some_and(|s| s.bypass.speed) {
            MUTED
          } else if retimed || chosen {
            SPEED
          } else {
            0x52688b
          },
        })
      })
      .collect::<Vec<_>>();
    div()
      .absolute()
      .top(px(top))
      .left_0()
      .right_0()
      .h(px(lanes.height()))
      .overflow_hidden()
      .child(
        canvas(
          |_, _, _| {},
          move |bounds, (), window, _| {
            let pos = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
            let diamond = |path: &mut PathBuilder, x: f32, y: f32, r: f32| {
              path.move_to(pos(x - r, y));
              path.line_to(pos(x, y - r));
              path.line_to(pos(x + r, y));
              path.line_to(pos(x, y + r));
              path.close();
            };
            for part in &segments {
              let c = lanes.camera;
              let y = |v: f32| c + v * lanes.speed;
              for (a, b, bg) in [
                (0., c, if part.active { 0x183335 } else { 0x162225 }),
                (
                  c,
                  lanes.height(),
                  if part.active { 0x202d44 } else { 0x171e29 },
                ),
              ] {
                window.paint_quad(fill(
                  Bounds::from_corners(
                    pos(part.start, a + 1.),
                    pos((part.end - 1.).max(part.start), b),
                  ),
                  rgb(bg),
                ));
              }
              if let Some(color) = part.camera {
                window.paint_quad(fill(
                  Bounds::from_corners(pos(part.start, c / 2.), pos(part.end, c / 2. + 1.)),
                  rgb(color),
                ));
                if !part.keys.is_empty() {
                  let mut markers = PathBuilder::fill();
                  for &x in &part.keys {
                    diamond(
                      &mut markers,
                      x,
                      c / 2. + 0.5,
                      if part.active { 3.4 } else { 2.5 },
                    );
                  }
                  if let Ok(shape) = markers.build() {
                    window.paint_path(shape, rgb(color));
                  }
                }
              }
              let mut path = PathBuilder::stroke(px(1.6));
              for (i, &(x, v)) in part.curve.iter().enumerate() {
                if i == 0 {
                  path.move_to(pos(x, y(v)))
                } else {
                  path.line_to(pos(x, y(v)))
                }
              }
              if let Ok(shape) = path.build() {
                window.paint_path(shape, rgb(part.speed));
              }
              if !part.rate_keys.is_empty() {
                let mut keys = PathBuilder::fill();
                for &(x, v) in &part.rate_keys {
                  diamond(&mut keys, x, y(v), 3.);
                }
                if let Ok(shape) = keys.build() {
                  window.paint_path(shape, rgb(part.speed));
                }
              }
            }
          },
        )
        .size_full(),
      )
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn ruler_and_curve_remain_legible_across_zoom_levels() {
    assert_eq!(spacing(60000, 1100.), 5000);
    assert_eq!(spacing(1000, 1100.), 100);
    let rates = [0., 0.0625, 0.5, 1., 2., 16.];
    assert!(rates.windows(2).all(|w| speed_y(w[0]) > speed_y(w[1])));
    assert!(speed_y(16.) > 0. && speed_y(0.) < 1.);
  }
}
