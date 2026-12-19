//! Read one group of changes at a time without discarding the working
//! playhead. Both side links open revision previews, including the head.
use super::super::history::Action;
use super::*;
use crate::review::{
  ACCENT, BASE, BORDER, Icon, MUTED, RAISED, TEXT, button, hint, icon_button, studio::Section,
  workspace,
};
use gpui::{AppContext, Context, Div, Stateful, div, prelude::*, px, rgb};
use std::sync::Arc;

pub(in crate::review::drafts::cut) struct Details {
  ticket: Arc<()>,
  revision: u64,
  parent: u64,
  selected: u64,
  focused: Option<usize>,
  result: Option<Result<Difference, String>>,
}

impl Review {
  fn selected_revision(&self) -> Option<(&str, &History, u64)> {
    if self.preview.is_none() || self.comparing_versions() || self.comparison.active() {
      return None;
    }
    let id = self.tape.sequence_id.as_deref()?;
    let history = self.drafts.book.files.get(id)?;
    Some((
      id,
      history,
      self.tape.historical.unwrap_or(history.active().head),
    ))
  }

  fn visible_details(&self) -> Option<&Details> {
    if self.showing_outputs()
      || self.studio.section != Section::History
      || self.inspecting_layers()
      || self.notes.open
      || !self.active_panels().inspector
      || self.active_panels().cinema
    {
      return None;
    }
    let (_, history, selected) = self.selected_revision()?;
    history.details.as_ref().filter(|d| d.selected == selected)
  }

  pub(in crate::review) fn history_panel_open(&self) -> bool {
    self.drafts.book.panel && !self.showing_outputs() && self.visible_details().is_none()
  }

  // Highlight the changed track while the detail pane retains keyboard
  // and Inspector ownership. No editable layer is selected by this cue.
  pub(in crate::review) fn revision_layer(&self) -> Option<(&str, Option<&str>)> {
    let d = self.visible_details()?;
    let group = d.result.as_ref()?.as_ref().ok()?.groups.get(d.focused?)?;
    let at = if d.selected == d.parent {
      group.before_ms
    } else {
      group.after_ms
    };
    if at != Some(self.scene_time()) {
      return None;
    }
    let stage = self.tape.recipe.scene.as_ref()?;
    match &group.subject {
      Subject::Track { id } => Some((id, None)),
      Subject::Placement { id } => {
        let track = stage
          .tracks
          .iter()
          .find(|t| t.at(self.scene_time()).is_some_and(|p| &p.id == id))?;
        Some((&track.id, Some(id)))
      }
      _ => None,
    }
  }

  pub(in crate::review) fn revision_details_state(&self) -> Option<Value> {
    let d = self.visible_details()?;
    Some(
      json!({"from_revision":d.parent, "revision":d.revision,"selected":d.selected,"focused":d.focused,"track":self.revision_layer().map(|(t,_)|t),
      "pending":d.result.is_none(),"error":d.result.as_ref().and_then(|r|r.as_ref().err())}),
    )
  }

  pub(in crate::review::drafts::cut) fn close_details(&mut self, cx: &mut Context<Self>) {
    if let Some(id) = self.tape.sequence_id.as_deref()
      && let Some(h) = self.drafts.book.files.get_mut(id)
    {
      h.details = None;
      self.studio.revision_changes.remove(id);
    }
    cx.notify()
  }

  fn show_details(&mut self, cx: &mut Context<Self>) {
    self.flush_history(cx);
    let Some((id, h, revision)) = self.selected_revision() else {
      return;
    };
    let Some(parent) = h.info(revision).ok().and_then(|r| r.parent) else {
      return;
    };
    let file = h.path.clone();
    let id = id.to_owned();
    let ticket = Arc::new(());
    let state = Details {
      ticket: ticket.clone(),
      parent,
      revision,
      selected: revision,
      focused: None,
      result: None,
    };
    self.drafts.book.files.get_mut(&id).unwrap().details = Some(state);
    self.set_panels(None, Some(true));
    self.inspect_shot_section(Section::History, cx);
    let sequence = id.clone();
    let task = cx.background_spawn(async move {
      open(&file, false)
        .and_then(|db| Difference::read(&db, &sequence, revision, Some(parent)))
        .map_err(|err| err.to_string())
    });
    cx.spawn(async move |v, cx| {
      let result = task.await;
      let _ = v.update(cx, |v, cx| {
        if let Some(d) = v
          .drafts
          .book
          .files
          .get_mut(&id)
          .and_then(|h| h.details.as_mut())
          && Arc::ptr_eq(&d.ticket, &ticket)
        {
          if let Ok(changes) = &result
            && !changes.groups.is_empty()
          {
            v.studio.revision_changes.insert(
              id.clone(),
              gpui::ListState::new(changes.groups.len(), gpui::ListAlignment::Top, px(140.)),
            );
          }
          d.result = Some(result);
          if v.tape.sequence_id.as_deref() == Some(&id) {
            cx.notify();
          }
        }
      });
    })
    .detach();
    cx.notify()
  }

