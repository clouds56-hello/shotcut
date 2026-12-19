use super::{
  Review, Revision,
  history::{Action, Mode},
};
use crate::review::{
  ACCENT, BASE, BORDER, Icon, MUTED, PANEL, RAISED, SELECTED, TEXT, button, hint, icon_button,
  workspace,
};
use gpui::{Context, Div, Stateful, div, prelude::*, px, rgb, uniform_list};

// Both revision lists and the current branch must return to the same parked
// tab. Checking out the current branch again would lose the local undo stack.
fn revision_action(head: u64, preview: Option<u64>, revision: u64) -> Option<Action> {
  if revision == head {
    preview.map(|_| Action::Resume {})
  } else if preview == Some(revision) {
    None
  } else {
    Some(Action::Preview { revision })
  }
}

impl Revision {
  fn title(&self) -> String {
    match (self.version, self.operation.as_str()) {
      (Some(v), _) => format!("Version {v}"),
      (_, "base") => "Original cut".into(),
      (_, "earlier manifest") => "Earlier cut".into(),
      _ => self.operation.replace('_', " "),
    }
  }

  fn byline(&self) -> &str {
    match self.actor.as_str() {
      "legacy" => "Imported",
      "agent" => "Agent",
      "human" => "Human",
      other => other,
    }
  }

  fn headline(&self, history: &super::History) -> String {
    let Some(label) = history.labels.get(self.revision) else {
      return self.title();
    };
    match (self.version, self.operation.as_str()) {
      (Some(v), _) => format!("v{v} · {}", label.title),
      (_, "undo" | "redo" | "restore" | "discard") => format!("{} · {}", self.title(), label.title),
      _ if self.parent.is_none() => format!("{} · {}", self.title(), label.title),
      _ => label.title.clone(),
    }
  }

  fn tip(&self, history: &super::History, preview: Option<u64>) -> String {
    let head = history.active().head;
    let verb = match revision_action(head, preview, self.revision) {
      Some(Action::Resume {}) => "Return to head",
      Some(_) => "Preview",
      None if self.revision == head => "Current head",
      None => "Previewing",
    };
    let parent = self
      .parent
      .map_or_else(String::new, |p| format!("   ·   From r{p}"));
    let mut text = format!(
      "{verb} r{}   ·   {}   ·   {}   ·   {}{parent}",
      self.revision,
      self.title(),
      self.byline(),
      self.branch
    );
    if let Some(label) = history.labels.get(self.revision) {
      text.push('\n');
      text.push_str(&label.details);
    }
    text
  }
}

impl Review {
  pub(super) fn history_click(&mut self, id: &str, action: Action, cx: &mut Context<Self>) {
    self.flush_history(cx);
    self.drafts.error = self
      .history_action(id, action, cx)
      .err()
      .map(|e| e.to_string());
    cx.notify();
  }

  pub(in crate::review) fn displayed_revision(&self) -> Option<super::DisplayedRevision> {
    if self.comparing_versions() || self.preview.is_none() {
      return None;
    }
    self
      .drafts
      .book
      .displayed(self.tape.sequence_id.as_deref()?, self.tape.historical)
  }

  pub(in crate::review) fn resume_visible_cut(
    &mut self,
    window: &mut gpui::Window,
    cx: &mut Context<Self>,
  ) {
    if self.comparing_versions() || self.tape.historical.is_none() {
      return;
    }
    if let Some(id) = self.tape.sequence_id.clone() {
      self.history_click(&id, Action::Resume {}, cx);
      if self.tape.historical.is_none() {
        self.close_outputs(cx);
        self.focus_player(window, cx);
      }
    }
  }

