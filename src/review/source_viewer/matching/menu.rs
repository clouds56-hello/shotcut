//! A frame may occur more than once. Highlighting a choice leaves both
//! playheads alone and a changed frame invalidates the open choices.
use super::*;

pub(in crate::review::source_viewer) struct MatchMenu {
  sequence: Option<String>,
  source_ms: u64,
  hits: Vec<Hit>,
  action: MatchAction,
  selected: usize,
  scroll: UniformListScrollHandle,
}

impl MatchMenu {
  fn current(&self, v: &Review) -> bool {
    v.paused_source().is_ok_and(|s| {
      self.source_ms == s.snapshot.source_ms
        && self.sequence == v.tape.sequence_id
        && self.hits == v.frame_hits(s)
    })
  }
}

impl Review {
  fn match_menu(&self) -> Option<&MatchMenu> {
    self.source_viewer.as_ref()?.match_menu.as_ref()
  }

  pub(in crate::review) fn match_menu_state(&self) -> Value {
    let Some(menu) = self.match_menu().filter(|m| m.current(self)) else {
      return Value::Null;
    };
    json!({"shot_id":menu.hits[menu.selected].shot_id, "mark":menu.action==MatchAction::Mark})
  }

  pub(in crate::review::source_viewer) fn show_match_menu(
    &mut self,
    action: MatchAction,
    selected: Option<&str>,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let s = self.paused_source()?;
    let hits = self.frame_hits(s);
    if hits.is_empty() {
      return Err("No matching shot retains this source frame.".into());
    }
    let selected = if let Some(id) = selected {
      hits
        .iter()
        .position(|h| h.shot_id == id)
        .ok_or("Choose a matching shot.")?
    } else {
      hits
        .iter()
        .position(|h| Some(h.shot - 1) == self.current_row())
        .unwrap_or_default()
    };
    let scroll = UniformListScrollHandle::new();
    scroll.scroll_to_item_strict(selected, ScrollStrategy::Center);
    let menu = MatchMenu {
      sequence: self.tape.sequence_id.clone(),
      source_ms: s.snapshot.source_ms,
      action,
      hits,
      selected,
      scroll,
    };
    self.clear_skim(cx);
    self.close_source_menu(cx);
    self.project_tabs.close();
    self
      .source_viewer
      .as_mut()
      .expect("loaded source")
      .match_menu = Some(menu);
    cx.notify();
    Ok(())
  }

  pub(in crate::review::source_viewer) fn dismiss_match_menu(&mut self, cx: &mut Context<Self>) {
    if self
      .source_viewer
      .as_mut()
      .and_then(|s| s.match_menu.take())
      .is_some()
    {
      cx.notify();
    }
  }

  pub(in crate::review) fn check_match_menu(&mut self, window: &Window, cx: &mut Context<Self>) {
    if self.match_menu().is_some_and(|menu| {
      !menu.current(self)
        || self.require_sequence_seek().is_err()
        || self.clock.editing(window)
        || !self.source_menu_state().is_null()
        || self.project_tabs.menu_open()
        || !self.offscreen && !window.is_window_active()
    }) {
      self.dismiss_match_menu(cx);
    }
  }

  fn choose_match_row(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
    let Some(menu) = self.match_menu().filter(|m| m.current(self)) else {
      self.dismiss_match_menu(cx);
      return;
    };
    let Some(hit) = menu.hits.get(index) else {
      return;
    };
    let target = Target {
      shot_id: Some(hit.shot_id.clone()),
      source_ms: Some(menu.source_ms),
      ..Default::default()
    };
    self.choose_source_match(menu.action, target, window, cx);
  }

