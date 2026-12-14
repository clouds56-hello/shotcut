use super::*;

impl Review {
  pub(in crate::review) fn shot_inspector(
    &self,
    width: u16,
    height: Pixels,
    cx: &Context<Self>,
  ) -> Div {
    let panel = div()
      .flex_none()
      .w(px(f32::from(width)))
      .flex()
      .flex_col()
      .border_l_1()
      .border_color(rgb(BASE))
      .bg(rgb(PANEL));
    let Some(info) = self.shot_readout() else {
      return panel;
    };
    let section = self.studio.section;
    let full = section == Section::History;
    // In short windows, fixed Changes and Render rows consume up to half
    // the Inspector. Allow them to scroll with the expanded parameters.
    let compact = !full && section != Section::Overview && height < px(760.);
    let focus = (section, compact);
    let scroll = &self.studio.parameters;
    if self.studio.parameter_focus.replace(Some(focus)) != Some(focus)
      || self.studio.requested_key.get().is_some()
    {
      let index = info
        .modules
        .iter()
        .position(|m| m.section == section)
        .unwrap_or_default();
      if compact {
        scroll.scroll_to_top_of_item(index);
      } else {
        scroll.scroll_to_item(index);
      }
    }
    if !info
      .modules
      .iter()
      .any(|m| m.section == self.studio.section && !m.keys_ms.is_empty())
    {
      self.studio.key_focus.set(None);
    }
    let revisions = full.then(|| self.inspector_revisions(cx)).flatten();
    if revisions.is_none() {
      self.studio.revision_focus.take();
    }
    // Keep at least a couple of revisions readable when the branch strip is
    // open. Back to shot restores the shot heading and render actions.
    let short_history = revisions.is_some() && height < px(760.);
    let header = section_header("Inspector")
      .child(
        div()
          .flex_1()
          .min_w(px(0.))
          .truncate()
          .text_ellipsis_middle()
          .text_color(rgb(ACCENT))
          .child(info.shot_id.to_owned()),
      )
      .child(
        timecode(format!("+{}", format_time(info.shot_ms)))
          .text_size(px(11.))
          .text_color(rgb(MUTED)),
      );
    panel
      .when(!short_history, |p| p.child(header))
      .child(
        div()
          .id(("shot-parameters", self.studio.section as usize))
          .when_else(
            revisions.is_some(),
            |d| {
              d.max_h(px(if short_history { 77. } else { 135. }))
                .flex_none()
            },
            |d| d.flex_1(),
          )
          .min_h(px(0.))
          .overflow_y_scroll()
          .track_scroll(scroll)
          .when(!full, |d| {
            d.children(
              info
                .modules
                .iter()
                .enumerate()
                .map(|(i, m)| self.module_row(i, m, info.time_ms, compact, cx)),
            )
          })
          .when(self.studio.section == Section::Overview, |d| {
            d.child(shot_ranges(&info))
          })
          .when(compact, |d| {
            d.child(self.changes_panel(false, cx))
              .child(self.output_panel(cx))
          })
          .when(full, |d| d.child(self.changes_panel(true, cx))),
      )
      .children(revisions)
      .when(!compact && !full, |d| {
        d.child(self.changes_panel(false, cx))
      })
      .when(!compact && !short_history, |d| {
        d.child(self.output_panel(cx))
      })
  }

