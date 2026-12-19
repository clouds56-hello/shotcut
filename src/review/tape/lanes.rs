//! Derived tracks share the video strip's viewport, playhead and hit tests.
mod markers;
mod scene_camera;
use super::*;
use crate::render::Side;
use gpui::{PathBuilder, fill, point};
pub(super) use markers::{Key, Markers};
use studio::Section;

pub(super) const GUTTER: f32 = 96.;
pub(super) const RULER: f32 = 23.;
const SCENE_CAMERA: u32 = 0xc2a1fc;
const VIDEO: u32 = 0x9acbff;
const AUDIO: u32 = 0x8bd9ae;
const MUSIC: u32 = 0xd4baff;

/// The scene camera is on the sequence clock. Do not route it through
/// the shot Inspector, even when the playhead is on a transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum MotionLane {
  Camera,
  Speed,
  SceneCamera,
}

impl MotionLane {
  fn section(self) -> Option<Section> {
    match self {
      Self::Camera => Some(Section::Camera),
      Self::Speed => Some(Section::Speed),
      Self::SceneCamera => None,
    }
  }

  pub(super) fn inspect(self, review: &mut Review, cx: &mut Context<Review>) {
    match self.section() {
      Some(section) => review.inspect_shot_section(section, cx),
      None => review.inspect_layer("camera".into(), cx),
    }
  }
}

#[derive(Clone, Copy)]
pub(super) struct Lanes {
  pub camera: f32,
  pub scene: f32,
  pub speed: f32,
  pub ruler: f32,
}

impl Lanes {
  pub fn new(sequence: bool, compact: bool, curves: bool, scene: bool) -> Self {
    let (camera, speed) = match (sequence && curves, compact) {
      (false, _) => (0., 0.),
      (true, true) => (19., 24.),
      (true, false) => (24., 33.),
    };
    Self {
      camera,
      scene: if scene { camera } else { 0. },
      speed,
      ruler: if sequence { RULER } else { 0. },
    }
  }

  pub fn section(self, y: f32) -> Option<MotionLane> {
    (0.0..self.height())
      .contains(&y)
      .then_some(if y < self.camera {
        MotionLane::Camera
      } else if y < self.camera + self.scene {
        MotionLane::SceneCamera
      } else {
        MotionLane::Speed
      })
  }

  fn speed_position(self, value: f32) -> f32 {
    self.camera + self.scene + 5. + value * (self.speed - 10.)
  }

  pub fn height(self) -> f32 {
    self.camera + self.scene + self.speed
  }
}

impl Review {
  pub(super) fn motion_layout(&self, preview: bool, compact: bool) -> Lanes {
    Lanes::new(
      preview,
      compact,
      !self.studio.hide_curves,
      !self.scene_camera_keys().is_empty(),
    )
  }

