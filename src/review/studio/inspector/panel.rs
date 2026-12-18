use super::*;

impl Review {
  pub(in crate::review) fn shot_inspector(
    &self,
    width: u16,
    height: Pixels,
    cx: &Context<Self>,
  ) -> Div {
    let panel = div()
      .relative()
      .flex_none()
      .w(px(f32::from(width)))
      .flex()
      .flex_col()
      .border_l_1()
      .border_color(rgb(BASE))
      .bg(rgb(PANEL));
    if let Some(outputs) = self.outputs_panel(cx) {
      return panel.child(outputs);
    }
    if let Some(changes) = self.comparison_list(cx) {
      return panel.child(changes);
    }
    if self.inspecting_layers() {
      let rows = if height < px(610.) {
        2
      } else if height < px(790.) {
        3
      } else {
        5
      };
      let contents = if let Some(selected) = self.scene_target() {
        self.scene_panel(selected, rows, cx)
      } else {
        self.scene_gap_panel(rows, cx)
      };
      return panel.child(contents).child(self.output_panel(true, cx));
    }
    if let Some(details) = self.revision_details(cx) {
      return panel.child(details);
    }
    let Some(info) = self.shot_readout() else {
      return panel;
    };
    let section = self.studio.section;
    let full = section == Section::History;
    // In short windows, fixed Changes and Render rows consume up to half
    // the Inspector. Allow them to scroll with the expanded parameters.
    let short = height < px(760.);
    let compact_overview = short && section == Section::Overview;
    let compact = short && !full && !compact_overview;
    let curve = section == Section::Transition
      && self
        .current_edit()
        .is_some_and(|e| self.show_transition_curve(e));
    let focus = (section, compact, curve);
    let scroll = &self.studio.parameters;
    let index = info
      .modules
      .iter()
      .position(|m| m.section == section)
      .unwrap_or_default();
    if self.studio.parameter_focus.replace(Some(focus)) != Some(focus)
      || self.studio.requested_key.get().is_some()
    {
      if compact || curve {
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
    // In a short window reserve the full height for the revision list or
    // the A/B values. Back to shot restores the heading and render actions.
    let short_history = short && full && (revisions.is_some() || self.comparing_versions());
    // A transition describes two shots. Its pair row replaces the single
    // shot header so the three preview targets fit above A2 in a short window.
    let short_transition = compact && section == Section::Transition;
    let audio = section == Section::Audio;
    let video = section == Section::Video;
    // Reserve the narrow header for the shot ID and the in-shot clock.
    // The track or section label stays distinct when switching inspectors.
    let narrow = width < 312;
    let header = section_header(match section {
      Section::Audio => "Audio",
      Section::Video => "Video",
      _ if self.tape.recipe.scene.is_some() && section != Section::History => {
        if narrow {
          "V1"
        } else {
          "V1 Inspector"
        }
      }
      Section::History if narrow => "History",
      _ if narrow => "Shot",
      _ => "Inspector",
    })
    .px_2()
    .gap(px(if narrow { 4. } else { 7. }))
    .child(
      div()
        .id("inspector-shot-name")
        .aria_label(info.shot_id.to_owned())
        .tooltip(hint(info.shot_id.to_owned()))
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
    )
    .child(self.clip_tab(Section::Video, cx))
    .child(self.clip_tab(Section::Audio, cx));
    panel
      .when(!short_history && !short_transition, |p| p.child(header))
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
          .when(audio, |d| {
            d.child(self.clip_audio_inspector(scroll.clone(), cx))
          })
          .when(video, |d| {
            d.child(self.clip_video_inspector(scroll.clone(), cx))
          })
          .when(!full && !audio && !video, |d| {
            d.children(
              info
                .modules
                .iter()
                .enumerate()
                .map(|(i, m)| self.module_row(i, m, info.time_ms, short, cx)),
            )
          })
          .when(self.studio.section == Section::Overview, |d| {
            d.child(shot_ranges(&info, compact_overview))
          })
          .when(compact, |d| {
            d.child(self.changes_panel(false, cx))
              .child(self.output_panel(false, cx))
          })
          .when(full, |d| d.child(self.changes_panel(true, cx))),
      )
      .children(revisions)
      .when(!short && !full, |d| d.child(self.changes_panel(false, cx)))
      .when(!compact && !short_history, |d| {
        d.child(self.output_panel(compact_overview, cx))
      })
      .when(section == Section::Transition, |d| {
        // Render results and track heights can resize this scroll area without
        // a window resize. Refit once after layout, leaving manual scroll alone.
        let previous = scroll.bounds().size.height;
        let handle = scroll.clone();
        d.child(
          canvas(
            |_, _, _| (),
            move |_, (), window, _| {
              if handle.bounds().size.height != previous {
                handle.scroll_to_item(index);
                window.on_next_frame(|window, _| window.refresh());
              }
            },
          )
          .absolute()
          .inset_0(),
        )
      })
      .child(workspace::scroll_indicator(scroll))
  }

  fn clip_tab(&self, section: Section, cx: &Context<Self>) -> Stateful<Div> {
    let (id, icon, label) = match section {
      Section::Video => (
        "inspect-video",
        Icon::VideoFade,
        "Inspect opacity and video fades",
      ),
      Section::Audio => ("inspect-audio", Icon::Waveform, "Inspect clip audio"),
      _ => unreachable!(),
    };
    let active = self.studio.section == section;
    let tip = if active {
      "Return to shot overview"
    } else {
      label
    };
    let button = icon_button(id, icon, active, tip)
      .relative()
      .w(px(25.))
      .h(px(24.));
    if self.tape.dragging() {
      return button.opacity(0.45).cursor_default();
    }
    #[cfg(feature = "visual-tests")]
    let button = button.when(self.offscreen, |d| d.child(self.measure_monitor(id)));
    button.on_click(cx.listener(move |v, _, w, cx| {
      v.inspect_shot_section(if active { Section::Overview } else { section }, cx);
      v.focus_player(w, cx);
      cx.notify();
    }))
  }

  fn section_link(
    &self,
    section: Section,
    title: String,
    contents: Div,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let id = match section {
      Section::Camera => "inspect-camera",
      Section::Speed => "inspect-speed",
      Section::Color => "inspect-color",
      Section::Filters => "inspect-filters",
      Section::Look => "inspect-look",
      Section::Transition => "inspect-transition",
      Section::History => "inspect-changes",
      Section::Audio => "inspect-audio",
      Section::Video => "inspect-video",
      Section::Overview => "inspect-overview",
    };
    let button = contents
      .id(id)
      .role(gpui::Role::Button)
      .aria_label(title.clone())
      .cursor_pointer()
      .tooltip(hint(title))
      .on_click(cx.listener(move |v, _, w, cx| {
        let target = if v.scene_target().is_none() && v.studio.section == section {
          Section::Overview
        } else {
          section
        };
        v.inspect_shot_section(target, cx);
        v.focus_player(w, cx);
        cx.notify();
      }));
    #[cfg(feature = "visual-tests")]
    let button = button.when(self.offscreen, |b| b.child(self.measure_monitor(id)));
    button
  }

  fn module_row(&self, i: usize, m: &Module, t: u64, compact: bool, cx: &Context<Self>) -> Div {
    let section = m.section;
    let height = px(if compact && self.studio.section == Section::Overview {
      25.
    } else {
      28.
    });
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
    let candidate = self
      .proposed_transition()
      .filter(|_| section == Section::Transition);
    let label = if let Some(point) = candidate {
      format!("{:?}  ·  Preview", point.transition.kind)
    } else if off {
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
      .h(height)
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
          .role(gpui::Role::Button)
          .aria_label(format!(
            "{} {}",
            if off { "Restore" } else { "Bypass" },
            m.label
          ))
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
          .h(height)
          .pr_1()
          .when(open, |d| d.bg(rgb(RAISED)))
          .child(
            self.section_link(
              section,
              format!(
                "{} {}   ·   {tip}   ·   {}",
                if open { "Collapse" } else { "Expand" },
                m.label,
                m.summary
              ),
              div()
                .h_full()
                .pl_2()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .items_center()
                .gap_1()
                .hover(|s| s.bg(rgb(RAISED)))
                .child(div().text_color(rgb(MUTED)).w(px(9.)).child(if open {
                  "⌄"
                } else {
                  "›"
                }))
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
                ),
              cx,
            ),
          )
          .when_else(
            compact && open && section == Section::Transition,
            |row| {
              row
                .child(self.clip_tab(Section::Video, cx))
                .child(self.clip_tab(Section::Audio, cx))
            },
            |row| row.child(indicator),
          ),
      )
      .when(open, |d| {
        let has_keys = !m.keys_ms.is_empty();
        if section == Section::Transition {
          // Every transition anchor fits on one row, even in the narrow Inspector.
          self.studio.requested_key.take();
          self.studio.key_focus.set(None);
          return d.child(self.transition_editor(self.studio.parameters.bounds().size.height, cx));
        }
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

  fn changes_labels(&self, has_edits: bool) -> (String, &'static str) {
    let baseline = self
      .displayed_revision()
      .map(|r| r.label())
      .unwrap_or_else(|| {
        self
          .preview
          .as_ref()
          .and_then(|p| p.version)
          .map_or_else(|| "Base cut".into(), |v| format!("v{v}"))
      });
    let (status, short) = if self.tape.historical.is_some() {
      ("Revision preview", "Revision preview")
    } else if self.sequence_changed() {
      ("Unsaved changes", "Unsaved")
    } else if has_edits {
      ("Saved state", "Saved")
    } else {
      ("No edits this session", "No edits")
    };
    (format!("{baseline}   ·   {status}"), short)
  }

  fn changes_panel(&self, full: bool, cx: &Context<Self>) -> Div {
    let comparing = self.comparing_versions();
    let (section, tip, text) = if full {
      (Section::Overview, "Back to shot", "‹   Back to shot")
    } else if comparing {
      (
        Section::History,
        "Compare frames and locate changes",
        "Compare frames   ›",
      )
    } else {
      (Section::History, "Show session changes", "Changes   ›")
    };
    let heading = div().flex().items_center().gap_1().h(px(30.)).child(
      self.section_link(
        section,
        tip.into(),
        div()
          .flex_1()
          .text_size(px(12.))
          .font_weight(gpui::FontWeight::SEMIBOLD)
          .hover(|s| s.text_color(rgb(ACCENT)))
          .child(text),
        cx,
      ),
    );
    let panel = div()
      .px_2()
      .flex_none()
      .border_t_1()
      .border_color(rgb(BORDER))
      .py_1()
      .text_size(px(11.));
    if comparing {
      return panel
        .child(heading)
        .when(full, |d| d.children(self.comparison_table(cx)));
    }
    let mut history = self.tape.changes().peekable();
    let has_edits = history.peek().is_some();
    let (label, _) = self.changes_labels(has_edits);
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
    panel
      .child(
        heading
          .when(full, |row| row.child(self.order_controls(cx)))
          .when(!full, |row| {
            row.child(
              div()
                .min_w(px(0.))
                .truncate()
                .text_color(rgb(MUTED))
                .child(label.clone()),
            )
          }),
      )
      .when(
        full && self.tape.historical.is_some() && !self.tape.layers.preview_changes.is_empty(),
        |d| {
          d.child(
            div()
              .text_color(rgb(ACCENT))
              .child("Layers · Head → Preview"),
          )
          .children(
            self
              .tape
              .layers
              .preview_changes
              .iter()
              .map(|s| div().child(s.clone())),
          )
        },
      )
      .when(full && has_edits, |d| {
        d.child(div().py_1().text_color(rgb(MUTED)).child("Session edits"))
      })
      .when(full, |d| {
        d.child(div().pb_1().text_color(rgb(MUTED)).child(label))
      })
      .when(
        !expanded && !has_edits && self.sequence_music_changed(),
        |d| d.child(div().text_color(rgb(0xf2b76a)).child("Soundtrack changed")),
      )
      .children(rows)
  }

  fn changes_shortcut(&self, icon_only: bool, cx: &Context<Self>) -> Stateful<Div> {
    let (icon, label, color, tip) = if self.comparing_versions() {
      (
        Icon::Compare,
        "Compare frames",
        ACCENT,
        "Compare frames and locate changes".into(),
      )
    } else {
      let (detail, label) = self.changes_labels(self.tape.changes().next().is_some());
      let color = if self.sequence_changed() {
        0xf2b76a
      } else {
        MUTED
      };
      let mut tip = format!("Show session changes    {detail}");
      if self.sequence_music_changed() {
        tip.push_str("   ·   Soundtrack changed");
      }
      (Icon::History, label, color, tip)
    };
    self.section_link(
      Section::History,
      tip,
      div()
        .rounded(px(3.))
        .hover(|s| s.bg(rgb(BORDER)))
        .flex()
        .items_center()
        .gap_1()
        .px_1()
        .h(px(26.))
        .child(icon.glyph(color))
        .when_else(
          icon_only,
          |d| d.flex_none(),
          |d| {
            d.flex_1().min_w(px(0.)).child(
              div()
                .truncate()
                .text_color(rgb(color))
                .text_size(px(11.))
                .child(label),
            )
          },
        ),
      cx,
    )
  }

  fn render_link(&self, job: &jobs::Job, compact: bool, cx: &Context<Self>) -> Stateful<Div> {
    let file = job.output.clone();
    let kind = match job.kind {
      jobs::Kind::Frame => "Frame",
      jobs::Kind::Range => "Range",
      jobs::Kind::Export if job.audio == Some(render::AudioMode::CopyMusic) => "Original AAC",
      jobs::Kind::Export => "Export",
    };
    let size = format!("{}×{}", job.width, job.height);
    let mut time = format_time(job.range.start);
    if job.kind != jobs::Kind::Frame {
      time.push_str(&format!(
        " – {} · {}",
        format_time(job.range.end),
        job.clock().frame_label()
      ));
    }
    let changes = job.changes(self);
    let current = changes.is_some_and(|c| !c.any());
    let (label, color) = match changes {
      Some(c) if c.timeline && c.music => ("Edit and music changed".to_owned(), GOLD),
      Some(c) if c.timeline => ("Edit changed".to_owned(), GOLD),
      Some(c) if c.music => ("Music changed".to_owned(), GOLD),
      Some(_) => (format!("{kind} {size}"), ACCENT),
      None => ("Unverified".to_owned(), MUTED),
    };
    let view = monitor_label(job.view);
    let origin = job
      .revision
      .map_or_else(String::new, |r| format!("r{r} · "));
    let description = if current {
      kind.to_owned()
    } else {
      format!("{kind}   ·   {label}")
    };
    let tip = format!(
      "Show in Finder   ·   {origin}{description}    {file}\n{view}   ·   {time}   ·   {size}"
    );
    let reveal = if compact {
      icon_button("last-render", Icon::Folder, current, tip)
        .w(px(24.))
        .relative()
        .when(!current, |b| {
          b.child(
            div()
              .absolute()
              .top(px(2.))
              .right(px(1.))
              .size(px(6.))
              .rounded_full()
              .bg(rgb(color)),
          )
        })
    } else if self.studio.section != Section::Overview {
      // Keep the active controls stationary while a render finishes.
      div()
        .id("last-render")
        .flex_1()
        .min_w(px(0.))
        .flex()
        .items_center()
        .gap_1()
        .h(px(26.))
        .rounded(px(3.))
        .role(gpui::Role::Button)
        .aria_label(tip.clone())
        .tooltip(hint(tip))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(BORDER)))
        .text_size(px(11.))
        .text_color(rgb(color))
        .child(Icon::Folder.glyph(color))
        .child(
          div()
            .flex_1()
            .min_w(px(0.))
            .truncate()
            .text_ellipsis_middle()
            .child(if current { file.clone() } else { label }),
        )
    } else {
      div()
        .id("last-render")
        .flex()
        .items_center()
        .gap_1()
        .text_size(px(11.))
        .text_color(rgb(color))
        .pb_1()
        .role(gpui::Role::Button)
        .aria_label(tip.clone())
        .cursor_pointer()
        .tooltip(hint(tip))
        .child(div().flex_none().child(format!("{label}  ·")))
        .child(
          div()
            .flex_1()
            .min_w(px(0.))
            .truncate()
            .text_ellipsis_middle()
            .child(file.clone()),
        )
    };
    let frame = job.kind == jobs::Kind::Frame;
    reveal.on_click(cx.listener(move |v, _, _, cx| {
      if let Ok(path) = render::output::local_path(&v.clips_dir, &file, frame) {
        cx.reveal_path(&path);
      } else {
        v.studio.error = Some("The local render file is unavailable.".into());
        cx.notify();
      }
    }))
  }

  fn output_panel(&self, compact: bool, cx: &Context<Self>) -> Div {
    let latest = self.latest_render();
    let busy = latest.is_some_and(|job| matches!(job.status, "running" | "cancelling"));
    let current = latest.filter(|job| job.sequence_id == self.tape.sequence_id);
    let view = self.studio.view;
    let render = |id: &'static str, icon, tip: &'static str, command: Value| {
      let button = icon_button(id, icon, false, tip);
      #[cfg(feature = "visual-tests")]
      let button = button.when(self.offscreen && !busy, |b| {
        b.child(self.measure_monitor(id))
      });
      button.when_else(
        busy,
        |b| b.opacity(0.4).cursor_default(),
        |b| {
          b.on_click(cx.listener(move |v, event: &gpui::ClickEvent, w, cx| {
            let mut request = command.clone();
            if id == "render-all" && event.modifiers().alt {
              request["audio"] = json!("copy_music");
            }
            if let Err(err) = v.agent_render(request, cx) {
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
    let cancelled = current.is_some_and(|job| job.status == "cancelled");
    let inline = !compact && self.studio.section != Section::Overview;
    let status = match current {
      Some(job) if job.status == "completed" => {
        Some(self.render_link(job, compact, cx).into_any_element())
      }
      _ if cancelled => Some(
        div()
          .when_else(
            compact || inline,
            |d| d.flex_1().min_w(px(0.)).truncate(),
            |d| d.pb_1(),
          )
          .text_size(px(11.))
          .text_color(rgb(MUTED))
          .child("Render cancelled")
          .into_any_element(),
      ),
      _ => None,
    };
    let (separate, leading) = if inline {
      (None, status)
    } else {
      (status, None)
    };
    div()
      .flex_none()
      .border_t_1()
      .border_color(rgb(BASE))
      .px_2()
      .when_else(
        compact,
        |d| d.flex().items_center().gap_1().py_1(),
        |d| d.py_2(),
      )
      .when(compact, |d| {
        d.child(
          self.changes_shortcut(
            cancelled
              || self
                .tape
                .sequence_id
                .as_ref()
                .is_some_and(|id| self.drafts.book.contains(id)),
            cx,
          ),
        )
      })
      .children(separate)
      .child(
        div()
          .flex_none()
          .flex()
          .when_else(compact, |d| d.gap_1(), |d| d.gap_2())
          .items_center()
          .when(!compact, |d| match leading {
            Some(status) => d.child(status),
            None => d.child(div().flex_1().text_color(rgb(MUTED)).child("Render")),
          })
          .children(self.outputs_button(false, cx))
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
            "Export the whole sequence with the mix    Option-click to keep unedited solo AAC music",
            export,
          )),
      )
  }
}

fn shot_ranges(info: &Inspector<'_>, compact: bool) -> Div {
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
    .when(!compact, |d| d.mt_2())
    .px_3()
    .when_else(compact, |d| d.py_1(), |d| d.py_2())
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