  fn module_row(&self, i: usize, m: &Module, t: u64, compact: bool, cx: &Context<Self>) -> Div {
    let section = m.section;
    let open = self.studio.section == section;
    let color = m.status.color();
    let off = m.status == Status::Bypassed;
    let field = m.field.filter(|_| m.status != Status::Off);
    let tip = match m.status {
      Status::Active => "Active at this frame",
      Status::Ready => "Configured, neutral here",
      Status::Bypassed => "Bypassed",
      Status::Off => "No adjustment",
    };
    let label = if off {
      "Bypassed".into()
    } else {
      m.summary.clone()
    };
    let indicator = div()
      .id(("switch-module", i))
      .flex_none()
      .flex()
      .items_center()
      .justify_center()
      .w(px(28.))
      .h(px(28.))
      .rounded(px(3.))
      .child(
        div()
          .size(px(8.))
          .rounded_full()
          .border_1()
          .border_color(rgb(color))
          .when(m.status != Status::Off, |d| d.bg(rgb(color))),
      )
      .when_else(
        field.is_some(),
        |d| {
          d.tooltip(hint(format!(
            "{tip}   ·   Click to {}",
            if off { "restore" } else { "bypass" }
          )))
        },
        |d| d.tooltip(hint(tip)),
      )
      .when_some(field, |d, field| {
        d.cursor_pointer()
          .hover(|s| s.bg(rgb(BORDER)))
          .on_click(cx.listener(move |v, _, w, cx| {
            v.toggle_bypass(field, cx);
            v.focus_player(w, cx);
          }))
      });
    div()
      .border_b_1()
      .border_color(rgb(BASE))
      .child(
        div()
          .flex()
          .items_center()
          .h(px(28.))
          .pr_1()
          .when(open, |d| d.bg(rgb(RAISED)))
          .child(
            div()
              .id(("open-module", i))
              .h_full()
              .pl_2()
              .flex_1()
              .min_w(px(0.))
              .flex()
              .items_center()
              .gap_1()
              .cursor_pointer()
              .hover(|s| s.bg(rgb(RAISED)))
              .tooltip(hint(format!("{}   ·   {tip}   ·   {}", m.label, m.summary)))
              .child(
                div()
                  .text_color(rgb(MUTED))
                  .w(px(9.))
                  .child(if open { "⌄" } else { "›" }),
              )
              .child(
                div()
                  .flex_none()
                  .text_color(rgb(if open { ACCENT } else { TEXT }))
                  .child(m.label),
              )
              .child(
                div()
                  .flex_1()
                  .min_w(px(0.))
                  .truncate()
                  .text_right()
                  .text_color(rgb(if off { color } else { MUTED }))
                  .text_size(px(11.))
                  .child(label),
              )
              .on_click(cx.listener(move |v, _, w, cx| {
                v.studio.section = if open { Section::Overview } else { section };
                v.focus_player(w, cx);
                cx.notify();
              })),
          )
          .child(indicator),
      )
      .when(open, |d| {
        let has_keys = !m.keys_ms.is_empty();
        let keys_first = compact || m.values.len() > 5;
        d.child(
          div()
            .bg(rgb(0x16191d))
            .px_3()
            .py_1()
            .text_size(px(11.))
            .when(has_keys && keys_first, |d| d.child(self.key_list(m, t, cx)))
            .children(m.values.iter().map(|(k, v)| {
              div()
                .flex()
                .gap_2()
                .h(px(18.))
                .items_center()
                .child(div().flex_none().text_color(rgb(MUTED)).child(*k))
                .child(div().flex_1().truncate().text_right().child(v.clone()))
            }))
            .when(has_keys && !keys_first, |d| {
              d.child(self.key_list(m, t, cx))
            }),
        )
      })
  }

  fn changes_panel(&self, full: bool, cx: &Context<Self>) -> Div {
    let mut history = self.tape.changes().peekable();
    let has_edits = history.peek().is_some();
    let baseline = self
      .preview
      .as_ref()
      .and_then(|p| p.version)
      .map_or_else(|| "Base cut".into(), |v| format!("v{v}"));
    let status = if self.tape.historical.is_some() {
      "Revision preview"
    } else if self.sequence_changed() {
      "Unsaved changes"
    } else if has_edits {
      "Saved state"
    } else {
      "No edits this session"
    };
    let expanded = self.studio.section != Section::Overview && !full;
    let rows = history
      .take(if full {
        usize::MAX
      } else if expanded {
        0
      } else {
        1
      })
      .map(|(applied, lines)| {
        let count = lines.len();
        div()
          .py_1()
          .border_t_1()
          .border_color(rgb(BORDER))
          .text_color(rgb(if applied { TEXT } else { MUTED }))
          .when(!applied, |d| {
            d.child(div().text_color(rgb(0xf2b76a)).child("Undone"))
          })
          .children(
            lines
              .into_iter()
              .take(if full { usize::MAX } else { 1 })
              .map(|line| div().when(!full, |d| d.truncate()).child(line)),
          )
          .when(!full && count > 1, |d| {
            d.child(
              div()
                .text_color(rgb(ACCENT))
                .child(format!("+ {} more", count - 1)),
            )
          })
      });
    div()
      .px_2()
      .flex_none()
      .border_t_1()
      .border_color(rgb(BORDER))
      .py_1()
      .text_size(px(11.))
      .child(
        div()
          .flex()
          .items_center()
          .gap_1()
          .h(px(30.))
          .child(
            div()
              .id("inspect-changes")
              .cursor_pointer()
              .flex_1()
              .text_size(px(12.))
              .font_weight(gpui::FontWeight::SEMIBOLD)
              .hover(|s| s.text_color(rgb(ACCENT)))
              .child(if full {
                "‹   Back to shot"
              } else {
                "Changes   ›"
              })
              .on_click(cx.listener(move |v, _, w, cx| {
                v.studio.section = if full {
                  Section::Overview
                } else {
                  Section::History
                };
                v.focus_player(w, cx);
                cx.notify();
              })),
          )
          .when(full, |row| row.child(self.order_controls(cx)))
          .when(!full, |row| {
            row.child(
              div()
                .min_w(px(0.))
                .truncate()
                .text_color(rgb(MUTED))
                .child(format!("{baseline}   ·   {status}")),
            )
          }),
      )
      .when(full && has_edits, |d| {
        d.child(div().py_1().text_color(rgb(MUTED)).child("Session edits"))
      })
      .when(full, |d| {
        d.child(
          div()
            .pb_1()
            .text_color(rgb(MUTED))
            .child(format!("{baseline}   ·   {status}")),
        )
      })
      .when(!expanded && self.sequence_music_changed(), |d| {
        d.child(div().text_color(rgb(0xf2b76a)).child("Soundtrack changed"))
      })
      .children(rows)
  }