  fn reuse_index_button(&self, cx: &Context<Self>) -> Stateful<Div> {
    let tip = format!(
      "Find reused footage in the Edit Index    {} occurrences",
      self.reuses().items.len()
    );
    let button = icon_button("v1-reuse-index", Icon::Reuse, false, tip)
      .size(px(21.))
      .mr(px(2.))
      .on_click(cx.listener(|v, _, w, cx| {
        v.clear_skim(cx);
        v.reveal_index(
          studio::IndexFilter::Reused,
          v.current_reuse().unwrap_or(0),
          cx,
        );
        v.studio.index_focus.set(None);
        v.focus_player(w, cx);
        cx.notify();
      }));
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor("v1-reuse-index"));
    button
  }

  pub(super) fn track_headers(
    &self,
    lanes: Lanes,
    video: f32,
    audio: f32,
    music: f32,
    cx: &Context<Self>,
  ) -> Div {
    let mixer = self.tape.recipe.mixer;
    let (source_muted, music_level) = self
      .music
      .monitor_levels(self.tape.enabled, self.muted || mixer.main.muted);
    let source_muted = source_muted || mixer.a1.muted;
    let mute_icon = || Icon::Muted.glyph(0xff938b).size(px(13.));
    let track = |id: &'static str, label: &'static str, height: f32, color: u32| {
      div()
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
    let markers = !self.tape.clip_markers().is_empty();
    let reused = !self.studio.tracks.hide_reuse && !self.reuses().items.is_empty();
    let eye = self.primary_eye(cx);
    let compact = eye.is_some();
    let hidden = self.primary_hidden_in_monitor();
    let video_label = if markers && reused {
      ""
    } else if hidden {
      "Off"
    } else if compact && (markers || reused) {
      ""
    } else {
      "Video"
    };
    let volume = self.volume_tools(music, cx);
    let header_height = if volume.is_some() { 22. } else { music };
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
          .text_color(rgb(MUTED))
          .justify_between()
          .child(self.playback_ruler_button(cx))
          .child(self.pin_button("ruler-pin", cx).h(px(21.)).w(px(26.))),
      )
      .child(
        div()
          .flex()
          .items_center()
          .bg(rgb(RAISED))
          .border_b_1()
          .border_color(rgb(BASE))
          .h(px(video))
          .children(eye)
          .when(self.preview.is_some(), |d| {
            d.pl(px(if compact { 0. } else { 5. })).child(
              div()
                .flex_none()
                .text_color(rgb(VIDEO))
                .child(self.track_number_button("primary", 1, "Video", cx)),
            )
          })
          .child(self.inspect_button(
            "V1",
            Section::Overview,
            "Inspect Video at the playhead".into(),
            if self.preview.is_some() {
              div()
                .flex_1()
                .min_w(px(0.))
                .h(px(video))
                .flex()
                .items_center()
                .pl(px(4.))
                .overflow_hidden()
                .child(video_label)
            } else {
              track("V1", video_label, video, VIDEO).flex_1()
            },
            cx,
          ))
          .when(reused, |d| d.child(self.reuse_index_button(cx)))
          .when(markers, |d| d.child(self.clip_marker_button(cx))),
      )
      .when(audio > 0., |d| {
        let tools = self.clip_gain_tools(audio, cx);
        let height = if tools.is_some() { 22. } else { audio };
        let title = track(
          "A1",
          if source_muted { "" } else { "Source" },
          height,
          AUDIO,
        )
        .when(source_muted, |header| header.child(mute_icon()));
        let title = self.inspect_button(
          "A1",
          Section::Audio,
          "Inspect clip audio    Shift-W cycles waveform height".into(),
          title.flex_1(),
          cx,
        );
        d.child(
          div()
            .flex()
            .items_center()
            .h(px(height))
            .bg(rgb(RAISED))
            .child(title)
            .child(self.clip_gain_button(height, cx)),
        )
        .children(tools)
      })
      .when(lanes.height() > 0., |d| {
        d.child(self.motion_header(Section::Camera, lanes.camera, cx))
          .when(lanes.scene > 0., |d| {
            d.child(self.scene_camera_header(lanes.scene, cx))
          })
          .child(self.motion_header(Section::Speed, lanes.speed, cx))
      })
      .child(
        div()
          .h(px(music))
          .flex()
          .flex_col()
          .bg(rgb(RAISED))
          .child(
            track("A2", "Music", header_height, MUSIC)
              .id("A2")
              .when(self.music.attached() && music_level == 0, |header| {
                header.child(mute_icon())
              })
              .when(self.music.attached() && !self.waveforms.hidden, |item| {
                item
                  .cursor_pointer()
                  .hover(|s| s.bg(rgb(BORDER)))
                  .tooltip(hint("Show or hide music hits    H"))
                  .on_click(cx.listener(|v, _, w, cx| v.hits_key(false, w, cx)))
              }),
          )
          .children(volume),
      )
  }

  pub(super) fn curves_button(&self, cx: &Context<Self>) -> Stateful<Div> {
    icon_button(
      "motion-curves",
      Icon::Curves,
      !self.studio.hide_curves,
      "Show or hide shot and scene camera keys and the speed curve",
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
  curve: Vec<(f32, f32)>,
  speed: u32,
}

impl Review {
  // Camera and Speed inspect one input at a time. Their boundary follows
  // an explicit source lock, while V1 keeps the edit's normal midpoint.
  fn motion_range(&self, row: usize) -> std::ops::Range<u64> {
    let timing = self.tape.timing();
    match self.monitor_view().locked_side() {
      None => timing.dominant_range(row),
      Some(Side::Incoming) => {
        let end = if row + 1 < self.visible.len() {
          timing.start_ms(row + 1)
        } else {
          timing.end_ms(row)
        };
        timing.start_ms(row)..end
      }
      Some(Side::Outgoing) => {
        let start = if row > 0 { timing.end_ms(row - 1) } else { 0 };
        start..timing.end_ms(row)
      }
    }
  }

  pub(super) fn motion_lanes(
    &self,
    lanes: Lanes,
    width: f32,
    top: f32,
    active: usize,
  ) -> (Div, Markers) {
    let mut markers = Markers::default();
    if lanes.height() == 0. {
      return (div(), markers);
    }
    #[cfg(feature = "visual-tests")]
    if self.offscreen {
      markers.centers = Some(self.control.motion_keys.clone());
    }
    let playhead = self.tape_position();
    let active = if self.tape.drag.is_some() {
      self
        .monitor_view()
        .point(self.tape.timing().sample(playhead as f64))
        .row
    } else {
      active
    };
    let viewport = self.tape.viewport;
    let timing = self.tape.timing();
    let x = |t| viewport.fraction(t) as f32 * width;
    let scene_line = self.mark_scene_camera(lanes, width, &mut markers);
    let segments = self
      .tape
      .map
      .visible_entries(viewport.start(), viewport.end())
      .filter_map(|row| {
        let entry = &self.tape.map.entries()[row];
        let s = self.tape.recipe.shots.get(self.shot_id(entry.index));
        let span = self.motion_range(row);
        let begin = span.start.max(viewport.start());
        let end = span.end.min(viewport.end());
        if begin >= end || (active != row && x(end) - x(begin) < 0.5) {
          return None;
        }
        let chosen = active == row;
        let camera = s.filter(|s| s.camera.is_some()).map(|s| {
          if s.bypass.camera {
            MUTED
          } else if chosen {
            ACCENT
          } else {
            0x57a7a4
          }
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
        let speed = if s.is_some_and(|s| s.bypass.speed) {
          MUTED
        } else if retimed || chosen {
          SPEED
        } else {
          0x52688b
        };
        if s.is_some() {
          let inset = 4_f32.min(width / 2.);
          for (lane, section) in [
            (MotionLane::Camera, Section::Camera),
            (MotionLane::Speed, Section::Speed),
          ] {
            for (index, raw) in self.shot_key_times(row, section).into_iter().enumerate() {
              let ms = section.key_time(raw, timing.end_ms(row), timing.duration_ms());
              if !span.contains(&ms) || !viewport.contains(ms) {
                continue;
              }
              let (y, color) = if section == Section::Camera {
                (lanes.camera * 0.5 + 0.5, camera.unwrap_or(MUTED))
              } else {
                (
                  lanes.speed_position(speed_y(timing.rate_at(row, ms as f64))),
                  speed,
                )
              };
              markers.add(
                Key {
                  row: Some(row),
                  group: None,
                  lane,
                  index,
                  ms,
                },
                (x(ms).clamp(inset, width - inset), y),
                color,
                chosen,
                playhead,
              );
            }
          }
        }
        Some(Segment {
          start: x(begin),
          end: x(end),
          active: chosen,
          camera,
          curve,
          speed,
        })
      })
      .collect::<Vec<_>>();
    let graph = div()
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
            if lanes.scene > 0. {
              let top = lanes.camera;
              window.paint_quad(fill(
                Bounds::from_corners(pos(0., top + 1.), pos(width, top + lanes.scene)),
                rgb(0x262237),
              ));
              if let Some((start, end)) = scene_line {
                let center = top + lanes.scene / 2.;
                window.paint_quad(fill(
                  Bounds::from_corners(pos(start, center), pos(end, center + 1.)),
                  rgb(0x9173bd),
                ));
              }
            }
            for part in &segments {
              let c = lanes.camera;
              let y = |v: f32| lanes.speed_position(v);
              for (a, b, bg) in [
                (0., c, if part.active { 0x183335 } else { 0x162225 }),
                (
                  c + lanes.scene,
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
            }
          },
        )
        .size_full(),
      );
    (graph, markers)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn folding_motion_tracks_keeps_the_ruler_and_removes_the_hit_area() {
    for small in [true, false] {
      let folded = Lanes::new(true, small, false, false);
      assert_eq!(folded.ruler, RULER);
      assert_eq!(folded.height(), 0.);
      let visible = Lanes::new(true, small, true, false);
      assert!(visible.camera > 0. && visible.speed > 0.);
      let source = Lanes::new(false, small, true, false);
      assert_eq!(source.ruler + source.height(), 0.);
    }
  }

  #[test]
  fn speed_curve_keeps_distinct_positions_for_every_rate() {
    let rates = [0., 0.0625, 0.5, 1., 2., 16.];
    assert!(rates.windows(2).all(|w| speed_y(w[0]) > speed_y(w[1])));
    assert!(speed_y(16.) > 0. && speed_y(0.) < 1.);
  }
}
