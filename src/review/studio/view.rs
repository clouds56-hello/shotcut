//! Monitor controls follow the timeline sample used to render the picture.
//! The library can inspect a suggestion without changing any edit decisions.
use super::*;
use crate::{compositor::Camera, effects::CameraPath, timing::TransitionKind};
use gpui::{fill, point};

struct Readout {
  camera: Camera,
  state: &'static str,
  shot_ms: u64,
  source_ms: u64,
  source_file: String,
  speed: String,
  transition: Option<String>,
  keys: Vec<f32>,
  playhead: f32,
}

impl Readout {
  fn framing_label(&self, compact: bool) -> String {
    let c = self.camera;
    if compact {
      return format!("{}   {:.2}×", self.state, c.zoom);
    }
    format!(
      "{}   {:.2}×   X {:.1}%   Y {:.1}%   {:+.1}°",
      self.state,
      c.zoom,
      100. * c.center_x,
      100. * c.center_y,
      c.roll_deg,
    )
  }

  fn description(&self) -> String {
    format!(
      "{}   ·   {}   ·   {}",
      self.framing_label(false),
      self.speed,
      format_time(self.shot_ms)
    )
  }

  fn key_strip(&self) -> Div {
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

fn source_clock(source_ms: u64) -> Div {
  timecode(format_time(source_ms))
    .text_color(rgb(ACCENT))
    .text_size(px(14.))
}

fn transition_label(kind: TransitionKind, progress: f64) -> String {
  let name = match kind {
    TransitionKind::Cut => "Cut",
    TransitionKind::Dissolve => "Dissolve",
    TransitionKind::Fade => "Fade",
    TransitionKind::Whip => "Whip",
    TransitionKind::Blur => "Blur",
  };
  format!("{name} {:.0}%", progress * 100.)
}

impl Review {
  fn monitor_readout(&self) -> Option<Readout> {
    let sequence = self.preview.is_some();
    let timing = self.tape.timing();
    if timing.is_empty() {
      return None;
    }
    let time = self
      .tape_position()
      .min(timing.duration_ms().saturating_sub(1));
    let sample = timing.sample(time as f64);
    let point = self.studio.view.point(sample);
    let (index, source) = self.tape_shots().nth(point.row)?;
    let id = self.shot_id(index);
    let shot_ms = time.saturating_sub(timing.start_ms(point.row));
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
      (_, false, _) => "Full frame",
      (false, true, _) => "Suggested",
      (true, true, true) => "Bypassed",
      (true, true, false) => "Applied",
    };
    let camera = path
      .filter(|_| !bypass)
      .map(|path| path.at(point.source_ms, shot_ms as f64))
      .unwrap_or_default();
    let rate = shot
      .filter(|s| sequence && !s.bypass.speed)
      .map_or(1., |s| s.speed.rate_at(point.source_ms.round() as u64));
    let speed = if point.frozen {
      "Freeze".into()
    } else {
      format!("Speed {rate:.2}×")
    };
    let transition = sample
      .second
      .map(|_| transition_label(sample.kind, sample.progress));

    // The small rail is always in output time. Convert absolute source keys
    // through the same retime curve as the viewer, including held frames.
    let span = timing.end_ms(point.row) - timing.start_ms(point.row);
    let fraction = |ms: u64| (ms as f32 / span.max(1) as f32).clamp(0., 1.);
    let keys = path
      .filter(|_| self.studio.details)
      .map(|path: &CameraPath| {
        path
          .output_keys(timing, point.row, &source)
          .into_iter()
          .map(|t| fraction(t.saturating_sub(timing.start_ms(point.row))))
          .collect()
      })
      .unwrap_or_default();

    Some(Readout {
      camera,
      state,
      shot_ms,
      source_ms: point.source_ms.round() as u64,
      source_file: self.clip_at(index).source_file.clone(),
      speed,
      transition,
      keys,
      playhead: fraction(shot_ms),
    })
  }

  pub(in crate::review) fn studio_bar(
    &self,
    clip: &Clip,
    inspector: bool,
    compact: bool,
    window: &Window,
    cx: &Context<Self>,
  ) -> Div {
    if self.comparison.active() || self.visible.is_empty() {
      return div();
    }
    if let Some(frame) = self.viewer_skim()
      && let skim::Item::Clip(index) | skim::Item::Tape(index) = frame.item
    {
      return section_header("Skim")
        .bg(rgb(SELECTED))
        .text_color(rgb(ACCENT))
        .child(source_label(self.clip_at(index).recording_name()).flex_1())
        .child(source_clock(frame.source_ms));
    }
    let sequence = self.preview.is_some();
    let view = self.studio.view;
    let program = sequence && view == View::Program;
    let framing = view.is_framing();
    let locked = view.locked_side();
    let details = self.studio.details && !(sequence && inspector);
    let info = (sequence || framing || details)
      .then(|| self.monitor_readout())
      .flatten();
    let description = info.as_ref().map(Readout::description).unwrap_or_default();
    let overlap = info.as_ref().and_then(|i| i.transition.as_deref());
    let summary = overlap.map_or_else(
      || description.clone(),
      |join| format!("{join}   ·   {description}"),
    );
    let source_view = |side| View::single(framing, (locked != Some(side)).then_some(side));
    let tab =
      |id: &'static str, label: &'static str, active: bool, next: View, tip: &'static str| {
        let button = tab_button(id, label, active)
          .role(gpui::Role::Button)
          .aria_label(match id {
            "studio-a" => "Outgoing shot",
            "studio-b" => "Incoming shot",
            _ => label,
          })
          .aria_description(tip)
          .flex_none()
          .h(px(35.))
          .px(px(if compact { 4. } else { 8. }))
          .text_size(px(11.));
        #[cfg(feature = "visual-tests")]
        let button = button.child(self.measure_monitor(id));
        button
          .tooltip(hint(tip))
          .on_click(cx.listener(move |view, _, window, cx| {
            view.set_monitor_view(next, cx);
            view.focus_player(window, cx);
          }))
      };

    let controls = div()
      .flex()
      .items_center()
      .gap(px(2.))
      .h(px(35.))
      .when(sequence, |bar| {
        bar.child(tab(
          "studio-program",
          "Program",
          program,
          View::Program,
          "Watch the edited sequence",
        ))
      })
      .child(tab(
        "studio-source",
        "Source",
        !program && !framing,
        self.inspection_view(false),
        "Show the original picture at the playhead    Hold B",
      ))
      .child(tab(
        "studio-framing",
        "Framing",
        framing,
        self.inspection_view(true),
        "Teal marks the crop. Amber marks the subject when available.    G",
      ))
      .when(sequence, |bar| {
        let eye = icon_button(
          "hold-source",
          Icon::Original,
          self.studio.previous.is_some(),
          if self.comparing_versions() {
            "Hold to see the original picture"
          } else {
            "Hold to see the original picture    B"
          },
        )
        .when(compact, |b| b.w(px(23.)));
        #[cfg(feature = "visual-tests")]
        let eye = eye.child(self.measure_monitor("hold-source"));
        bar.child(
          eye
            .on_mouse_down(
              MouseButton::Left,
              cx.listener(|v, _, w, cx| {
                v.focus_player(w, cx);
                v.hold_original(true, cx);
              }),
            )
            .on_mouse_up(
              MouseButton::Left,
              cx.listener(|v, _, _, cx| v.hold_original(false, cx)),
            )
            .on_mouse_up_out(
              MouseButton::Left,
              cx.listener(|v, _, _, cx| v.hold_original(false, cx)),
            ),
        )
      })
      .when(overlap.is_some(), |bar| {
        bar
          .child(tab(
            "studio-a",
            "A",
            locked == Some(Side::Outgoing),
            source_view(Side::Outgoing),
            if locked == Some(Side::Outgoing) {
              "Follow the timeline through transitions"
            } else {
              "Inspect the outgoing shot"
            },
          ))
          .child(tab(
            "studio-b",
            "B",
            locked == Some(Side::Incoming),
            source_view(Side::Incoming),
            if locked == Some(Side::Incoming) {
              "Follow the timeline through transitions"
            } else {
              "Inspect the incoming shot"
            },
          ))
      })
      .child(
        div()
          .id("studio-readout")
          .flex_1()
          .min_w(px(0.))
          .px_1()
          .text_size(px(11.))
          .text_color(rgb(if framing { ACCENT } else { MUTED }))
          .tooltip(hint(match info.as_ref() {
            Some(i) if sequence => format!(
              "{}    SRC {}    ·    {summary}",
              i.source_file,
              format_time(i.source_ms)
            ),
            Some(_) => format!("{}    ·    {summary}", clip.source_file),
            None => clip.source_file.clone(),
          }))
          .child({
            let name = |file: &str| {
              // Leave the last few characters of the clip ID beside the clock.
              // The tooltip always has the original name and extension.
              let label = if sequence && compact {
                std::path::Path::new(file)
                  .file_stem()
                  .and_then(|s| s.to_str())
                  .unwrap_or(file)
              } else {
                file
              };
              source_label(label).flex_1()
            };
            let row = div().flex().items_center().gap_2().overflow_hidden();
            if let Some(i) = info.as_ref().filter(|_| sequence) {
              let source = format!("SRC {}", format_time(i.source_ms));
              if let Some(join) = overlap {
                row
                  .when(compact, |r| {
                    r.flex_col()
                      .items_start()
                      .gap_0()
                      .text_size(px(10.))
                      .line_height(px(14.))
                  })
                  .child(div().flex_none().child(source))
                  .child(
                    div()
                      .flex_none()
                      .text_color(rgb(TRANSITION))
                      .child(join.to_owned()),
                  )
              } else {
                let row = row.child(div().flex_none().child(source));
                if details || inspector || compact {
                  row.child(name(&i.source_file))
                } else {
                  row.child(div().truncate().child(summary.clone()))
                }
              }
            } else if let Some(i) = info.as_ref().filter(|_| framing && !details) {
              row.child(div().truncate().child(i.framing_label(compact)))
            } else {
              row.child(name(&clip.source_file))
            }
          }),
      )
      .when(!sequence, |bar| bar.child(self.flag_controls(cx)))
      .when(sequence && self.visible.len() > 1, |bar| {
        bar.child(
          icon_button(
            "studio-loop",
            Icon::Loop,
            self.studio.repeat.is_some(),
            "Loop the cut and surrounding frames",
          )
          .when(compact, |b| b.w(px(23.)))
          .on_click(cx.listener(|view, _, window, cx| {
            view.loop_join(cx);
            view.focus_player(window, cx);
          })),
        )
      })
      .when(!sequence || !inspector, |bar| {
        bar.child(
          icon_button(
            "studio-details",
            Icon::Sliders,
            details,
            "Inspect camera keys and effect settings",
          )
          .when(compact, |b| b.w(px(23.)))
          .on_click(cx.listener(|view, _, window, cx| {
            view.studio.details = !view.studio.details;
            view.focus_player(window, cx);
            cx.notify();
          })),
        )
      })
      .when_else(
        sequence,
        |bar| bar.child(self.output_clock(window, cx).ml_1()),
        |bar| bar.child(source_clock(self.source_position(clip)).ml_1()),
      );
    div()
      .flex()
      .flex_col()
      .flex_none()
      .px_2()
      .bg(rgb(PANEL))
      .text_size(px(11.))
      .border_b_1()
      .border_color(rgb(BORDER))
      .child(controls)
      .children(self.render_progress(cx))
      .when_some(self.studio.error.clone(), |bar, error| {
        bar.child(
          div()
            .id("studio-error")
            .text_color(rgb(PLAYHEAD))
            .cursor_pointer()
            .pb_1()
            .tooltip(hint(format!("{error}    Click to dismiss")))
            .child(div().truncate().child(error))
            .on_click(cx.listener(|view, _, _, cx| {
              view.studio.error = None;
              cx.notify();
            })),
        )
      })
      .when(details, |bar| {
        bar.pb_1().when_some(info, |bar, readout| {
          bar
            .child(div().truncate().text_color(rgb(TEXT)).child(description))
            .when(!readout.keys.is_empty(), |bar| {
              bar.child(readout.key_strip())
            })
            .when(sequence, |bar| bar.child(self.bypass_strip(cx)))
        })
      })
  }

