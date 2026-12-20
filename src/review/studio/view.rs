//! Viewer tabs, playback comparisons and optional shot details.
use super::*;

fn source_clock(source_ms: u64) -> Div {
  timecode(format_time(source_ms))
    .text_color(rgb(ACCENT))
    .text_size(px(14.))
}

pub(super) fn playback_summary(stats: &cadence::Cadence) -> String {
  let mut text = format!(
    "{} frames shown    {} skipped    {} stalls",
    stats.presented, stats.skipped, stats.stalls
  );
  if let Some(at) = stats.gap_after_ms {
    text.push_str(&format!(
      "\nLongest gap  {} ms after {}",
      stats.longest_gap_ms,
      playhead::format(at)
    ));
  }
  text
}

fn rate_meter(stats: &cadence::Cadence, width: f32, interactive: bool) -> Stateful<Div> {
  use cadence::Status;
  let (color, description) = match stats.status {
    Status::Measuring => (MUTED, "Measuring preview speed"),
    Status::OnTime => (0x73dba0, "Playing in real time"),
    Status::Slow => (GOLD, "Preview fell behind"),
    Status::Stalled => (PLAYHEAD, "Waiting for the next picture"),
  };
  let value = stats.fps.map_or_else(|| "–".to_owned(), |n| n.to_string());
  let label = format!("{description}   ·   {value} / {} fps", render::FPS);
  let mut tip = format!("{label}\n{}", playback_summary(stats));
  if interactive {
    tip.push_str("\nClick for playback resolution and performance");
  }
  div()
    .id("preview-rate")
    .role(if interactive {
      gpui::Role::Button
    } else {
      gpui::Role::Meter
    })
    .aria_label(if interactive {
      format!("Playback settings. {label}")
    } else {
      label
    })
    .tooltip(hint(tip))
    .flex_none()
    .w(px(width - 2.))
    .h(px(23.))
    .flex()
    .items_center()
    .justify_center()
    .gap(px(4.))
    .bg(rgb(BASE))
    .rounded(px(3.))
    .text_color(rgb(color))
    .child(div().size(px(6.)).rounded_full().bg(rgb(color)))
    .child(timecode(value).text_size(px(11.)))
    .when(width > 38., |d| {
      d.child(div().text_color(rgb(MUTED)).child("fps"))
    })
}

impl Review {
  pub(in crate::review) fn timebase_hint(&self) -> String {
    let mut tip = format!(
      "Playback resolution   ·   {}\nTimeline and export   ·   {} fps",
      self.studio.playback_resolution.name(),
      render::FPS
    );
    if let Some(monitor) = &self.studio.monitor
      && let Some(stats) = &monitor.report.cadence
      && stats.presented > 0
    {
      let label = if monitor.rate == 0. {
        "Last preview"
      } else {
        "Preview"
      };
      tip.push_str(&format!("\n{label}    {}", playback_summary(stats)));
    }
    tip
  }

  pub(super) fn active_cadence(&self) -> Option<&cadence::Cadence> {
    let monitor = self.studio.monitor.as_ref()?;
    monitor
      .report
      .cadence
      .as_ref()
      .filter(|_| monitor.rate == 1.)
  }