  pub(in crate::review::drafts::cut) fn revision_details_button(
    &self,
    strip: bool,
    cx: &Context<Self>,
  ) -> Option<Stateful<Div>> {
    let (_, h, rev) = self.selected_revision()?;
    let active = self.visible_details().is_some();
    let parent = h.info(rev).ok()?.parent?;
    let tip = if active {
      "Return to revisions".into()
    } else {
      format!("Inspect changes from r{parent} to r{rev}")
    };
    let key = if strip {
      "strip-details"
    } else {
      "revision-details"
    };
    let item = icon_button(key, Icon::List, active, tip)
      .h(px(23.))
      .w(px(24.));
    #[cfg(feature = "visual-tests")]
    let item = item.relative().child(self.measure_monitor(key));
    Some(item.on_click(cx.listener(move |v, _, w, cx| {
      if active {
        v.close_details(cx)
      } else {
        v.show_details(cx)
      }
      v.focus_player(w, cx);
    })))
  }

  fn preview_change(
    &mut self,
    ticket: &Arc<()>,
    index: usize,
    revision: u64,
    time: u64,
    cx: &mut Context<Self>,
  ) {
    self.flush_history(cx);
    let Some(details) = self
      .visible_details()
      .filter(|d| Arc::ptr_eq(&d.ticket, ticket))
    else {
      return;
    };
    if revision != details.revision && revision != details.parent {
      return;
    }
    let Some(id) = self.tape.sequence_id.clone() else {
      return;
    };
    if self.tape.historical != Some(revision) {
      if let Err(e) = self.history_action(&id, Action::Preview { revision }, cx) {
        self.drafts.error = Some(e.to_string());
        cx.notify();
        return;
      }
      self.inspect_shot_section(Section::History, cx);
    }
    if let Some(d) = self
      .drafts
      .book
      .files
      .get_mut(&id)
      .and_then(|h| h.details.as_mut())
    {
      d.selected = revision;
      d.focused = Some(index);
    }
    self.tape.layers.reveal_track();
    self.select_timeline(cx);
    self.seek_tape(time, 0., cx);
    cx.notify();
  }

  fn revision_change_row(&self, index: usize, viewer: gpui::WeakEntity<Self>) -> Option<Div> {
    let details = self.visible_details()?;
    let d = details.result.as_ref()?.as_ref().ok()?;
    let g = d.groups.get(index)?;
    let link = |before: bool| {
      let (key, rev, at) = if before {
        ("change-before", details.parent, g.before_ms)
      } else {
        ("change-after", details.revision, g.after_ms)
      };
      let time = at.map(format_time).unwrap_or_else(|| "—".into());
      let tip = if g.is_end_key(before) {
        format!("Preview r{rev} at {time}, the last visible frame before the end key")
      } else if at.is_some() {
        format!("Preview r{rev} at {time}")
      } else {
        format!("No matching interval in r{rev}")
      };
      let selected = details.focused == Some(index)
        && self.tape.historical == Some(rev)
        && at == Some(self.tape_position());
      let b = button((key, index), format!("r{rev}  {time}"), selected)
        .h(px(23.))
        .flex_1()
        .px_1()
        .text_size(px(11.))
        .tooltip(hint(tip.clone()));
      #[cfg(feature = "visual-tests")]
      let b = b.when(index == 0, |b| {
        b.relative().child(self.measure_monitor(key))
      });
      let ticket = details.ticket.clone();
      b.when(at.is_none(), |b| b.opacity(0.48).cursor_default())
        .when_some(at, |b, ms| {
          b.role(gpui::Role::Button).aria_label(tip).on_click({
            let viewer = viewer.clone();
            move |_, w, cx| {
              let _ = viewer.update(cx, |v, cx| {
                v.preview_change(&ticket, index, rev, ms, cx);
                v.focus_player(w, cx)
              });
            }
          })
        })
    };
    let timed = g.before_ms.is_some() || g.after_ms.is_some();
    Some(
      div()
        .p_2()
        .border_b_1()
        .border_color(rgb(BORDER))
        .when(timed, |row| {
          row.child(
            div()
              .flex()
              .gap_1()
              .mb_1()
              .child(link(true))
              .child(link(false)),
          )
        })
        .children(
          d.changes[g.lines.clone()]
            .iter()
            .enumerate()
            .map(|(i, line)| {
              div()
                .text_color(rgb(if i == 0 { TEXT } else { MUTED }))
                .child(line.clone())
            }),
        ),
    )
  }

