use super::*;

impl Review {
  fn working_files(&self, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let files = &self.alternatives;
    let mut panel = section()
      .child(
        row()
          .gap_1()
          .child(strong("Working files", TEXT, 13.))
          .child(space())
          .when(files.busy(), |s| s.child(txt("Reading…", SOFT, 11.)))
          .child(
            button(
              cx,
              "refresh-alternatives",
              Icon::Refresh,
              "Find working files in this folder",
              files.busy(),
              Action::RefreshAlternatives {},
            )
            .size(px(24.)),
          ),
      )
      .child(
        row()
          .gap_2()
          .child(strong(files.active_name(), MINT, 13.))
          .child(card("Live", MINT, SELECTED)),
      )
      .child(field("Based on", m.revision_name(m.status.base)))
      .child(field(
        "State",
        if m.status.dirty {
          "Modified"
        } else if m.info.is_none() {
          "Detached"
        } else {
          "Published"
        },
      ));
    if let Some(message) = &files.error {
      panel = panel.child(detail(message.clone()).text_color(rgb(AMBER)));
    }
    let token = m.reference.as_ref().and_then(|r| match &r.source {
      ReferenceSource::Working { status, .. } => Some(status.token),
      _ => None,
    });
    if token.is_some() && !files.files.iter().any(|f| Some(f.status.token) == token) {
      panel = panel.child(
        detail("A is an older snapshot. Select a file to compare its current state.")
          .text_color(rgb(BLUE)),
      );
    }
    for (i, file) in files.files.iter().enumerate() {
      let selected = token == Some(file.status.token);
      let action = if selected {
        Action::Compare { revision: None }
      } else {
        Action::CompareWorking {
          token: file.status.token,
        }
      };
      let label = if selected {
        "End comparison".to_owned()
      } else {
        format!("Compare a snapshot of {}", file.name)
      };
      panel = panel.child(
        clickable(("other-work", i), label)
          .w_full()
          .gap_2()
          .flex_none()
          .p_2()
          .mt_1()
          .rounded(px(5.))
          .bg(rgb(if selected { 0x283650 } else { RAISED }))
          .hover(|s| s.bg(rgb(HOVER)))
          .child(
            column()
              .flex_1()
              .gap_1()
              .child(strong(
                file.name.clone(),
                if selected { BLUE } else { TEXT },
                12.,
              ))
              .child(txt(
                format!(
                  "{}  ·  Snapshot {}",
                  m.revision_name(file.status.base),
                  file.status.generation
                ),
                SOFT,
                11.,
              )),
          )
          .child(Icon::Compare.draw(if selected { BLUE } else { SOFT }, 16.))
          .when(!files.busy(), |s| {
            s.on_click(cx.listener(move |v, _, w, c| v.apply(action.clone(), w, c)))
          }),
      );
    }
    panel
  }

  pub(super) fn versions(&self, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let mut panel = column().flex_none().child(self.working_files(cx));
    let Some(info) = &m.info else {
      return panel.child(section().child(detail(
        "History offline. Reconnect the matching project file to compare revisions.",
      )));
    };
    panel = panel.child(heading(Icon::History, "Published revisions").mx_3());
    for (i, r) in info.revisions.iter().enumerate().rev() {
      let selected = m.reference.as_ref().and_then(|p| p.revision()) == Some(r.id);
      let revision = (!selected).then_some(r.id);
      let label = m.revision_name(r.id);
      let active = m.status.base == r.id;
      let heads = info
        .branches
        .iter()
        .filter(|(_, rev)| **rev == r.id)
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>();
      let labels = info
        .checkpoints
        .iter()
        .filter(|(name, rev)| **rev == r.id && name.as_str() != label)
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>();
      panel = panel.child(
        clickable(
          ("revision", i),
          if selected {
            "End comparison"
          } else {
            "Compare with this revision"
          },
        )
        .w_full()
        .gap_2()
        .px_3()
        .py_3()
        .border_b_1()
        .border_color(rgb(EDGE))
        .when(selected, |s| s.bg(rgb(SELECTED)))
        .hover(|s| s.bg(rgb(HOVER)))
        .child(
          column()
            .flex_1()
            .gap_1()
            .child(
              row()
                .gap_2()
                .child(strong(label, if selected { MINT } else { TEXT }, 13.))
                .when(active, |b| b.child(card("Base", MINT, SELECTED))),
            )
            .when(!heads.is_empty(), |el| {
              el.child(txt(format!("{} · Head", heads.join(", ")), MINT, 11.))
            })
            .when(!labels.is_empty(), |el| {
              el.child(txt(labels.join(", "), SOFT, 11.))
            })
            .child(detail(r.message.clone()))
            .child(txt(
              format!("Revision {}  ·  {:?}", i + 1, r.actor),
              DIM,
              11.,
            )),
        )
        .child(Icon::Compare.draw(if selected { MINT } else { SOFT }, 16.))
        .on_click(cx.listener(move |v, _, w, c| v.apply(Action::Compare { revision }, w, c))),
      );
    }
    panel
  }
}