  pub(in crate::review) fn match_menu_key(
    &mut self,
    event: &gpui::KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> bool {
    let Some(menu) = self
      .source_viewer
      .as_mut()
      .and_then(|s| s.match_menu.as_mut())
    else {
      return false;
    };
    let count = menu.hits.len();
    let row = menu.selected;
    let key = &event.keystroke;
    match key.key.as_str() {
      "home" | "end" | "up" | "down" | "tab" => {
        menu.selected = match key.key.as_str() {
          "home" => 0,
          "end" => count - 1,
          "up" => (row + count - 1) % count,
          "tab" if key.modifiers.shift => (row + count - 1) % count,
          _ => (row + 1) % count,
        };
        menu
          .scroll
          .scroll_to_item(menu.selected, ScrollStrategy::Nearest);
        cx.notify();
      }
      "enter" if !event.is_held => self.choose_match_row(row, window, cx),
      _ => self.dismiss_match_menu(cx),
    }
    true
  }

  fn source_choice(&self, index: usize, entity: &Entity<Review>) -> Option<Stateful<Div>> {
    let s = self.source_viewer.as_ref()?;
    let menu = s.match_menu.as_ref()?;
    let hit = menu.hits.get(index)?;
    let number = format!("{:02}", hit.shot);
    let name = format!("{number}   {}", hit.shot_id);
    let current = self.current_row() == Some(hit.shot - 1);
    let mark = menu.action == MatchAction::Mark;
    let selected = menu.selected == index;
    let range = hit.marked_range(s);
    let label = if mark {
      format!("Mark {name} in Source")
    } else {
      format!("Match {name} in Timeline")
    };
    let tip = format!(
      "{label}\n{} – {}    ·    {}",
      format_time(range.start),
      format_time(range.end),
      playhead::format(hit.tape_ms)
    );
    let weak = entity.downgrade();
    let choice = div()
      .id(("match-choice", index))
      .role(gpui::Role::Button)
      .aria_label(label)
      .tooltip(hint(tip))
      .cursor_pointer()
      .relative()
      .w_full()
      .h(px(34.))
      .px_2()
      .rounded(px(3.))
      .flex()
      .items_center()
      .gap_2()
      .when(selected, |d| d.bg(rgb(SELECTED)))
      .hover(|d| d.bg(rgb(0x31595b)))
      .child(
        timecode(number)
          .text_size(px(11.))
          .text_color(rgb(if current { ACCENT } else { MUTED })),
      )
      .child(
        div()
          .flex_1()
          .min_w(px(0.))
          .truncate()
          .child(hit.shot_id.clone()),
      )
      .child(
        timecode(if mark {
          format!("{} – {}", format_time(range.start), format_time(range.end))
        } else {
          playhead::format(hit.tape_ms)
        })
        .text_size(px(11.))
        .text_color(rgb(if mark { SOURCE } else { ACCENT })),
      )
      .child(
        if mark {
          Icon::MarkRange
        } else {
          Icon::MatchTimeline
        }
        .glyph(if selected { ACCENT } else { MUTED })
        .size(px(15.)),
      )
      .on_click(move |_, w, cx| {
        let _ = weak.update(cx, |v, cx| v.choose_match_row(index, w, cx));
      });
    #[cfg(feature = "visual-tests")]
    let choice = choice.when(self.offscreen && selected, |d| {
      d.child(self.measure_monitor("source-match-choice"))
    });
    Some(choice)
  }

  pub(in crate::review) fn match_menu_overlay(
    &self,
    window: &Window,
    cx: &Context<Self>,
  ) -> Option<Div> {
    let s = self.source_viewer.as_ref()?;
    let menu = s.match_menu.as_ref()?;
    let count = menu.hits.len();
    let entity = cx.entity();
    let list = uniform_list("source-matches", count, move |range, _, cx| {
      let v = entity.read(cx);
      range
        .filter_map(|index| v.source_choice(index, &entity))
        .collect()
    })
    .track_scroll(&menu.scroll)
    .flex_1()
    .min_h(px(0.));
    let at = s.match_anchor.get();
    let width = px(if menu.action == MatchAction::Mark {
      350.
    } else {
      305.
    });
    let height = px(34. * count.min(7) as f32 + 40.);
    let screen = window.viewport_size();
    let title = if menu.action == MatchAction::Mark {
      "Mark in Source"
    } else {
      "Match in Timeline"
    };
    let panel = div()
      .id("source-match-menu")
      .absolute()
      .occlude()
      .left(
        (at.x + px(12.) - width)
          .min(screen.width - width - px(4.))
          .max(px(4.)),
      )
      .top(
        (at.y + px(3.))
          .min(screen.height - height - px(4.))
          .max(px(4.)),
      )
      .w(width)
      .h(height)
      .p_1()
      .bg(rgb(RAISED))
      .border_1()
      .border_color(rgb(BORDER))
      .rounded(px(5.))
      .shadow_md()
      .flex()
      .flex_col()
      .child(
        div()
          .flex_none()
          .h(px(28.))
          .px_2()
          .flex()
          .items_center()
          .justify_between()
          .border_b_1()
          .border_color(rgb(BORDER))
          .text_size(px(11.))
          .text_color(rgb(MUTED))
          .child(format!("{title}   ·   {count}"))
          .child(
            timecode(format_time(menu.source_ms))
              .text_size(px(11.))
              .text_color(rgb(SOURCE)),
          ),
      )
      .child(list)
      .when(count > 7, |d| {
        d.child(workspace::scroll_indicator(
          &menu.scroll.0.borrow().base_handle,
        ))
      });
    let dismiss = div()
      .id("dismiss-source-matches")
      .absolute()
      .inset_0()
      .occlude()
      .on_any_mouse_down(cx.listener(|v, _, _, cx| {
        cx.stop_propagation();
        v.dismiss_match_menu(cx);
      }));
    Some(div().absolute().inset_0().child(dismiss).child(panel))
  }
}