  pub(in crate::review) fn history_return_button(
    &self,
    cx: &Context<Self>,
  ) -> Option<Stateful<Div>> {
    if self.comparing_versions() {
      return None;
    }
    let from = self.tape.historical?;
    let id = self.tape.sequence_id.clone()?;
    let target = self.return_target()?;
    let ready = self.can_navigate_project().is_ok()
      && !self.drafts.busy()
      && !self.drafts.book.pending.contains_key(&id)
      && !self.music.loading()
      && !self.comparison.adjusted();
    let mut tip = target.tip();
    if !ready {
      tip.push_str("\nFinish the current operation first.");
    }
    let back = icon_button("return-working-cut", Icon::Back, true, tip)
      .w_auto()
      .gap_1()
      .px_2()
      .text_size(px(11.))
      .child(target.button_label());
    #[cfg(feature = "visual-tests")]
    let back = back
      .relative()
      .child(self.measure_monitor("return-working-cut"));
    Some(back.when_else(
      ready,
      |button| {
        button.on_click(cx.listener(move |v, _, w, cx| {
          if v.tape.historical == Some(from) && v.tape.sequence_id.as_ref() == Some(&id) {
            v.resume_visible_cut(w, cx);
          }
        }))
      },
      |button| button.opacity(0.4).cursor_default(),
    ))
  }

  pub(in crate::review) fn history_button(
    &self,
    compact: bool,
    cx: &Context<Self>,
  ) -> Option<Stateful<Div>> {
    if self.comparing_versions() {
      return None;
    }
    let id = self.tape.sequence_id.as_ref()?;
    let h = self.drafts.book.files.get(id)?;
    let preview = self.tape.historical;
    let head = h.active().head;
    let displayed = h.displayed(preview);
    let identity = displayed.label();
    let label = if preview.is_some() {
      format!("Preview {identity}")
    } else if h.dirty() {
      format!("{identity} •")
    } else {
      identity
    };
    let mut tip = format!("History and branches    {} · Head r{head}", h.branch);
    if let Some(v) = displayed.version {
      tip.push_str(&format!(
        "\nSaved version v{v} · Revision r{}",
        displayed.revision
      ));
    } else if preview.is_none() && h.dirty() {
      let checkpoint = h.displayed(Some(h.active().checkpoint)).label();
      tip.push_str(&format!("\nDraft since {checkpoint}"));
    }
    if let Some(rev) = h.active().fork_from(preview) {
      tip.push_str(&format!("\nEditing preview r{rev} starts a new branch. Return to r{head} to continue the working cut."));
    }
    Some(
      icon_button(
        "history-panel",
        Icon::History,
        self.history_panel_open(),
        tip,
      )
      .map(|item| {
        item
          .w_auto()
          .max_w(px(176.))
          .text_size(px(if compact { 11. } else { 12. }))
          .px_2()
          .gap_1()
          .when(!compact && preview.is_none(), |item| {
            item.child(
              div()
                .min_w(px(0.))
                .truncate()
                .text_color(rgb(TEXT))
                .child(h.branch.clone()),
            )
          })
          .child(
            div()
              .min_w(px(0.))
              .truncate()
              .flex_none()
              .text_color(rgb(if displayed.edit_starts_branch {
                0xffc660
              } else {
                ACCENT
              }))
              .child(label),
          )
      })
      .on_click(cx.listener(|v, _, _, cx| {
        let open = !v.history_panel_open();
        if open {
          v.close_outputs(cx);
          v.close_details(cx);
        }
        v.drafts.book.panel = open;
        cx.notify();
      })),
    )
  }

  fn revision_compare_button(
    &self,
    revision: u64,
    selected: u64,
    strip: bool,
    weak: gpui::WeakEntity<Review>,
  ) -> Option<Stateful<Div>> {
    if revision == selected || !self.can_compare_revision(revision) {
      return None;
    }
    let key = if strip {
      "strip-compare"
    } else {
      "compare-revision"
    };
    let button = icon_button(
      (key, revision as usize),
      Icon::Compare,
      false,
      format!("Compare r{revision} (A) with r{selected} (B) at the playhead"),
    )
    .w(px(24.))
    .h(px(24.));
    #[cfg(feature = "visual-tests")]
    let button = {
      let parent = self
        .tape
        .sequence_id
        .as_deref()
        .and_then(|id| self.drafts.book.parent(id, selected));
      button
        .when(
          !strip && self.timeline_references().1 == Some(revision),
          |b| b.child(self.measure_monitor("compare-revision")),
        )
        .when(parent == Some(revision), |b| {
          b.child(self.measure_monitor(if strip {
            "strip-compare-parent"
          } else {
            "compare-parent"
          }))
        })
    };
    Some(button.on_click(move |_, w, cx| {
      cx.stop_propagation();
      let _ = weak.update(cx, |v, cx| v.timeline_compare_click(Some(revision), w, cx));
    }))
  }