  fn output_panel(&self, cx: &Context<Self>) -> Div {
    let job = self.render_state();
    let status = job["status"].as_str().unwrap_or("idle");
    let busy = matches!(status, "running" | "cancelling");
    let current = job["sequence_id"].as_str() == self.tape.sequence_id.as_deref();
    let view = self.studio.view;
    let render = |id: &'static str, icon, tip: &'static str, command: Value| {
      icon_button(id, icon, false, tip).when_else(
        busy,
        |b| b.opacity(0.4).cursor_default(),
        |b| {
          b.on_click(cx.listener(move |v, _, w, cx| {
            if let Err(err) = v.agent_render(command.clone(), cx) {
              v.studio.error = Some(err);
              cx.notify();
            }
            v.focus_player(w, cx);
          }))
        },
      )
    };
    let row = self.monitor_point().map_or(0, |(_, p)| p.row);
    let timing = self.tape.timing();
    let still = json!({"op": "render", "action": "frame", "view": view});
    let shot = json!({
      "op": "render",
      "action": "range",
      "start_ms": timing.start_ms(row),
      "end_ms": timing.end_ms(row),
    });
    let export = json!({"op": "render", "action": "export"});
    div()
      .flex_none()
      .border_t_1()
      .border_color(rgb(BASE))
      .p_2()
      .when(current && status == "completed", |d| {
        let file = job["output"].as_str().unwrap_or_default().to_owned();
        d.child(
          div()
            .id("last-render")
            .text_size(px(11.))
            .text_color(rgb(ACCENT))
            .pb_1()
            .cursor_pointer()
            .tooltip(hint("Show rendered file in Finder"))
            .child(
              div()
                .truncate()
                .text_ellipsis_middle()
                .child(format!("Saved   ·   {file}")),
            )
            .on_click(cx.listener(move |v, _, _, cx| {
              if let Ok(dir) = v.studio_dir("renders") {
                cx.reveal_path(&dir.join(&file));
              }
            })),
        )
      })
      .when(current && status == "cancelled", |d| {
        d.child(
          div()
            .pb_1()
            .text_size(px(11.))
            .text_color(rgb(MUTED))
            .child("Render cancelled"),
        )
      })
      .child(
        div()
          .flex()
          .gap_2()
          .items_center()
          .child(div().flex_1().text_color(rgb(MUTED)).child("Render"))
          .child(render(
            "render-still",
            Icon::Camera,
            "Save the current monitor frame as a PNG",
            still,
          ))
          .child(render(
            "render-shot",
            Icon::RenderShot,
            "Render this shot in Program with audio",
            shot,
          ))
          .child(render(
            "render-all",
            Icon::Export,
            "Export the whole sequence with audio",
            export,
          )),
      )
  }
}

fn shot_ranges(info: &Inspector<'_>) -> Div {
  let line = |label: &'static str, range: &Range<u64>| {
    div()
      .flex()
      .items_center()
      .h(px(22.))
      .gap_1()
      .child(div().flex_1().text_color(rgb(MUTED)).child(label))
      .child(timecode(format_time(range.start)).text_size(px(10.)))
      .child(div().text_color(rgb(MUTED)).child("→"))
      .child(timecode(format_time(range.end)).text_size(px(10.)))
  };
  div()
    .mt_2()
    .px_3()
    .py_2()
    .text_size(px(11.))
    .border_t_1()
    .border_color(rgb(BORDER))
    .child(
      div()
        .id("shot-media")
        .pb_1()
        .tooltip(hint(info.source_file.to_owned()))
        .child(source_label(info.source_file)),
    )
    .child(line("Source", &info.retained))
    .child(line("Timeline", &info.output))
    .child(
      div()
        .flex()
        .items_center()
        .h(px(22.))
        .child(div().flex_1().text_color(rgb(MUTED)).child("Duration"))
        .child(timecode(format_time(info.output.end - info.output.start)).text_size(px(10.))),
    )
}
