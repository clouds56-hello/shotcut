//! Reserve room for the original timestamp first. A measurement is either
//! fully readable and clickable or available through the Inspector.
use super::*;
use crate::{compositor::Camera, effects::CameraPath};
use gpui::{fill, point};

#[derive(Clone, Copy, PartialEq, Eq)]
enum CameraState {
  FullFrame,
  Suggested,
  Bypassed,
  Applied,
}

impl CameraState {
  fn label(self) -> &'static str {
    match self {
      Self::FullFrame => "Full frame",
      Self::Suggested => "Suggested",
      Self::Bypassed => "Bypassed",
      Self::Applied => "Applied",
    }
  }
}

pub(super) struct Readout {
  camera: Camera,
  state: CameraState,
  shot_ms: u64,
  source_ms: u64,
  source_file: String,
  image: bool,
  speed: String,
  pub(super) keys: Vec<f32>,
  playhead: f32,
}

impl Readout {
  pub(super) fn framing_label(&self, compact: bool) -> String {
    let c = self.camera;
    if compact {
      return format!("{}   {:.2}×", self.state.label(), c.zoom);
    }
    format!(
      "{}   {:.2}×   X {:.1}%   Y {:.1}%   {:+.1}°",
      self.state.label(),
      c.zoom,
      100. * c.center_x,
      100. * c.center_y,
      c.roll_deg,
    )
  }

  pub(super) fn description(&self) -> String {
    format!(
      "{}   ·   Speed {}   ·   Shot {}",
      self.framing_label(false),
      self.speed,
      format_time(self.shot_ms)
    )
  }

  pub(super) fn key_strip(&self) -> Div {
    let x = self.playhead;
    let keys = self.keys.clone();
    let count = keys.len();
    div()
      .flex()
      .items_center()
      .gap_2()
      .h(px(18.))
      .child(div().flex_none().text_color(rgb(MUTED)).child(format!(
        "{count} camera {}",
        if count == 1 { "key" } else { "keys" }
      )))
      .child(
        canvas(
          |_, _, _| {},
          move |bounds, (), window, _| {
            let width = (f32::from(bounds.size.width) - 3.).max(0.);
            let mut tick = |start: f32, end: f32, inset: f32, color| {
              window.paint_quad(fill(
                Bounds::from_corners(
                  point(bounds.left() + px(start), bounds.top() + px(inset)),
                  point(bounds.left() + px(end), bounds.bottom() - px(inset)),
                ),
                rgb(color),
              ));
            };
            tick(0., width + 3., 6., BORDER);
            for key in &keys {
              tick(key * width, key * width + 3., 3., ACCENT);
            }
            tick(x * width, x * width + 2., 0., PLAYHEAD);
          },
        )
        .flex_1()
        .h(px(14.)),
      )
  }
}

impl Review {
  pub(super) fn monitor_readout(&self) -> Option<Readout> {
    let sequence = self.preview.is_some();
    let timing = self.tape.timing();
    let (time, sample) = self.playhead_sample()?;
    let point = self.studio.view.point(sample);
    let (index, source) = self.tape_shots().nth(point.row)?;
    let id = self.shot_id(index);
    let shot_ms = timing.shot_ms(point.row, time);
    let recipe = &self.tape.recipe;
    let shot = recipe.shots.get(id);
    let suggested = (!sequence)
      .then(|| crate::effects::recommend(self.clip_at(index), None).ok())
      .flatten();
    let path = if sequence {
      shot.and_then(|s| s.camera.as_ref())
    } else {
      suggested.as_ref()
    };
    let bypass = sequence && shot.is_some_and(|s| s.bypass.camera);
    let state = match (sequence, path.is_some(), bypass) {
      (_, false, _) => CameraState::FullFrame,
      (false, true, _) => CameraState::Suggested,
      (true, true, true) => CameraState::Bypassed,
      (true, true, false) => CameraState::Applied,
    };
    let camera = path
      .filter(|_| !bypass)
      .map(|path| path.at(point.source_ms, shot_ms as f64))
      .unwrap_or_default()
      .constrained(source_aspect(self.clip_at(index)));
    let speed = speed_label(timing.rate_at(point.row, time as f64));
    // The small rail is always in output time. Convert absolute source keys
    // through the same retime curve as the viewer, including held frames.
    let span = timing.body_duration(point.row);
    let fraction = |ms: u64| (ms as f32 / span.max(1) as f32).clamp(0., 1.);
    let keys = path
      .filter(|_| self.studio.details)
      .map(|path: &CameraPath| {
        path
          .output_keys(timing, point.row, &source)
          .into_iter()
          .map(|t| fraction(timing.shot_ms(point.row, t)))
          .collect()
      })
      .unwrap_or_default();

    Some(Readout {
      camera,
      state,
      shot_ms,
      source_ms: timing.source_ms(point.row, time),
      source_file: self.clip_at(index).recording_name().to_owned(),
      image: self.clip_at(index).image_sha256.is_some(),
      speed,
      keys,
      playhead: fraction(shot_ms),
    })
  }
}