  pub(in crate::review) fn inspect_button(
    &self,
    id: &'static str,
    section: Section,
    label: String,
    contents: Div,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let enabled = !self.notes.composing() && !self.comparison.active();
    let tip = if enabled {
      label
    } else {
      "Finish reviewing the current note or cut first".into()
    };
    let button = contents
      .id(id)
      .role(gpui::Role::Button)
      .aria_label(tip.clone())
      .rounded(px(3.))
      .tooltip(hint(tip));
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor(id));
    button.when(enabled, |b| {
      b.cursor_pointer()
        .hover(|s| s.bg(rgb(BORDER)))
        .on_click(cx.listener(move |v, _, w, cx| {
          v.set_panels(None, Some(true));
          v.inspect_shot_section(section, cx);
          v.focus_player(w, cx);
          cx.notify();
        }))
    })
  }

  pub(in crate::review) fn studio_bar(
    &self,
    clip: &Clip,
    inspector: bool,
    width: Pixels,
    window: &Window,
    cx: &Context<Self>,
  ) -> Div {
    if self.comparison.active() || self.visible.is_empty() {
      return div();
    }
    if let Some(point) = self.program_transition_preview() {
      let from = self.shot_id(self.tape.shot_key(point.row));
      let to = self.shot_id(self.tape.shot_key(point.row + 1));
      let time = self.transition_preview_time(point);
      let label = if self.show_transition_curve(point) {
        format!(
          "{:?}  ·  {:.0}%",
          point.transition.kind,
          point.video_progress(time) * 100.
        )
      } else {
        format!(
          "{:?}  ·  {} ms",
          point.transition.kind, point.transition.duration_ms
        )
      };
      return section_header("Preview")
        .gap_2()
        .text_color(rgb(TRANSITION))
        .child(
          div()
            .flex_1()
            .min_w(px(0.))
            .truncate()
            .text_ellipsis_middle()
            .text_color(rgb(TEXT))
            .child(format!("{from}  →  {to}")),
        )
        .when(width > px(335.), |d| {
          d.child(div().flex_none().child(label))
        })
        .child(timecode(format_time(time)).text_size(px(14.)));
    }
    if let Some(frame) = self.viewer_skim()
      && let skim::Item::Pool(item) = frame.item
    {
      return section_header("Skim")
        .bg(rgb(SELECTED))
        .text_color(rgb(ACCENT))
        .child(source_label(item.recording_name(self).unwrap_or_default()).flex_1())
        .child(source_clock(frame.source_ms));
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
    let perspectives = self.supports_perspectives();
    let framing = view.is_framing();
    let compact = width < px(610.);
    let (space, meter) = self.readout_space(width, inspector);
    let overlap = self
      .playhead_sample()
      .and_then(|(time, s)| self.monitor_overlap(time, s));
    let details = self.studio.details && !(sequence && inspector);
    let info = (sequence || framing || details)
      .then(|| self.monitor_readout())
      .flatten();
    let description = info
      .as_ref()
      .map(|info| info.description())
      .unwrap_or_default();
    let tab =
      |id: &'static str, label: &'static str, active: bool, next: View, tip: &'static str| {
        let button = tab_button(id, label, active)
          .role(gpui::Role::Button)
          .aria_label(label)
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
            view.clear_layer_pair();
            view.tape.layers.filter = Default::default();
            view.tape.layers.picker = Default::default();
            view.set_monitor_view(next, cx);
            view.focus_player(window, cx);
          }))
      };

    let controls = div()
      .flex()
      .items_center()
      .gap(px(2.))
      .h(px(35.))
      .when(perspectives, |bar| {
        bar.child(self.perspective_controls(width, cx))
      })
      .when(sequence && !perspectives, |bar| {
        bar.child(tab(
          "studio-program",
          "Program",
          program
            && self.layer_comparison().is_none()
            && self.output_comparison().is_none()
            && self.layer_filter().is_empty(),
          View::Program,
          "Watch the edited sequence on its own",
        ))
      })
      .child(tab(
        "studio-source",
        if sequence && self.tape.recipe.scene.is_some() {
          "V1 source"
        } else {
          "Source"
        },
        !program && !framing && self.output_comparison().is_none(),
        self.inspection_view(false),
        if sequence && self.tape.recipe.scene.is_some() {
          "Inspect V1 before compositing    Hold B"
        } else {
          "Show the original picture at the playhead    Hold B"
        },
      ))
      .child(tab(
        "studio-framing",
        "Framing",
        framing && self.output_comparison().is_none(),
        self.inspection_view(true),
        "Teal marks the crop. Amber marks the subject when available.    G",
      ))
      .when(sequence, |bar| {
        let eye = icon_button(
          "hold-source",
          Icon::Original,
          self.studio.previous.is_some(),
          if self.tape.recipe.scene.is_some() {
            if self.comparing_versions() {
              "Hold to see V1 before compositing"
            } else {
              "Hold to see V1 before compositing    B"
            }
          } else if self.comparing_versions() {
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
      .when_some(
        self.active_cadence().filter(|_| meter > 0.),
        |bar, stats| {
          let interactive = sequence && !self.active_panels().cinema;
          let meter = rate_meter(stats, meter, interactive);
          bar.child(if interactive {
            self.playback_toggle(meter, "preview-rate", cx)
          } else {
            meter
          })
        },
      )
      .when(self.source_proxy(), |bar| bar.child(proxy_label()))
      .child(if !self.solo_tracks().is_empty() {
        self.solo_exit(space, cx).into_any_element()
      } else if !self.visibility_preview().is_empty() {
        self.visibility_controls(space, cx).into_any_element()
      } else if let Some(status) = self.scene_readout(space) {
        div()
          .flex_1()
          .min_w(px(0.))
          .px_1()
          .truncate()
          .text_size(px(11.))
          .text_color(rgb(GOLD))
          .child(status)
          .into_any_element()
      } else if self.program_hidden() {
        self.hidden_layers_button(space, cx).into_any_element()
      } else if let Some(join) = overlap {
        self.overlap_controls(join, space, cx).into_any_element()
      } else if let Some(i) = info.as_ref().filter(|_| sequence) {
        i.controls(self, space, details, cx).into_any_element()
      } else {
        let body = if let Some(i) = info.as_ref().filter(|_| framing && !details) {
          div().child(i.framing_label(compact))
        } else {
          source_label(clip.recording_name())
        };
        let tip = if info.is_some() {
          format!("{}\n{description}", clip.recording_tip())
        } else {
          clip.input_tip()
        };
        body
          .id("studio-readout")
          .flex_1()
          .min_w(px(0.))
          .px_1()
          .text_size(px(11.))
          .text_color(rgb(if framing { ACCENT } else { MUTED }))
          .tooltip(hint(tip))
          .into_any_element()
      })
      .when(!sequence, |bar| bar.child(self.flag_controls(cx)))
      .when(
        sequence
          && self.visible.len() > 1
          && self.tape.marked_range().is_none()
          && (self.sequence_timeline_mode() == observer::TimelineMode::Tracks
            || self.studio.looped_join().is_some()),
        |bar| {
          bar.child(
            icon_button(
              "studio-loop",
              Icon::Loop,
              self.studio.loop_range().is_some(),
              if self.studio.looped_shot().is_some() {
                "Stop looping this shot"
              } else {
                "Loop the cut and surrounding frames"
              },
            )
            .when(compact, |b| b.w(px(23.)))
            .on_click(cx.listener(|view, _, window, cx| {
              view.loop_join(cx);
              view.focus_player(window, cx);
            })),
          )
        },
      )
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
      .when(!self.dual_view(), |bar| {
        bar.child(
          self
            .viewer_clock(playhead::Target::Primary, window, cx)
            .ml_1(),
        )
      });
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
            .child(
              div()
                .text_size(px(if compact { 10. } else { 11. }))
                .text_color(rgb(TEXT))
                .child(description),
            )
            .when(!readout.keys.is_empty(), |bar| {
              bar.child(readout.key_strip())
            })
            .when(sequence, |bar| bar.child(self.bypass_strip(cx)))
        })
      })
  }

  fn render_progress(&self, cx: &Context<Self>) -> Option<Div> {
    let job = self.latest_render()?;
    let status = job.status;
    if !matches!(status, "running" | "cancelling" | "failed") {
      return None;
    }
    let id = job.id;
    let file = match &job.sequence_id {
      Some(id) => format!("{id} · {}", job.output),
      None => job.output.clone(),
    };
    let earlier = status == "running" && job.changes(self).is_some_and(jobs::Changes::any);
    let label = match status {
      "failed" => format!(
        "Render failed   {}",
        job.error.as_deref().unwrap_or_default()
      ),
      "cancelling" => format!("Stopping   {file}"),
      _ => {
        let title = if earlier {
          "Rendering earlier edit"
        } else if job.audio == Some(render::AudioMode::CopyMusic) {
          "Rendering with original AAC"
        } else {
          "Rendering"
        };
        format!("{title}   {file}    {:.0}%", job.progress() * 100.)
      }
    };
    Some(
      div()
        .flex()
        .when(earlier, |row| row.text_color(rgb(GOLD)))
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