  fn render_progress(&self, cx: &Context<Self>) -> Option<Div> {
    let job = self.render_state();
    let status = job["status"].as_str()?;
    if !matches!(status, "running" | "cancelling" | "failed") {
      return None;
    }
    let id = job["id"].as_u64()?;
    let file = job["output"].as_str().unwrap_or_default();
    let file = if let Some(id) = job["sequence_id"].as_str() {
      format!("{id} · {file}")
    } else {
      file.to_owned()
    };
    let label = match status {
      "failed" => format!(
        "Render failed   {}",
        job["error"].as_str().unwrap_or_default()
      ),
      "cancelling" => format!("Stopping   {file}"),
      _ => format!(
        "Rendering   {file}    {:.0}%",
        job["progress"].as_f64().unwrap_or_default() * 100.
      ),
    };
    Some(
      div()
        .flex()
        .h(px(28.))
        .items_center()
        .gap_2()
        .child(div().flex_1().truncate().child(label))
        .when(status == "running", |row| {
          row.child(
            icon_button("cancel-render", Icon::Stop, false, "Cancel render").on_click(cx.listener(
              move |view, _, _, cx| {
                let _ = view.agent_render(
                  serde_json::json!({"op":"render","action":"cancel","id":id}),
                  cx,
                );
              },
            )),
          )
        }),
    )
  }
}
