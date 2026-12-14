use super::{
  Review,
  history::{Action, Mode},
};
use crate::review::{ACCENT, BASE, BORDER, MUTED, PANEL, RAISED, SELECTED, TEXT, button, hint};
use gpui::{Context, Div, Stateful, div, prelude::*, px, rgb, uniform_list};

impl Review {
  fn history_click(&mut self, id: &str, action: Action, cx: &mut Context<Self>) {
    self.flush_history(cx);
    self.drafts.error = self
      .history_action(id, action, cx)
      .err()
      .map(|e| e.to_string());
    cx.notify();
  }

  pub(in crate::review) fn history_button(
    &self,
    compact: bool,
    cx: &Context<Self>,
  ) -> Option<Stateful<Div>> {
    let id = self.tape.sequence_id.as_ref()?;
    let h = self.drafts.book.files.get(id)?;
    let label = if let Some(rev) = self.tape.historical {
      format!("Preview r{rev}")
    } else if compact {
      "History".to_owned()
    } else {
      format!(
        "History · {}{}",
        h.branch,
        if h.dirty() { " •" } else { "" }
      )
    };
    Some(
      button("history-panel", label, self.drafts.book.panel)
        .flex_none()
        .max_w(px(158.))
        .truncate()
        .tooltip(hint(format!(
          "Browse drafts, versions and branches   ·   {}",
          h.branch
        )))
        .on_click(cx.listener(|v, _, _, cx| {
          v.drafts.book.panel = !v.drafts.book.panel;
          cx.notify();
        })),
    )
  }

  // Draw only the visible revision rows. Opening the inspector must never
  // deserialize saved edits or read the original media.
  pub(in crate::review) fn inspector_revisions(&self, cx: &Context<Self>) -> Option<Div> {
    if self.comparing_versions() {
      return None;
    }
    let id = self.tape.sequence_id.as_ref()?;
    let history = self.drafts.book.files.get(id)?;
    let head = history.active().head;
    let selected = self.tape.historical.unwrap_or(head);
    let sequence = id.clone();
    let entity = cx.entity();
    let list = uniform_list(
      gpui::SharedString::from(format!("revision-list-{sequence}")),
      history.revisions.len(),
      move |rows, _, cx| {
        let view = entity.read(cx);
        let Some(file) = view.drafts.book.files.get(&sequence) else {
          return Vec::new();
        };
        rows
          .filter_map(|index| {
            let r = file
              .revisions
              .get(file.revisions.len().checked_sub(index + 1)?)?;
            let revision = r.revision;
            let current = revision == head;
            let active = revision == selected;
            let title = match (r.version, r.operation.as_str()) {
              (Some(v), _) => format!("Version {v}"),
              (_, "base") => "Original cut".to_owned(),
              (_, "earlier manifest") => "Earlier cut".to_owned(),
              _ => r.operation.replace('_', " "),
            };
            let actor = match r.actor.as_str() {
              "legacy" => "Imported",
              "agent" => "Agent",
              "human" => "Human",
              other => other,
            };
            let meta = format!("{actor}   ·   {}", r.branch);
            let tip = if current {
              "Return to head".into()
            } else {
              format!("Preview r{revision}   ·   {meta}")
            };
            let id = sequence.clone();
            let weak = entity.downgrade();
            Some(
              div()
                .id(("inspect-revision", index))
                .w_full()
                .h(px(43.))
                .px_2()
                .flex()
                .items_center()
                .gap_2()
                .border_b_1()
                .border_color(rgb(BASE))
                .bg(rgb(if active { SELECTED } else { PANEL }))
                .child(
                  div()
                    .w(px(38.))
                    .flex_none()
                    .truncate()
                    .text_color(rgb(if active { ACCENT } else { MUTED }))
                    .child(format!("r{revision}")),
                )
                .child(
                  div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .child(div().truncate().text_color(rgb(TEXT)).child(title))
                    .child(
                      div()
                        .truncate()
                        .text_color(rgb(MUTED))
                        .text_size(px(10.))
                        .child(meta),
                    ),
                )
                .child(
                  div()
                    .flex_none()
                    .text_color(rgb(if active { ACCENT } else { MUTED }))
                    .child(if current {
                      "Head"
                    } else if active {
                      "Preview"
                    } else {
                      "›"
                    }),
                )
                .when(!active, |d| {
                  d.cursor_pointer()
                    .hover(|s| s.bg(rgb(RAISED)))
                    .tooltip(hint(tip))
                    .on_click(move |_, w, cx| {
                      let _ = weak.update(cx, |v, cx| {
                        if v.tape.sequence_id.as_ref() == Some(&id) {
                          let action = if current {
                            Action::Resume {}
                          } else {
                            Action::Preview { revision }
                          };
                          v.history_click(&id, action, cx);
                          v.focus_player(w, cx);
                        }
                      });
                    })
                }),
            )
          })
          .collect()
      },
    )
    .flex_1()
    .min_h(px(0.));
    let id = id.clone();
    Some(
      div()
        .flex_1()
        .min_h(px(0.))
        .flex()
        .flex_col()
        .text_size(px(11.))
        .child(
          div()
            .flex_none()
            .h(px(34.))
            .bg(rgb(RAISED))
            .px_2()
            .flex()
            .gap_1()
            .items_center()
            .child(
              div()
                .flex_1()
                .min_w(px(0.))
                .truncate()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(format!("Revisions   ·   {}", history.branch)),
            )
            .when_else(
              self.tape.historical.is_some(),
              |bar| {
                bar.child(
                  button("inspector-resume", "Return to head", true)
                    .text_size(px(11.))
                    .h(px(22.))
                    .on_click(cx.listener(move |v, _, w, cx| {
                      v.history_click(&id, Action::Resume {}, cx);
                      v.focus_player(w, cx);
                    })),
                )
              },
              |bar| {
                bar.child(
                  button("inspector-branches", "Branches", self.drafts.book.panel)
                    .h(px(22.))
                    .text_size(px(11.))
                    .bg(rgb(BASE))
                    .tooltip(hint("Show branch and media controls"))
                    .on_click(cx.listener(|v, _, _, cx| {
                      v.drafts.book.panel = !v.drafts.book.panel;
                      cx.notify();
                    })),
                )
              },
            ),
        )
        .when(selected != head, |panel| {
          panel.child(
            div()
              .flex_none()
              .py_1()
              .px_2()
              .text_color(rgb(0xf2b76a))
              .child("Editing this preview starts a new branch."),
          )
        })
        .child(list),
    )
  }

