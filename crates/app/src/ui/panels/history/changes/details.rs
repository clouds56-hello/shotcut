use super::*;

impl Review {
  /// A read-only caption. It follows playback without changing the
  /// selected difference or resizing the list of destinations.
  fn change_monitor(&self, coverage: [bool; 2]) -> Div {
    let m = &self.model;
    let label = match coverage {
      [true, true] => "In range on A and B",
      [true, false] => "In range on A",
      [false, true] => "In range on B",
      [false, false] => "Outside this change",
    };
    let mut summary =
      column()
        .gap_1()
        .child(row().gap_1().child(Icon::Monitor.draw(DIM, 14.)).child(txt(
          label,
          if coverage.contains(&true) {
            MINT
          } else {
            AMBER
          },
          11.,
        )));
    for (i, reference) in [true, false].into_iter().enumerate() {
      let pos = m.position(reference).and_then(Result::ok);
      let now = pos.as_ref().map(|p| p.at);
      let name = if let Some(pos) = pos {
        let project = if reference {
          m.reference.as_ref().map(|a| &a.project)
        } else {
          Some(&m.project)
        };
        project
          .and_then(|p| p.get(&pos.cut.shot).ok())
          .map(|e| e.name.clone())
          .unwrap_or_else(|| pos.cut.shot.to_string())
      } else {
        match m.gap(reference) {
          Some(crate::model::Gap::End) => "Past end",
          Some(crate::model::Gap::NoSequence) => "No sequence",
          Some(crate::model::Gap::ShortPlacement) => "Shot ended",
          _ => "No matching shot",
        }
        .to_owned()
      };
      let accent = if reference { BLUE } else { MINT };
      summary = summary.child(
        row()
          .gap_2()
          .child(strong(if reference { "A" } else { "B" }, accent, 11.).flex_none())
          .child(txt(name, if coverage[i] { TEXT } else { SOFT }, 12.).flex_1())
          .when_some(now, |r, t| r.child(mono(elapsed(t), SOFT, 10.).flex_none())),
      );
    }
    summary
  }

