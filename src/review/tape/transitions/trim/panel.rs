use super::*;

impl Review {
  pub(in crate::review::tape::transitions) fn transition_handles(
    &self,
    point: EditPoint,
    cx: &Context<Self>,
  ) -> Div {
    let handles = point.handles;
    let reserve =
      |id: &'static str, name: &'static str, available: Option<u64>, tip: &'static str| {
        let text = available.map_or_else(|| "Still".to_owned(), |ms| format!("{ms} ms"));
        div()
          .id(id)
          .flex()
          .items_center()
          .gap_1()
          .min_w(px(0.))
          .flex_1()
          .tooltip(hint(format!("{tip}    {text}")))
          .child(div().text_color(rgb(MUTED)).child(name))
          .child(
            timecode(text)
              .text_size(px(10.))
              .text_color(rgb(if available == Some(0) {
                TRANSITION
              } else {
                TEXT
              }))
              .truncate(),
          )
      };
    let mut alignment = point.transition.alignment;
    if alignment.is_overlap() {
      alignment = Alignment::Center;
    }
    let possible = self.tape.timing().can_make_room(point, alignment);
    let id = "transition-trim";
    let tip = if possible {
      format!(
        "Preview trim for transition    {}\nCheck both source edges and the new length before applying",
        alignment.label()
      )
    } else {
      "No room for this alignment, even after trimming".into()
    };
    let button = icon_button(id, Icon::Trim, false, tip).size(px(22.));
    let button = if possible && self.can_edit_transition() {
      #[cfg(feature = "visual-tests")]
      let button = button.when(self.offscreen, |b| b.child(self.measure_monitor(id)));
      button.on_click(cx.listener(move |v, _, w, cx| {
        v.focus_player(w, cx);
        v.open_trim(point, alignment, cx);
      }))
    } else {
      button.cursor_default().opacity(0.35)
    };
    div()
      .flex()
      .items_center()
      .gap_1()
      .h(px(24.))
      .text_size(px(10.))
      .child(reserve(
        "available-tail",
        "A tail",
        handles.outgoing_tail_ms,
        "Unused media after the first out point at its edge speed",
      ))
      .child(reserve(
        "available-head",
        "B head",
        handles.incoming_head_ms,
        "Unused media before the second in point at its edge speed",
      ))
      .child(button)
  }

  fn trim_alignment(&self, t: &TransitionTrim, cx: &Context<Self>) -> Div {
    let point = t.plan.edit;
    let choices = [
      ("trim-align-start", Icon::StartOnCut, Alignment::Start),
      ("trim-align-center", Icon::CenterOnCut, Alignment::Center),
      ("trim-align-end", Icon::EndOnCut, Alignment::End),
    ];
    div()
      .flex()
      .items_center()
      .gap_1()
      .h(px(25.))
      .child(div().flex_1().child(point.transition.alignment.label()))
      .children(choices.map(|(id, icon, alignment)| {
        let max = t.limits.get(alignment);
        let selected = alignment == point.transition.alignment;
        let button = icon_button(
          id,
          icon,
          selected,
          format!("{}    Up to {max} ms", alignment.label()),
        )
        .w(px(31.))
        .h(px(22.));
        if max == 0 {
          return button.opacity(0.35).cursor_default();
        }
        #[cfg(feature = "visual-tests")]
        let button = button.when(self.offscreen, |b| b.child(self.measure_monitor(id)));
        button.on_click(cx.listener(move |v, _, _, cx| {
          if let Some(t) = &v.transition_trim {
            let min = if alignment == Alignment::Center { 2 } else { 1 };
            let duration = point.transition.duration_ms.clamp(min, max);
            if let Err(e) = v.preview_transition_trim(
              t.original,
              alignment,
              Some(point.transition.kind),
              Some(duration),
              t.at,
              cx,
            ) {
              v.status = Some(e);
            }
            cx.notify();
          }
        }))
      }))
  }

  pub(in crate::review::tape::transitions) fn trim_panel(
    &self,
    t: &TransitionTrim,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let button = |id, icon, tip: &'static str, enabled, active| {
      let b = icon_button(id, icon, active, tip).size(px(23.));
      if enabled {
        #[cfg(feature = "visual-tests")]
        let b = b.when(self.offscreen, |b| b.child(self.measure_monitor(id)));
        b
      } else {
        b.cursor_default().opacity(0.35)
      }
    };
    let cancel = button(
      "trim-cancel",
      Icon::Close,
      "Cancel trim preview    Esc",
      true,
      false,
    )
    .on_click(cx.listener(|v, _, _, cx| {
      let _ = v.cancel_transition_trim(cx);
    }));
    let accept = button(
      "trim-apply",
      Icon::Check,
      "Apply trim and transition together    Enter",
      t.valid,
      true,
    )
    .when(t.valid, |b| {
      b.on_click(cx.listener(|v, _, _, cx| v.confirm_trim(cx)))
    });
    let field = |ms| {
      let (id, tip) = if ms {
        ("trim-ms", "Blend duration in milliseconds")
      } else {
        ("trim-frames", "Blend duration in frames")
      };
      let max = t.limit(ms);
      let enabled = max > 0;
      self
        .clip_number(
          id,
          tip,
          format!("Up to {max}"),
          t.field(ms),
          (t.ms == ms).then_some(t.valid),
          enabled,
        )
        .w(px(if ms { 66. } else { 46. }))
        .when(enabled, |b| {
          b.on_click(cx.listener(move |v, _, _, cx| {
            if let Some(t) = v.transition_trim.as_mut() {
              t.ms = ms;
              t.number = Default::default();
              t.valid = true;
              cx.notify();
            }
          }))
        })
    };
    let plan = t.plan;
    let edit = plan.edit;
    let line = |id: &'static str, label: &'static str, a: u64, b: u64, detail: String| {
      let tip = format!(
        "{label}    {} → {}\n{detail}",
        format_time(a),
        format_time(b)
      );
      div()
        .id(id)
        .h(px(20.))
        .flex()
        .items_center()
        .gap_1()
        .text_size(px(10.))
        .aria_label(tip.clone())
        .tooltip(hint(tip))
        .child(div().text_color(rgb(MUTED)).flex_1().child(label))
        .child(
          timecode(format_time(a))
            .text_size(px(10.))
            .truncate()
            .text_ellipsis_start(),
        )
        .child(div().text_color(rgb(MUTED)).child("→"))
        .child(
          timecode(format_time(b))
            .text_size(px(10.))
            .truncate()
            .text_ellipsis_start()
            .text_color(rgb(if a == b { MUTED } else { TRANSITION })),
        )
    };
    let description = |row, removed| {
      let shot = self.shot_id(self.tape.shot_key(row));
      format!("{shot} · {removed} ms removed from the retained shot")
    };
    let a = plan.outgoing;
    let b = plan.incoming;
    let total = if t.valid {
      format!("Total  {}", format_time(plan.duration_ms))
    } else {
      format!("Max {} ms", t.max())
    };
    let delta = if !t.valid {
      "Check duration".into()
    } else if plan.timeline_delta_ms == 0 {
      "Length unchanged".into()
    } else {
      format!("Timeline {:+} ms", plan.timeline_delta_ms)
    };
    // Keep the warning alongside the confirmation controls. A separate
    // warning row would push the preview timecodes below a short viewer.
    let warning = t.soundtrack.filter(|_| t.valid);
    let title = warning.map_or_else(
      || format!("Trim · {:?}", edit.transition.kind),
      |s| s.label().to_owned(),
    );
    div()
      .id("trim-review")
      .on_mouse_down_out(cx.listener(|v, _, _, cx| {
        let _ = v.cancel_transition_trim(cx);
      }))
      .child(
        div()
          .flex()
          .items_center()
          .h(px(26.))
          .gap_1()
          .child(Icon::Trim.glyph(TRANSITION))
          .child(
            div()
              .id("trim-title")
              .flex_1()
              .min_w(px(0.))
              .truncate()
              .when(warning.is_some(), |d| d.text_size(px(10.)))
              .text_color(rgb(TRANSITION))
              .tooltip(hint(title.clone()))
              .child(title),
          )
          .child(cancel)
          .child(accept),
      )
      .child(self.trim_alignment(t, cx))
      .child(
        div()
          .flex()
          .items_center()
          .gap_1()
          .h(px(26.))
          .text_color(rgb(MUTED))
          .child(div().flex_1().child("Duration"))
          .child(field(false))
          .child(
            if frame_start(t.value(false)) == edit.transition.duration_ms {
              "fr"
            } else {
              "≈fr"
            },
          )
          .child(field(true))
          .child("ms"),
      )
      .child(
        div()
          .when(!t.valid, |d| d.opacity(0.38))
          .child(line(
            "trim-out",
            "A out",
            a.before_ms,
            a.after_ms,
            description(edit.row, a.removed_output_ms),
          ))
          .child(line(
            "trim-in",
            "B in",
            b.before_ms,
            b.after_ms,
            description(edit.row + 1, b.removed_output_ms),
          ))
          .child(line(
            "trim-cut",
            "Cut",
            plan.previous_cut_ms,
            edit.anchor(),
            "Output time of the cut".into(),
          )),
      )
      .child(
        div()
          .h(px(22.))
          .flex()
          .gap_1()
          .items_center()
          .justify_between()
          .text_size(px(10.))
          .text_color(rgb(if !t.valid {
            PLAYHEAD
          } else if plan.timeline_delta_ms != 0 {
            TRANSITION
          } else {
            ACCENT
          }))
          .child(div().truncate().child(delta))
          .child(timecode(total).text_size(px(10.))),
      )
      .child(self.transition_positions(edit, true, cx))
  }
}
