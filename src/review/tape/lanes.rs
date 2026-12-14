//! Derived tracks share the video strip's viewport, playhead and hit tests.
use super::*;
use gpui::{PathBuilder, fill, point};

pub(super) const GUTTER: f32 = 96.;
pub(super) const RULER: f32 = 23.;
const VIDEO: u32 = 0x9acbff;
const AUDIO: u32 = 0x8bd9ae;
const SPEED: u32 = 0x97b9ff;
const MUSIC: u32 = 0xd4baff;

#[derive(Clone, Copy)]
pub(super) struct Lanes {
  pub camera: f32,
  pub speed: f32,
  pub ruler: f32,
}

impl Lanes {
  pub fn new(sequence: bool, compact: bool, curves: bool) -> Self {
    let (camera, speed) = match (sequence && curves, compact) {
      (false, _) => (0., 0.),
      (true, true) => (19., 24.),
      (true, false) => (24., 33.),
    };
    Self {
      camera,
      speed,
      ruler: if sequence { RULER } else { 0. },
    }
  }

  pub fn height(self) -> f32 {
    self.camera + self.speed
  }
}

impl Review {
  pub(super) fn track_headers(
    &self,
    lanes: Lanes,
    video: f32,
    audio: f32,
    music: f32,
    cx: &Context<Self>,
  ) -> Div {
    use studio::Section;
    let track = |id: &'static str, label: &'static str, height: f32, color: u32| {
      div()
        .id(id)
        .h(px(height))
        .flex()
        .items_center()
        .gap(px(6.))
        .pl(px(5.))
        .border_b_1()
        .border_color(rgb(BASE))
        .bg(rgb(RAISED))
        .child(
          div()
            .w(px(23.))
            .flex_none()
            .flex()
            .justify_center()
            .items_center()
            .text_size(px(10.))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(rgb(color))
            .rounded(px(2.))
            .bg(rgb(BASE))
            .child(id),
        )
        .child(label)
    };
    let inspect = |id, label, height, color, section| {
      track(id, label, height, color).when(
        !self.comparison.active() && !self.notes.composing(),
        |item| {
          item
            .cursor_pointer()
            .hover(|s| s.bg(rgb(BORDER)))
            .tooltip(hint(format!("Inspect {label} at the playhead")))
            .on_click(cx.listener(move |v, _, w, cx| {
              v.set_panels(None, Some(true));
              v.studio.section = section;
              v.focus_player(w, cx);
              cx.notify();
            }))
        },
      )
    };
    div()
      .flex_none()
      .w(px(GUTTER))
      .pr(px(2.))
      .text_size(px(11.))
      .child(
        div()
          .h(px(lanes.ruler))
          .flex()
          .items_center()
          .pl_2()
          .text_color(rgb(MUTED))
          .justify_between()
          .child(format!("{} fps", crate::render::FPS))
          .child(self.pin_button("ruler-pin", cx).h(px(21.)).w(px(26.))),
      )
      .child(inspect("V1", "Video", video, VIDEO, Section::Overview))
      .when(audio > 0., |d| {
        d.child(
          track("A1", "Source", audio, AUDIO)
            .cursor_pointer()
            .tooltip(hint("Cycle source waveform height    Shift-W"))
            .hover(|s| s.bg(rgb(BORDER)))
            .on_click(cx.listener(|v, _, w, cx| v.toggle_waveforms(true, w, cx))),
        )
      })
      .when(lanes.height() > 0., |d| {
        d.child(inspect(
          "◆",
          "Camera",
          lanes.camera,
          ACCENT,
          Section::Camera,
        ))
        .child(inspect("↗", "Speed", lanes.speed, SPEED, Section::Speed))
      })
      .child(track("A2", "Music", music, MUSIC).when(
        self.music.attached() && !self.waveforms.hidden,
        |item| {
          item
            .cursor_pointer()
            .hover(|s| s.bg(rgb(BORDER)))
            .tooltip(hint("Show or hide music hits    H"))
            .on_click(cx.listener(|v, _, w, cx| v.hits_key(false, w, cx)))
        },
      ))
  }

  pub(super) fn curves_button(&self, cx: &Context<Self>) -> Stateful<Div> {
    icon_button(
      "motion-curves",
      Icon::Curves,
      !self.studio.hide_curves,
      "Show or hide camera keys and the speed curve",
    )
    .on_click(cx.listener(|v, _, w, cx| {
      v.studio.hide_curves = !v.studio.hide_curves;
      v.focus_player(w, cx);
      cx.notify();
    }))
  }
}

pub(super) fn playhead_cap() -> impl IntoElement {
  canvas(
    |_, _, _| {},
    |bounds, (), window, _| {
      let p = |x, y| bounds.origin + point(px(x), px(y));
      let mut tab = PathBuilder::fill();
      tab.move_to(p(0., 0.));
      for (x, y) in [(12., 0.), (12., 6.), (6., 11.), (0., 6.)] {
        tab.line_to(p(x, y));
      }
      tab.close();
      if let Ok(shape) = tab.build() {
        window.paint_path(shape, rgb(PLAYHEAD));
      }
    },
  )
  .absolute()
  .left(px(-5.))
  .w(px(12.))
  .h(px(11.))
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
  let major = spacing(view.span(), width);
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
  fn folding_motion_tracks_keeps_the_ruler_and_removes_the_hit_area() {
    for small in [true, false] {
      let folded = Lanes::new(true, small, false);
      assert_eq!(folded.ruler, RULER);
      assert_eq!(folded.height(), 0.);
      let visible = Lanes::new(true, small, true);
      assert!(visible.camera > 0. && visible.speed > 0.);
      let source = Lanes::new(false, small, true);
      assert_eq!(source.ruler + source.height(), 0.);
    }
  }

  #[test]
  fn ruler_and_curve_remain_legible_across_zoom_levels() {
    assert_eq!(spacing(60000, 1100.), 5000);
    assert_eq!(spacing(1000, 1100.), 100);
    let rates = [0., 0.0625, 0.5, 1., 2., 16.];
    assert!(rates.windows(2).all(|w| speed_y(w[0]) > speed_y(w[1])));
    assert!(speed_y(16.) > 0. && speed_y(0.) < 1.);
  }
}