  pub(super) fn change_details(&self, index: usize, cx: &mut Context<Self>) -> Div {
    let state = &self.versions;
    let rows = state.change_list(&self.model);
    let c = &rows[index];
    let updating = state.proposal.is_some();
    let (status, color, bg) = badge(c, updating);
    let mut navigation = row()
      .gap_1()
      .child(
        self.trace_control(
          "change-list",
          div().flex_none().child(
            button(
              cx,
              "all-changes",
              Icon::Back,
              "Return to change list",
              false,
              Action::InspectChange { at: None },
            )
            .size(px(24.)),
          ),
        ),
      )
      .child(strong(
        format!("{} of {}", index + 1, rows.len()),
        TEXT,
        12.,
      ))
      .child(space())
      .when_some(self.pinned_shot_button(cx), |r, link| r.child(link));
    for (i, icon, key, name) in [
      (
        index.checked_sub(1),
        Icon::Prev,
        "previous-change",
        "Previous change",
      ),
      (
        (index + 1 < rows.len()).then_some(index + 1),
        Icon::Next,
        "next-change",
        "Next change",
      ),
    ] {
      if let Some(i) = i {
        navigation = navigation.child(
          self.trace_control(
            key,
            div().flex_none().child(
              button(
                cx,
                key,
                icon,
                name,
                false,
                Action::InspectChange {
                  at: Some(rows[i].at.clone()),
                },
              )
              .size(px(24.)),
            ),
          ),
        );
      }
    }
    let mut panel = column()
      .flex_none()
      .child(
        section()
          .gap_1()
          .child(navigation)
          .child(
            row()
              .gap_2()
              .child(strong(self.change_name(&c.at), TEXT, 14.))
              .child(space())
              .child(card(status, color, bg)),
          )
          .child(detail(item_label(&c.at)).text_color(rgb(TEXT))),
      )
      .children(self.history_feedback());
    if state.stale(&self.model).is_some() {
      panel = panel.child(self.comparison_header(cx));
    }
    let choose = c.source == ChangeSource::Conflict && updating;
    let mut values = section().gap_1();
    if updating {
      values = values
        .child(txt("Base", SOFT, 11.))
        .child(detail(summary(c.base.as_ref())));
    }
    if choose
      && matches!(
        c.at.part,
        Part::LayerOrder | Part::ShotOrder | Part::AudioOrder | Part::LightOrder
      )
    {
      values = values.child(
        detail("Choose which order takes priority. New items from both versions stay.")
          .text_color(rgb(AMBER)),
      );
    }
    let optical = !updating && matches!(c.at.part, Part::Lens | Part::Camera);
    if optical {
      // Keep both live readings visible together above potentially
      // long authored values, even with an expanded timeline.
      values = values
        .child(self.displayed_setting(Side::Published, &c.at))
        .child(self.displayed_setting(Side::Working, &c.at));
    }
    for (take, id, caption, color, value) in [
      (
        Side::Published,
        "published-choice",
        if updating {
          "Published"
        } else if optical {
          "A · Reference setting"
        } else {
          "A · Reference"
        },
        BLUE,
        if updating { &c.published } else { &c.base },
      ),
      (
        Side::Working,
        "working-choice",
        if updating {
          "Working"
        } else if optical {
          "B · Current setting"
        } else {
          "B · Current"
        },
        MINT,
        &c.working,
      ),
    ] {
      let text = summary(value.as_ref());
      if choose {
        let selected = c.choice == Some(take);
        let action = Action::ResolveUpdate {
          at: c.at.clone(),
          take: (!selected).then_some(take),
        };
        let label = if selected {
          format!("Clear {caption} choice")
        } else {
          format!("Keep {caption} · {text}")
        };
        let enabled = state.stale(&self.model).is_none() && !state.busy();
        values = values.child(
          clickable(id, label)
            .w_full()
            .p_2()
            .gap_1()
            .rounded(px(5.))
            .border_1()
            .border_color(rgb(if selected { color } else { EDGE }))
            .bg(rgb(if selected && take == Side::Working {
              SELECTED
            } else if selected {
              0x283650
            } else {
              RAISED
            }))
            .child(
              column()
                .flex_1()
                .gap_1()
                .child(self.trace_control(id, strong(caption, color, 12.)))
                .child(detail(text).text_color(rgb(TEXT))),
            )
            .child(if selected {
              Icon::Check.draw(color, 16.)
            } else {
              Icon::Arrow.draw(DIM, 15.)
            })
            .when(!enabled, |s| s.cursor_default().opacity(0.58))
            .when(enabled, |s| {
              s.hover(|b| b.border_color(rgb(color)))
                .on_click(cx.listener(move |v, _, w, c| v.apply(action.clone(), w, c)))
            }),
        );
      } else {
        values = values
          .child(strong(caption, color, 11.))
          .child(detail(text).text_color(rgb(TEXT)));
      }
    }
    if choose && c.choice.is_some() && state.stale(&self.model).is_none() {
      let other = rows
        .iter()
        .find(|row| row.source == ChangeSource::Conflict && row.choice.is_none());
      let label = if other.is_some() {
        "Next conflict"
      } else if state
        .proposal
        .as_ref()
        .is_some_and(|p| p.combined.is_some())
      {
        "Review combined"
      } else {
        "Review issues"
      };
      let action = Action::InspectChange {
        at: other.map(|row| row.at.clone()),
      };
      values = values.child(
        clickable("continue-update", label)
          .w_full()
          .px_2()
          .h(px(29.))
          .gap_2()
          .mt_1()
          .rounded(px(5.))
          .bg(rgb(SELECTED))
          .hover(|s| s.bg(rgb(HOVER)))
          .child(self.trace_control("continue-update", strong(label, MINT, 12.)))
          .child(space())
          .child(Icon::Arrow.draw(MINT, 14.))
          .on_click(cx.listener(move |v, _, w, c| v.apply(action.clone(), w, c))),
      );
    }
    panel = panel.child(values);
    if let Some(current) = state.at_playhead(&self.model) {
      panel = panel.child(section().child(self.change_monitor(current)));
    }
    panel.child(self.destinations(c, cx))
  }
}