  pub(in crate::review) fn history_panel(&self, cx: &Context<Self>) -> Option<Div> {
    if !self.drafts.book.panel || self.comparing_versions() {
      return None;
    }
    let id = self.tape.sequence_id.as_ref()?;
    let h = self.drafts.book.files.get(id)?;
    let current = h.active();
    let selected = self.tape.historical.unwrap_or(current.head);
    let action = |key: &'static str, label: &str, op: Action| {
      let id = id.clone();
      button(key, label.to_owned(), false)
        .flex_none()
        .on_click(cx.listener(move |v, _, _, cx| v.history_click(&id, op.clone(), cx)))
    };
    let branches = h.branches.iter().enumerate().map(|(i, (name, reference))| {
      let id = id.clone();
      let branch = name.clone();
      let label = if reference.head == reference.checkpoint {
        name.clone()
      } else {
        format!("{name} •")
      };
      button(("branch", i), label, h.branch == *name)
        .flex_none()
        .tooltip(hint(format!("Open {name} at r{}", reference.head)))
        .on_click(cx.listener(move |v, _, _, cx| {
          v.history_click(
            &id,
            Action::Checkout {
              name: branch.clone(),
            },
            cx,
          )
        }))
    });
    let revisions = h.revisions.iter().rev().enumerate().map(|(i, r)| {
      let id = id.clone();
      let revision = r.revision;
      let kind = r
        .version
        .map(|v| format!("v{v}"))
        .unwrap_or_else(|| r.operation.clone());
      let label = format!("r{revision}   {kind} · {}", r.actor);
      let title = format!(
        "{} · {} · {}",
        r.branch,
        r.parent
          .map_or_else(|| "Root".into(), |p| format!("From r{p}")),
        if r.revision == current.head {
          "Current"
        } else {
          "Preview"
        }
      );
      button(("revision", i), label, selected == revision)
        .flex_none()
        .tooltip(hint(title))
        .on_click(
          cx.listener(move |v, _, _, cx| v.history_click(&id, Action::Preview { revision }, cx)),
        )
    });
    let status = &h.verification;
    let mode = if status["mode"] == "full" {
      "Full"
    } else {
      "Quick"
    };
    let label = match status["status"].as_str() {
      Some("verified") => format!("{mode} · {}/{}", status["matched"], status["total"]),
      Some("running") => format!("{mode} · Checking…"),
      Some("offline") => format!("Offline · {}/{}", status["matched"], status["total"]),
      Some("failed") => format!("{mode} · Failed"),
      _ => "Check media".into(),
    };
    let name = (1..)
      .map(|n| format!("take-{n}"))
      .find(|name| !h.branches.contains_key(name))
      .unwrap();
    Some(
      div()
        .flex()
        .flex_col()
        .flex_none()
        .px_2()
        .py_1()
        .gap_1()
        .bg(rgb(PANEL))
        .border_b_1()
        .border_color(rgb(BORDER))
        .child(
          div()
            .flex()
            .items_center()
            .gap_1()
            .child(div().text_color(rgb(MUTED)).px_1().child("Branches"))
            .child(
              div()
                .id("branches")
                .flex()
                .items_center()
                .gap_1()
                .min_w(px(0.))
                .flex_1()
                .overflow_x_scroll()
                .children(branches),
            )
            .when(self.tape.historical.is_some(), |bar| {
              bar
                .child(
                  div()
                    .text_color(rgb(ACCENT))
                    .child(format!("Preview r{selected}")),
                )
                .child(action("resume-head", "Return to head", Action::Resume {}))
                .child(action(
                  "restore-revision",
                  "Restore as draft",
                  Action::Restore { revision: selected },
                ))
            })
            .child(
              action("check-quick", &label, Action::Verify { mode: Mode::Quick }).tooltip(hint(
                status["error"]
                  .as_str()
                  .unwrap_or("Check media size and sampled contents")
                  .to_owned(),
              )),
            )
            .child(action(
              "check-full",
              "Verify full",
              Action::Verify { mode: Mode::Full },
            ))
            .child(action(
              "fork-revision",
              "New branch",
              Action::Branch {
                name,
                revision: Some(selected),
              },
            ))
            .when(h.dirty() && self.tape.historical.is_none(), |bar| {
              bar.child(action("discard-draft", "Discard draft", Action::Discard {}))
            }),
        )
        .child(
          div()
            .id("revisions")
            .flex()
            .items_center()
            .gap_1()
            .overflow_x_scroll()
            .children(revisions),
        ),
    )
  }
}
