use super::{
  Review,
  history::{Action, Mode},
};
use crate::review::{ACCENT, BORDER, MUTED, PANEL, button, hint};
use gpui::{Context, Div, Stateful, div, prelude::*, px, rgb};

impl Review {
  fn history_click(&mut self, id: &str, action: Action, cx: &mut Context<Self>) {
    self.flush_history(cx);
    self.drafts.error = self
      .history_action(id, action, cx)
      .err()
      .map(|e| e.to_string());
    cx.notify();
  }

  pub(in crate::review) fn history_button(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
    let id = self.tape.sequence_id.as_ref()?;
    let h = self.drafts.book.files.get(id)?;
    let label = if let Some(rev) = self.tape.historical {
      format!("Preview r{rev}")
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
        .tooltip(hint("Browse drafts, versions and branches"))
        .on_click(cx.listener(|v, _, _, cx| {
          v.drafts.book.panel = !v.drafts.book.panel;
          cx.notify();
        })),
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
