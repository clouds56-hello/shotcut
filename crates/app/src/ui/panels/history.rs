mod changes;
mod exports;
use super::*;
use crate::versions::Write;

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
          .child(self.history_step(Write::Undo, cx))
          .child(self.history_step(Write::Redo, cx))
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
          .child(card("Live", MINT, SELECTED))
          .when(m.status.dirty, |s| {
            s.child(space()).child(
              button(
                cx,
                "compare-base",
                Icon::Compare,
                "Compare with the working base",
                false,
                Action::CompareBase {},
              )
              .size(px(20.)),
            )
          }),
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
    for (i, file) in files.files.iter().enumerate() {
      let action = Action::CompareWorking {
        token: file.status.token,
      };
      let label = format!("Compare a snapshot of {}", file.name);
      panel = panel.child(
        clickable(("other-work", i), label)
          .w_full()
          .gap_2()
          .flex_none()
          .p_2()
          .mt_1()
          .rounded(px(5.))
          .bg(rgb(RAISED))
          .hover(|s| s.bg(rgb(HOVER)))
          .child(
            column()
              .flex_1()
              .gap_1()
              .child(strong(file.name.clone(), TEXT, 12.))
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
          .child(Icon::Compare.draw(SOFT, 16.))
          .when(!files.busy(), |s| {
            s.on_click(cx.listener(move |v, _, w, c| v.apply(action.clone(), w, c)))
          }),
      );
    }
    panel
  }

  pub(super) fn versions(&self, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    if m.reference.is_some() {
      return self.changes_panel(cx);
    }
    let mut panel = column()
      .flex_none()
      .child(self.working_files(cx))
      .children(self.history_feedback())
      .children(self.update_invites(false, cx));
    let Some(info) = &m.info else {
      return panel.child(section().child(detail(
        "History offline. Reconnect the matching project file to compare revisions.",
      )));
    };
    panel = panel
      .child(self.exports_link(info, cx))
      .child(heading(Icon::History, "Published revisions").mx_3());
    for (i, r) in info.revisions.iter().enumerate().rev() {
      let revision = Some(r.id);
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
        clickable(("revision", i), "Compare with this revision")
          .w_full()
          .gap_2()
          .px_3()
          .py_3()
          .border_b_1()
          .border_color(rgb(EDGE))
          .hover(|s| s.bg(rgb(HOVER)))
          .child(
            column()
              .flex_1()
              .gap_1()
              .child(
                row()
                  .gap_2()
                  .child(strong(label, TEXT, 13.))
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
          .child(Icon::Compare.draw(SOFT, 16.))
          .on_click(cx.listener(move |v, _, w, c| v.apply(Action::Compare { revision }, w, c))),
      );
    }
    panel
  }
}
