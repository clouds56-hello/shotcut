//! A shot badge, its input row and the board toolbar share one navigation path.
use super::*;

impl Review {
  fn changes_button(
    &self,
    only: Option<usize>,
    totals: Totals,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let token = self.tape.picture_token().clone();
    let tip = format!(
      "Review the next frame change{}    Shift-click to go back\n{}",
      if only.is_some() {
        " here"
      } else {
        " in the shots shown"
      },
      summary(totals)
    );
    let id = if only.is_some() {
      "shots-local-next"
    } else {
      "shots-changes-next"
    };
    let button = div()
      .id(id)
      .role(gpui::Role::Button)
      .aria_label(tip.clone())
      .tooltip(hint(tip))
      .cursor_pointer()
      .flex_none()
      .flex()
      .items_center()
      .justify_center()
      .h(px(21.))
      .px_1()
      .rounded(px(3.))
      .bg(rgb(0x473c2d))
      .hover(|d| d.bg(rgb(0x594a34)))
      .text_size(px(11.))
      .text_color(rgb(GOLD))
      .child(totals.changes.to_string())
      .child(Icon::Next.glyph(GOLD).size(px(14.)))
      .on_click(cx.listener(move |v, e: &gpui::ClickEvent, w, cx| {
        if v.showing_storyboard()
          && Arc::ptr_eq(&token, v.tape.picture_token())
          && only.is_none_or(|r| v.current_row() == Some(r))
          && let Err(error) = v.visit_change(only, e.modifiers().shift, w, cx)
        {
          v.studio.error = Some(error);
          cx.notify()
        }
      }));
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor(id));
    button
  }
  pub(in super::super) fn check_controls(&self, only: Option<usize>, cx: &Context<Self>) -> Div {
    let checks = self.tape.checks();
    let pending = checks.busy();
    let (count, finished, totals, id) = if let Some(row) = only {
      let values = checks.row(row).unwrap_or_default();
      (
        1,
        usize::from(values.inputs > 0 && values.pending == 0),
        values,
        "shots-check-one",
      )
    } else {
      let rows = self.pool_rows(cx);
      let (finished, values) = self.visible_checks(&rows);
      (rows.len(), finished, values, "shots-check-visible")
    };
    let all = only.is_none();
    let stop = all && pending;
    let done = count > 0 && count == finished;
    let target = if all {
      if count == 1 {
        "the shot shown".to_owned()
      } else {
        format!("{count} shots shown")
      }
    } else {
      "this shot".to_owned()
    };
    let mut tip = if stop {
      "Stop checking this cut    Keep completed shots".to_owned()
    } else if done {
      format!("Check {target} again    Refresh completed results")
    } else {
      format!("Check frame changes in {target}    V1 and moving inputs, including disabled layers")
    };
    if totals.inputs > 0 || stop {
      if all {
        tip.push_str(&format!(
          "\n{finished} of {count} shots checked in this view"
        ));
      }
      if stop {
        let progress = checks.totals();
        tip.push_str(&format!("\n{}", summary(progress)));
        if self.snapshot.playing {
          tip.push_str("\nWaiting for playback to pause");
        }
      } else {
        tip.push_str(&format!("\n{}", summary(totals)));
      }
    }
    if all && checks.count() > 0 {
      tip.push_str("\n⌥-click to clear checks for this cut");
    }
    let icon = if stop {
      Icon::Stop
    } else if done {
      Icon::Refresh
    } else {
      Icon::Continuity
    };
    let active = stop || totals.pending > 0;
    let token = self.tape.picture_token().clone();
    let enabled = if all {
      count > 0 || stop || checks.count() > 0
    } else {
      totals.pending == 0
    };
    let button = icon_button(id, icon, active, tip)
      .size(px(if all { 25. } else { 21. }))
      .when(!enabled, |d| d.cursor_default().opacity(0.58))
      .when(enabled, |d| {
        d.on_click(cx.listener(move |v, e: &gpui::ClickEvent, w, cx| {
          if !v.showing_storyboard() || !Arc::ptr_eq(&token, v.tape.picture_token()) {
            return;
          }
          if let Some(row) = only {
            if v.current_row() != Some(row) {
              return;
            }
            if let Some(shot) = v.program_outline().shots.get(row) {
              v.queue_shots(None, [shot], done, cx);
            }
          } else if e.modifiers().alt {
            v.cancel_checks(None, true, cx)
          } else if stop {
            v.cancel_checks(None, false, cx)
          } else {
            v.queue_visible_shots(done, cx);
          }
          v.focus_player(w, cx);
        }))
      });
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor(id));
    let group = div()
      .flex()
      .flex_none()
      .gap(px(3.))
      .items_center()
      .child(button);
    let progress = if all && stop {
      let ready = checks.rows().filter(|(_, t)| t.pending == 0).count();
      Some((ready, checks.count()))
    } else if all && finished > 0 {
      Some((finished, count))
    } else if !all && totals.pending > 0 {
      Some((totals.inputs - totals.pending, totals.inputs))
    } else {
      None
    };
    group
      .when_some(progress, |d, (finished, count)| {
        d.child(
          div()
            .text_size(px(10.))
            .text_color(rgb(if pending || finished == count {
              ACCENT
            } else {
              MUTED
            }))
            .child(format!("{finished}/{count}")),
        )
      })
      .when(totals.unavailable > 0, |d| {
        d.child(
          div()
            .text_color(rgb(PLAYHEAD))
            .text_size(px(11.))
            .child(format!("!{}", totals.unavailable)),
        )
      })
      .when(totals.changes > 0, |d| {
        d.child(self.changes_button(only, totals, cx))
      })
  }

  pub(in super::super) fn shot_check_badge(
    &self,
    row: usize,
    entity: &Entity<Self>,
  ) -> Option<Stateful<Div>> {
    let counts = self.tape.checks().row(row)?;
    let (icon, label, color) = if counts.changes > 0 {
      (Icon::Continuity, Some(counts.changes.to_string()), GOLD)
    } else if counts.unavailable > 0 {
      (Icon::Continuity, Some("!".to_string()), PLAYHEAD)
    } else if counts.pending > 0 {
      (Icon::Continuity, None, MUTED)
    } else {
      (Icon::Check, None, ACCENT)
    };
    let badge = div()
      .id(("shot-status", row))
      .absolute()
      .top(px(2.))
      .right(px(2.))
      .rounded(px(3.))
      .px(px(3.))
      .h(px(18.))
      .bg(gpui::rgba(0x0b0c0ee6))
      .flex()
      .items_center()
      .gap(px(2.))
      .text_size(px(10.))
      .text_color(rgb(color))
      .child(icon.glyph(color).size(px(14.)))
      .children(label);
    if counts.changes == 0 {
      return Some(badge);
    }
    let tip = format!(
      "Review the next frame change in shot {}    Shift-click to go back\n{}",
      row + 1,
      summary(counts)
    );
    let weak = entity.downgrade();
    let token = self.tape.picture_token().clone();
    let badge = badge
      .role(gpui::Role::Button)
      .aria_label(tip.clone())
      .tooltip(hint(tip))
      .cursor_pointer()
      .occlude()
      .hover(|d| d.bg(rgb(0x594a34)))
      .on_click(move |event, w, cx| {
        cx.stop_propagation();
        let _ = weak.update(cx, |v, cx| {
          if !v.showing_storyboard()
            || !Arc::ptr_eq(&token, v.tape.picture_token())
            || v.pool_rows(cx).position(row).is_none()
          {
            return;
          }
          if let Err(error) = v.visit_change(Some(row), event.modifiers().shift, w, cx) {
            v.studio.error = Some(error);
            cx.notify();
          }
        });
      });
    #[cfg(feature = "visual-tests")]
    let badge = badge.child(self.measure_monitor(&format!("shots-cue-{row}")));
    Some(badge)
  }

  pub(in super::super) fn check_input_button(
    &self,
    row: usize,
    slot: usize,
    active: bool,
    what: &str,
  ) -> Stateful<Div> {
    let item = self.tape.checks().input(row, slot);
    let mut tip = if active {
      "Return to Program    Esc".to_owned()
    } else {
      format!("Check frame changes in {what}    ⇧-click the input")
    };
    let mut label = None;
    let mut color = GOLD;
    if let Some(scan) = item {
      if !scan.cues.is_empty() {
        let at = format_time(scan.cues[0].start_ms);
        label = Some(scan.cues.len().to_string());
        tip.push_str(&format!(
          "\n{} brief changes  ·  First at {at}",
          scan.cues.len()
        ));
      } else if scan.unavailable {
        tip.push_str("\nInput unavailable during check");
        label = Some("!".into());
        color = PLAYHEAD;
      } else if scan.pending {
        tip.push_str("\nWaiting for a frame check");
      } else {
        tip.push_str("\nNo brief changes found");
      }
    }
    if let Some(text) = label {
      div()
        .id("check-input")
        .role(gpui::Role::Button)
        .aria_label(tip.clone())
        .tooltip(hint(tip))
        .flex()
        .flex_none()
        .justify_center()
        .items_center()
        .rounded(px(3.))
        .size(px(23.))
        .when(active, |d| d.bg(rgb(SELECTED)))
        .when(!active, |d| d.bg(rgb(0x473c2d)))
        .hover(|d| d.bg(rgb(0x594a34)))
        .cursor_pointer()
        .text_size(px(11.))
        .text_color(rgb(color))
        .child(text)
    } else {
      icon_button("check-input", Icon::Continuity, active, tip).size(px(23.))
    }
  }
}