pub(in crate::review) fn speed_label(rate: f64) -> String {
  if rate == 0. {
    "Freeze".into()
  } else {
    format!("{rate:.2}×")
  }
}

impl Review {
  pub(super) fn readout_space(&self, width: Pixels, inspector: bool) -> (f32, f32) {
    // In dual mode the clock moves to the timeline header. Spend some
    // of its width on distinguishing this readout from the left viewer.
    let (fixed, button) = if width < px(610.) {
      (285., 25.)
    } else {
      (311., 32.)
    };
    let buttons = 1 + u8::from(!inspector) + u8::from(self.visible.len() > 1);
    let extra = if self.dual_view() { 108. - 56. } else { 0. };
    let perspectives = if !self.supports_perspectives() {
      0.
    } else if width < px(540.) {
      30.
    } else if width < px(790.) {
      86.
    } else {
      148.
    };
    let available = f32::from(width) - fixed - button * f32::from(buttons) + extra - perspectives;
    let meter = if self.active_cadence().is_none() || available < 176. {
      0.
    } else if available < 268. {
      38.
    } else {
      62.
    };
    (available - meter, meter)
  }

  pub(in crate::review) fn monitor_sections(&self, width: u16, inspector: bool) -> Vec<Section> {
    if self.preview.is_none() || self.comparison.active() || self.viewer_skim().is_some() {
      return Vec::new();
    }
    if self.scene_readout(0.).is_some() || self.program_hidden() || !self.layer_filter().is_empty()
    {
      return Vec::new();
    }
    let Some((time, sample)) = self.playhead_sample() else {
      return Vec::new();
    };
    if sample.second.is_some() {
      return vec![Section::Transition];
    }
    let clock = format_time(self.tape.timing().source_ms(sample.first.row, time));
    let layout = Layout::for_space(
      self.readout_space(px(f32::from(width)), inspector).0,
      &clock,
      self.studio.view,
      self.studio.details && !inspector,
    );
    let mut sections = Vec::new();
    if layout.camera {
      sections.push(Section::Camera);
    }
    if layout.speed {
      sections.push(Section::Speed);
    }
    sections
  }
}

#[derive(Debug, PartialEq, Eq)]
struct Layout {
  camera: bool,
  speed: bool,
  coordinates: bool,
  stacked: bool,
  stem: bool,
}

impl Layout {
  fn for_space(space: f32, clock: &str, view: View, details: bool) -> Self {
    // The clock uses 11 px Menlo. Allow timestamps longer than one hour.
    let spare = space - (30. + clock.len() as f32 * 6.7);
    let framing = view.is_framing();
    let camera = (framing && spare >= 68.) || (view == View::Program && spare >= 144.);
    let speed = spare >= if framing { 144. } else { 76. };
    let coordinates = camera && !details && spare >= 435.;
    let name = spare
      - if camera { 68. } else { 0. }
      - if speed { 76. } else { 0. }
      - if coordinates { 171. } else { 0. };
    Self {
      camera,
      speed,
      coordinates,
      stacked: name < 85.,
      stem: name < 175.,
    }
  }
}

impl Readout {
  fn recording(&self, clock: String, layout: &Layout, dual: bool, layered: bool) -> Stateful<Div> {
    let file = &self.source_file;
    let name = if layout.stem {
      recording_stem(file)
    } else {
      file
    };
    let label = source_label(name)
      .text_color(rgb(MUTED))
      .when(layout.stem, |label| label.text_size(px(10.)));
    let identity = if layered {
      "V1"
    } else if dual {
      "Timeline source"
    } else {
      "SRC"
    };
    let source = div()
      .flex_none()
      .flex()
      .items_center()
      .gap_1()
      .child(
        div()
          .text_size(px(10.))
          .text_color(rgb(MUTED))
          .child(identity),
      )
      .child(
        timecode(clock.clone())
          .text_color(rgb(TEXT))
          .text_size(px(11.)),
      );
    div()
      .id("studio-readout")
      .flex_1()
      .min_w(px(0.))
      .overflow_hidden()
      .flex()
      .tooltip(hint(format!(
        "{file}    {identity} {clock}\n{}\n{}",
        self.description(),
        if self.image {
          "Find image in Media Pool    ⌥⇧F"
        } else {
          "Find related clips    ⌥⇧F\nShift-click to find the recording"
        }
      )))
      .when_else(
        layout.stacked,
        |r| r.flex_col().line_height(px(14.)),
        |r| r.items_center().gap_2(),
      )
      .child(source)
      .child(label.when_else(layout.stacked, |d| d.w_full(), |d| d.flex_1()))
  }