  // Draw only visible revision rows. The UI never decodes edit bodies.
  // Descriptions use a small background batch without opening media.
  pub(in crate::review) fn inspector_revisions(&self, cx: &Context<Self>) -> Option<Div> {
    if self.comparing_versions() {
      return None;
    }
    let id = self.tape.sequence_id.as_ref()?;
    let history = self.drafts.book.files.get(id)?;
    let head = history.active().head;
    let preview = self.tape.historical;
    let selected = preview.unwrap_or(head);
    let focus = &self.studio.revision_focus;
    if focus
      .borrow()
      .as_ref()
      .is_none_or(|(seq, rev)| seq != id || *rev != selected)
    {
      if let Ok(index) = history
        .revisions
        .binary_search_by_key(&selected, |r| r.revision)
      {
        self.studio.revision_list.scroll_to_item_strict(
          history.revisions.len() - index - 1,
          gpui::ScrollStrategy::Center,
        );
      }
      focus.replace(Some((id.clone(), selected)));
    }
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
        file.request_labels(&sequence, rows.clone(), &entity, cx);
        rows
          .filter_map(|index| {
            let r = file
              .revisions
              .get(file.revisions.len().checked_sub(index + 1)?)?;
            let revision = r.revision;
            let current = revision == head;
            let active = revision == selected;
            let title = r.headline(file);
            let meta = format!("{}   ·   {}", r.byline(), r.branch);
            let action = revision_action(head, preview, revision);
            let tip = r.tip(file, preview);
            let compare =
              view.revision_compare_button(revision, selected, false, entity.downgrade());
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
                .children(compare)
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
                .tooltip(hint(tip.clone()))
                .when_some(action, |d, action| {
                  d.cursor_pointer()
                    .role(gpui::Role::Button)
                    .aria_label(tip)
                    .hover(|s| s.bg(rgb(RAISED)))
                    .on_click(move |_, w, cx| {
                      let _ = weak.update(cx, |v, cx| {
                        if v.tape.sequence_id.as_ref() == Some(&id) {
                          v.history_click(&id, action.clone(), cx);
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
    .track_scroll(&self.studio.revision_list)
    .flex_1()
    .min_h(px(0.));
    let id = id.clone();
    Some(
      div()
        .relative()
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
            .children(self.revision_details_button(false, cx))
            .when_else(
              self.tape.historical.is_some(),
              |bar| {
                bar.child(
                  button(
                    "inspector-resume",
                    format!("Return to r{}", history.active().head),
                    true,
                  )
                  .when_some(self.return_target(), |b, t| b.tooltip(hint(t.tip())))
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
                  icon_button(
                    "inspector-branches",
                    Icon::Branch,
                    self.drafts.book.panel,
                    "Branches and media verification",
                  )
                  .h(px(22.))
                  .on_click(cx.listener(|v, _, _, cx| {
                    v.drafts.book.panel = !v.drafts.book.panel;
                    cx.notify();
                  })),
                )
              },
            ),
        )
        .when(history.active().fork_from(preview).is_some(), |panel| {
          panel.child(
            div()
              .flex_none()
              .py_1()
              .px_2()
              .text_color(rgb(0xf2b76a))
              .child("Editing this preview starts a new branch."),
          )
        })
        .child(list)
        .child(workspace::scroll_indicator(
          &self.studio.revision_list.0.borrow().base_handle,
        )),
    )
  }

  pub(in crate::review) fn history_panel(&self, cx: &Context<Self>) -> Option<Div> {
    if !self.history_panel_open() || self.comparing_versions() {
      self.studio.strip_focus.take();
      return None;
    }
    let id = self.tape.sequence_id.as_ref()?;
    let h = self.drafts.book.files.get(id)?;
    let current = h.active();
    let preview = self.tape.historical;
    let selected = preview.unwrap_or(current.head);
    let bind = |button: Stateful<Div>, op: Option<Action>| {
      let id = id.clone();
      let disabled = op.is_none();
      button
        .when_some(op, |b, action| {
          b.on_click(cx.listener(move |v, _, w, cx| {
            v.history_click(&id, action.clone(), cx);
            v.focus_player(w, cx);
          }))
        })
        .when(disabled, |b| b.cursor_default())
    };
    let action = |key: &'static str, label: &str, op: Action| {
      bind(button(key, label.to_owned(), false).flex_none(), Some(op))
    };
    let branches = h.branches.iter().enumerate().map(|(i, (name, reference))| {
      let active = h.branch == *name;
      let op = if active {
        revision_action(current.head, preview, current.head)
      } else {
        Some(Action::Checkout { name: name.clone() })
      };
      let verb = match op {
        Some(Action::Resume {}) => "Return to",
        Some(_) => "Open",
        None => "Current branch",
      };
      let mark = if reference.head == reference.checkpoint {
        ""
      } else {
        " •"
      };
      let item = button(
        ("branch", i),
        format!("{name}{mark}  ·  r{}", reference.head),
        active,
      )
      .max_w(px(180.))
      .flex_none()
      .tooltip(hint(format!("{verb} {name} at r{}", reference.head)));
      bind(item, op)
    });
    // A fixed pitch keeps the strip stable when the text arrives. Render
    // only the viewport and a small margin, regardless of history length.
    const PITCH: f32 = 258.;
    let strip = &self.studio.revision_strip;
    let count = h.revisions.len();
    let width = f32::from(strip.bounds().size.width);
    let visible = if width > 0. {
      (width / PITCH).ceil() as usize
    } else {
      6
    };
    let focus = &self.studio.strip_focus;
    if focus
      .borrow()
      .as_ref()
      .is_none_or(|(s, r)| s != id || *r != selected)
    {
      if let Ok(i) = h.revisions.binary_search_by_key(&selected, |r| r.revision) {
        let first = (count - i - 1).saturating_sub(visible / 2);
        strip.set_offset(gpui::point(px(-(first as f32) * PITCH), px(0.)));
      }
      focus.replace(Some((id.clone(), selected)));
    }
    let offset = (-f32::from(strip.offset().x) / PITCH).floor() as usize;
    let start = offset.saturating_sub(2).min(count.saturating_sub(visible));
    let end = (start + visible + 5).min(count);
    h.request_labels(id, start..end, &cx.entity(), cx);
    let spacer = |n: usize| div().flex_none().w(px(n as f32 * PITCH));
    let revisions = (start..end).map(|i| {
      let r = &h.revisions[count - i - 1];
      let revision = r.revision;
      let op = revision_action(current.head, preview, revision);
      let title = r.headline(h);
      let tip = r.tip(h, preview);
      let item = button(
        ("revision", i),
        format!("r{revision}"),
        selected == revision,
      )
      .min_w(px(0.))
      .flex_1()
      .text_size(px(11.))
      .gap_1()
      .child(div().min_w(px(0.)).flex_1().truncate().child(title))
      .child(
        div()
          .flex_none()
          .text_size(px(10.))
          .text_color(rgb(MUTED))
          .child(r.byline().to_owned()),
      )
      .when(revision == current.head, |b| {
        b.child(
          div()
            .flex_none()
            .text_size(px(10.))
            .text_color(rgb(ACCENT))
            .child("Head"),
        )
      })
      .when(op.is_some(), |b| {
        b.role(gpui::Role::Button).aria_label(tip.clone())
      })
      .tooltip(hint(tip));
      div()
        .flex_none()
        .w(px(PITCH))
        .pr(px(4.))
        .flex()
        .items_center()
        .gap_1()
        .child(bind(item, op))
        .children(self.revision_compare_button(revision, selected, true, cx.entity().downgrade()))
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
    let tip = if let Some(error) = status["error"].as_str() {
      error.to_owned()
    } else if let Some(count) = status["relinked"].as_u64() {
      let noun = if count == 1 {
        "recording"
      } else {
        "recordings"
      };
      format!("{mode} check passed. Reconnected {count} {noun} for preview and export.")
    } else if status["status"] == "changed" {
      "The project or its sources changed. Check media again.".to_owned()
    } else {
      "Media verification status".to_owned()
    };
    let running = status["status"] == "running";
    let verify = |key: &'static str, icon: Icon, mode: Mode, tip: &'static str| {
      let item = icon_button(
        key,
        icon,
        false,
        if running {
          "Verification in progress"
        } else {
          tip
        },
      )
      .when(running, |b| b.opacity(0.4));
      bind(item, (!running).then_some(Action::Verify { mode }))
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
            .children(self.revision_details_button(true, cx))
            .children(self.outputs_button(true, cx))
            .child(Icon::Branch.glyph(MUTED))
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
            .when(preview.is_some(), |bar| {
              bar
                .child(
                  action(
                    "resume-head",
                    &format!("Return to r{}", current.head),
                    Action::Resume {},
                  )
                  .when_some(self.return_target(), |b, t| b.tooltip(hint(t.tip()))),
                )
                .when(selected != current.head, |bar| {
                  bar.child(
                    action(
                      "restore-revision",
                      "Restore as draft",
                      Action::Restore { revision: selected },
                    )
                    .tooltip(hint(format!(
                      "Copy r{selected} into a new draft on {}",
                      h.branch
                    ))),
                  )
                })
            })
            .child(
              div()
                .id("media-status")
                .flex_none()
                .px_1()
                .text_color(rgb(match status["status"].as_str() {
                  Some("failed" | "offline") => 0xf2b76a,
                  Some("running") => ACCENT,
                  _ => MUTED,
                }))
                .child(label)
                .tooltip(hint(tip)),
            )
            .child(verify(
              "check-quick",
              Icon::VerifyQuick,
              Mode::Quick,
              "Quick check of file sizes and sampled media",
            ))
            .child(verify(
              "check-full",
              Icon::VerifyFull,
              Mode::Full,
              "Verify full media files",
            ))
            .child(bind(
              icon_button(
                "fork-revision",
                Icon::NewBranch,
                false,
                format!("New branch    {name} from r{selected}"),
              ),
              Some(Action::Branch {
                name,
                revision: Some(selected),
              }),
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
            .overflow_x_scroll()
            .track_scroll(strip)
            .child(spacer(start))
            .children(revisions)
            .child(spacer(count - end)),
        ),
    )
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_a_preview_away_from_the_working_head_forks() {
    let branch = super::super::Ref {
      head: 7,
      checkpoint: 5,
    };
    assert_eq!(branch.fork_from(None), None);
    assert_eq!(branch.fork_from(Some(7)), None);
    assert_eq!(branch.fork_from(Some(5)), Some(5));
    assert_eq!(branch.fork_from(Some(9)), Some(9));
  }

  #[test]
  fn selecting_head_only_resumes_an_existing_preview() {
    assert!(revision_action(5, None, 5).is_none());
    for preview in [3, 5] {
      assert!(matches!(
        revision_action(5, Some(preview), 5),
        Some(Action::Resume {})
      ));
    }
    assert!(revision_action(5, Some(3), 3).is_none());
    for preview in [None, Some(3), Some(5)] {
      assert!(matches!(
        revision_action(5, preview, 2),
        Some(Action::Preview { revision: 2 })
      ));
    }
  }
}