  pub(in crate::review) fn revision_details(&self, cx: &Context<Self>) -> Option<Div> {
    let details = self.visible_details()?;
    let head = self.selected_revision()?.1.active().head;
    let body = div().relative().flex_1().min_h(px(0.)).overflow_hidden();
    let body = match &details.result {
      None => body.p_2().child("Reading changes…"),
      Some(Err(error)) => body.p_2().child(error.clone()),
      Some(Ok(d)) if d.groups.is_empty() => body.p_2().child(d.summary.clone()),
      Some(Ok(_)) => {
        let list = self
          .studio
          .revision_changes
          .get(self.tape.sequence_id.as_deref()?)?;
        let entity = cx.entity();
        let rows = gpui::list(list.clone(), move |i, _, cx| {
          entity
            .read(cx)
            .revision_change_row(i, entity.downgrade())
            .unwrap_or_else(div)
            .into_any_element()
        });
        #[cfg(feature = "visual-tests")]
        let body = body.when(self.offscreen, |b| {
          b.child(self.measure_monitor("history-changes-viewport"))
        });
        body
          .child(rows.size_full())
          .child(workspace::list_indicator(list))
      }
    };
    let back = icon_button(
      "revision-list-back",
      Icon::Back,
      false,
      "Return to revisions",
    )
    .w(px(22.))
    .h(px(23.));
    #[cfg(feature = "visual-tests")]
    let back = back
      .relative()
      .child(self.measure_monitor("revision-list-back"));
    let header = div()
      .flex()
      .flex_none()
      .gap_1()
      .px_1()
      .h(px(34.))
      .bg(rgb(RAISED))
      .items_center()
      .child(back.on_click(cx.listener(|v, _, w, cx| {
        v.close_details(cx);
        v.focus_player(w, cx)
      })))
      .child(
        div()
          .min_w(px(0.))
          .truncate()
          .flex_1()
          .text_color(rgb(ACCENT))
          .child(format!("r{} → r{}", details.parent, details.revision)),
      )
      .when(self.tape.historical.is_some(), |row| {
        let resume = button("changes-resume", format!("Return to r{head}"), true)
          .when_some(self.return_target(), |b, t| b.tooltip(hint(t.tip())))
          .text_size(px(11.))
          .h(px(22.));
        #[cfg(feature = "visual-tests")]
        let resume = resume
          .relative()
          .child(self.measure_monitor("changes-resume"));
        row.child(resume.on_click(cx.listener(|v, _, w, cx| {
          if let Some(id) = v.tape.sequence_id.clone() {
            v.close_details(cx);
            v.history_click(&id, Action::Resume {}, cx);
            v.focus_player(w, cx)
          }
        })))
      });
    Some(
      div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.))
        .bg(rgb(BASE))
        .text_size(px(11.))
        .text_color(rgb(TEXT))
        .child(header)
        .when(
          self
            .displayed_revision()
            .is_some_and(|r| r.edit_starts_branch),
          |p| {
            p.child(
              div()
                .flex_none()
                .px_2()
                .py_1()
                .text_color(rgb(0xf2b76a))
                .child("Editing this preview starts a new branch."),
            )
          },
        )
        .child(body),
    )
  }
}