  pub(super) fn controls(
    &self,
    viewer: &Review,
    space: f32,
    details: bool,
    cx: &Context<Review>,
  ) -> Div {
    let view = viewer.studio.view;
    let clock = format_time(self.source_ms);
    let layout = Layout::for_space(space, &clock, view, details);
    let image = self.image;
    let source = self
      .recording(
        clock,
        &layout,
        viewer.dual_view(),
        viewer.preview.is_some() && viewer.tape.recipe.scene.is_some(),
      )
      .role(gpui::Role::Button)
      .aria_label("Find source in the Media Pool")
      .aria_description(if image {
        "Show the still image in Clips."
      } else {
        "Show clips from this recording. Shift-click for the whole recording."
      })
      .cursor_pointer()
      .rounded(px(3.))
      .hover(|s| s.bg(rgb(BORDER)))
      .on_click(cx.listener(move |v, e: &gpui::ClickEvent, w, cx| {
        let to = if e.modifiers().shift && !image {
          Destination::Files
        } else {
          Destination::Clips
        };
        v.find_source(None, to, w, cx);
      }));
    #[cfg(feature = "visual-tests")]
    let source = source.child(viewer.measure_monitor("studio-readout"));
    let metric = |icon: Icon, color, value: String| {
      div()
        .flex_none()
        .flex()
        .items_center()
        .gap_1()
        .h(px(26.))
        .px_1()
        .child(icon.glyph(color).size(px(14.)))
        .child(timecode(value).text_size(px(11.)).text_color(rgb(TEXT)))
    };
    div()
      .flex()
      .flex_1()
      .min_w(px(0.))
      .items_center()
      .gap(px(2.))
      .px_1()
      .child(source)
      .when(layout.camera, |row| {
        let c = self.camera;
        let bypass = self.state == CameraState::Bypassed;
        let zoom = if bypass {
          "Off".to_owned()
        } else {
          format!("{:.2}×", c.zoom)
        };
        let camera = metric(Icon::Crop, if bypass { TRANSITION } else { ACCENT }, zoom).when(
          layout.coordinates && !bypass,
          |d| {
            d.child(div().ml_1().text_color(rgb(MUTED)).child(format!(
              "X {:.1}%   Y {:.1}%   {:+.1}°",
              100. * c.center_x,
              100. * c.center_y,
              c.roll_deg
            )))
          },
        );
        row.child(viewer.inspect_button(
          "studio-camera",
          Section::Camera,
          format!("Inspect camera    {}", self.framing_label(false)),
          camera,
          cx,
        ))
      })
      .when(layout.speed, |row| {
        row.child(viewer.inspect_button(
          "studio-speed",
          Section::Speed,
          format!(
            "Inspect speed    {}    Shot {}",
            self.speed,
            format_time(self.shot_ms)
          ),
          metric(Icon::Speed, SPEED, self.speed.clone()),
          cx,
        ))
      })
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn monitor_keeps_the_source_clock_and_prioritizes_the_active_view() {
    let fit = |space, view| Layout::for_space(space, "00:04.990", view, false);
    let tiny = fit(125., View::Program);
    assert!(tiny.stacked && !tiny.camera && !tiny.speed);
    let camera = fit(180., View::FramingFollow);
    let program = fit(180., View::Program);
    assert!(camera.camera && !camera.speed);
    assert!(!program.camera && program.speed);
    let wide = fit(375., View::Program);
    assert!(wide.camera && wide.speed && !wide.coordinates && !wide.stacked);
    assert!(fit(770., View::Framing).coordinates);
    assert!(!Layout::for_space(770., "00:04.990", View::Program, true).coordinates);
    for view in [View::Source, View::SourceIncoming, View::SourceFollow] {
      let original = fit(770., view);
      assert!(original.speed && !original.camera && !original.coordinates);
    }
  }

  #[test]
  fn long_timestamps_and_holds_keep_complete_values() {
    let short = Layout::for_space(240., "01:34.001", View::Program, false);
    let long = Layout::for_space(240., "22:01:34.001", View::Program, false);
    assert!(short.speed && short.camera);
    assert!(long.stacked && long.speed && !long.camera);
    assert_eq!(speed_label(0.), "Freeze");
    assert_eq!(speed_label(16.), "16.00×");
  }
}
