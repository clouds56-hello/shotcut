//! The top strip and the timeline menu share the same order. Highlighting
//! an entry never opens the sequence or moves the playhead.
use super::*;
use crate::render::View;
use gpui::{ScrollHandle, fill, linear_color_stop, linear_gradient, point, rgba, size};
use std::cell::Cell;

const ROW_HEIGHT: f32 = 40.;
const MAX_ROWS: usize = 8;

#[derive(Default)]
pub(in crate::review) struct TabStrip {
  strip: ScrollHandle,
  followed: Cell<Option<(usize, Pixels)>>,
  menu: Option<Menu>,
}

struct Menu {
  row: usize,
  scroll: UniformListScrollHandle,
}

impl TabStrip {
  fn follow(&self, current: Option<usize>, width: Pixels) {
    let focus = current.map(|index| (index, width));
    // Manual horizontal scrolling must remain possible during playback.
    if self.followed.replace(focus) != focus
      && let Some(index) = current
    {
      self.strip.scroll_to_item(index);
    }
  }

  // Read the final offset during paint, including wheel input since the last render.
  fn overflow_shadows(&self, active: Option<usize>) -> impl IntoElement {
    let strip = self.strip.clone();
    canvas(
      |_, _, _| {},
      move |area, (), window, _| {
        let offset = strip.offset().x;
        let selected = active.and_then(|i| strip.bounds_for_item(i));
        let fade = px(16.);
        let paint = |x, angle| {
          fill(
            Bounds::new(point(x, area.top()), size(fade, area.size.height)),
            linear_gradient(
              angle,
              linear_color_stop(rgb(BASE), 0.),
              linear_color_stop(rgba(BASE << 8), 1.),
            ),
          )
        };
        if offset < -px(0.5)
          && !selected.is_some_and(|b| {
            let x = b.left() + offset;
            x >= area.left() && x < area.left() + fade
          })
        {
          window.paint_quad(paint(area.left(), 90.));
        }
        if strip.max_offset().x + offset > px(0.5)
          && !selected.is_some_and(|b| {
            let x = b.right() + offset;
            x <= area.right() && x > area.right() - fade
          })
        {
          window.paint_quad(paint(area.right() - fade, 270.));
        }
      },
    )
    .absolute()
    .inset_0()
    .size_full()
  }

  pub(in crate::review) fn menu_open(&self) -> bool {
    self.menu.is_some()
  }

  pub(in crate::review) fn close(&mut self) {
    self.menu = None;
  }

  fn visible(&self, index: usize) -> bool {
    let area = self.strip.bounds();
    let offset = self.strip.offset().x;
    self.strip.bounds_for_item(index).is_some_and(|b| {
      b.left() + offset >= area.left() - px(0.5) && b.right() + offset <= area.right() + px(0.5)
    })
  }
}

impl Review {
  pub(super) fn active_sequence_index(&self) -> Option<usize> {
    let id = self.tape.sequence_id.as_ref()?;
    self
      .project
      .as_ref()?
      .sequences
      .iter()
      .position(|s| s.sequence_id == *id)
  }

  pub(super) fn sequence_strip(
    &self,
    sequences: &[Sequence],
    compact: bool,
    active: Option<usize>,
    cx: &Context<Self>,
  ) -> Div {
    let row = div()
      .id("project-sequences")
      .size_full()
      .flex()
      .items_center()
      .gap(px(2.))
      .overflow_x_scroll()
      .track_scroll(&self.project_tabs.strip)
      .children(sequences.iter().enumerate().map(|(i, sequence)| {
        let selected = active == Some(i);
        let dirty = self.has_draft(&sequence.sequence_id);
        let short = compact && !selected;
        let tip = self.sequence_tab_tip(sequence, dirty);
        let tab = tab_button(("sequence", i), sequence.name.clone(), selected)
          .flex_none()
          .h(px(37.))
          .min_w(px(36.))
          .when(short, |item| item.px_1())
          .max_w(px(if short {
            82.
          } else if compact {
            145.
          } else {
            176.
          }))
          .when(dirty, |tab| tab.child(unsaved_dot().ml_1()))
          .role(gpui::Role::Button)
          .aria_label(sequence.name.clone())
          .aria_description(tip.clone())
          .tooltip(hint(tip))
          .on_click(cx.listener(move |v, event: &gpui::ClickEvent, w, cx| {
            v.select_sequence_tab(i, event.modifiers().alt, w, cx);
          }));
        #[cfg(feature = "visual-tests")]
        let tab = tab.when(self.offscreen && i == 1, |t| {
          t.relative()
            .child(self.measure_monitor("sequence-tab-second"))
        });
        tab
      }));
    // The History label, comparison and version controls can resize the
    // strip without resizing the window. Measure the actual viewport just
    // before GPUI resolves the row's scroll offset for this frame.
    let entity = cx.entity();
    let follow = canvas(
      move |bounds, _, cx| {
        entity
          .read(cx)
          .project_tabs
          .follow(active, bounds.size.width)
      },
      |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
    .size_full();
    div()
      .relative()
      .flex_1()
      .min_w(px(0.))
      .h(px(37.))
      .child(follow)
      .child(row)
      .child(self.project_tabs.overflow_shadows(active))
  }

  fn sequence_tab_tip(&self, s: &Sequence, dirty: bool) -> String {
    let mut label = s.name.clone();
    if s.sequence_id != s.name {
      label.push_str(&format!("  ·  {}", s.sequence_id));
    }
    if dirty {
      label.push_str("  ·  Unsaved changes");
    }
    if let Some(saved) = self.tab_bookmark(&s.sequence_id) {
      label.push_str(&format!(
        "  ·  {}  ·  {}",
        playhead::format(saved.position),
        studio::monitor_label(saved.monitor)
      ));
    }
    if self.can_compare_sequence(&s.sequence_id) {
      label.push_str("\nCompare at the current playhead    ⌥Click");
    }
    label
  }

  pub(in crate::review) fn sequence_tab_state(&self) -> Value {
    let Some(project) = &self.project else {
      return Value::Null;
    };
    let tabs = &self.project_tabs;
    let visible: Vec<_> = project
      .sequences
      .iter()
      .enumerate()
      .filter(|(i, _)| tabs.visible(*i))
      .map(|(_, s)| &s.sequence_id)
      .collect();
    let highlighted = tabs
      .menu
      .as_ref()
      .and_then(|m| project.sequences.get(m.row));
    json!({"visible":visible, "menu":highlighted.map(|s|&s.sequence_id)})
  }

  pub(in crate::review) fn adjacent_sequence(&self, back: bool) -> Result<String, String> {
    let sequences = &self
      .project
      .as_ref()
      .ok_or("Open a project first.")?
      .sequences;
    let n = sequences.len();
    if n == 0 {
      return Err("The project has no timelines.".into());
    }
    let index = match (self.active_sequence_index(), back) {
      (Some(i), true) => (i + n - 1) % n,
      (Some(i), false) => (i + 1) % n,
      (None, true) => n - 1,
      (None, false) => 0,
    };
    Ok(sequences[index].sequence_id.clone())
  }

  pub(super) fn set_sequence_menu(
    &mut self,
    open: bool,
    id: Option<&str>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if open {
      let project = self.project.as_ref().ok_or("Open a project first.")?;
      if project.sequences.len() < 2 || self.clock.editing(window) || self.panel_drag.is_some() {
        return Err("Finish the current interaction in a project with multiple timelines.".into());
      }
      self.can_navigate_project()?;
      let row = if let Some(id) = id {
        project
          .sequences
          .iter()
          .position(|s| s.sequence_id == id)
          .ok_or("Unknown project sequence.")?
      } else {
        self.active_sequence_index().unwrap_or_default()
      };
      self.clear_skim(cx);
      self.close_source_menu(cx);
      self.files.sort_open = false;
      let scroll = UniformListScrollHandle::new();
      scroll.scroll_to_item_strict(row, ScrollStrategy::Center);
      self.project_tabs.menu = Some(Menu { row, scroll });
    } else {
      if id.is_some() {
        return Err("Supply a timeline only when opening the menu.".into());
      }
      self.project_tabs.close();
    }
    self.focus_player(window, cx);
    cx.notify();
    Ok(())
  }

  pub(in crate::review) fn check_sequence_menu(&mut self, window: &Window) {
    if self.project_tabs.menu.is_some()
      && (self.loading
        || self.notes.composing()
        || self.clock.editing(window)
        || !self.offscreen && !window.is_window_active())
    {
      self.project_tabs.close();
    }
  }

  fn select_sequence_tab(
    &mut self,
    row: usize,
    compare: bool,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    // An unavailable comparison must never silently switch timelines.
    if compare {
      if let Some(s) = self.project.as_ref().and_then(|p| p.sequences.get(row))
        && self.can_compare_sequence(&s.sequence_id)
      {
        self.compare_sequence_click(s.sequence_id.clone(), window, cx);
      }
      return;
    }
    self.project_tabs.close();
    if let Some(s) = self.project.as_ref().and_then(|p| p.sequences.get(row)) {
      self.project_tabs.strip.scroll_to_item(row);
      self.navigate_project(
        Action::Open {
          sequence_id: s.sequence_id.clone(),
          base: false,
          background: false,
        },
        window,
        cx,
      );
    }
    cx.notify();
  }

  pub(in crate::review) fn sequence_menu_key(
    &mut self,
    event: &gpui::KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> bool {
    let key = &event.keystroke;
    let m = &key.modifiers;
    let cycle = key.key == "tab" && m.control && !m.platform && !m.alt;
    let Some(project) = &self.project else {
      return false;
    };
    let count = project.sequences.len();
    let Some(menu) = &mut self.project_tabs.menu else {
      if !cycle
        || count < 2
        || self.notes.composing()
        || self.clock.editing(window)
        || self.files.composing(cx)
        || self.viewer.dragging()
        || self.jog.is_some()
        || self.preview_drag.is_some()
        || self.panel_drag.is_some()
        || self.dragged_mark().is_some()
        || !self.source_menu_state().is_null()
      {
        return false;
      }
      if !event.is_held {
        self.navigate_project(
          if m.shift {
            Action::Previous {}
          } else {
            Action::Next {}
          },
          window,
          cx,
        );
      }
      return true;
    };
    let row = menu.row;
    match key.key.as_str() {
      "up" | "down" | "home" | "end" | "tab" => {
        menu.row = match key.key.as_str() {
          "home" => 0,
          "end" => count - 1,
          "up" => (row + count - 1) % count,
          "tab" if m.shift => (row + count - 1) % count,
          _ => (row + 1) % count,
        };
        menu
          .scroll
          .scroll_to_item(menu.row, ScrollStrategy::Nearest);
        cx.notify();
      }
      "enter" if !event.is_held => self.select_sequence_tab(row, m.alt, window, cx),
      _ => {
        self.project_tabs.close();
        cx.notify();
      }
    }
    true
  }

  pub(super) fn sequence_menu_button(&self, cx: &Context<Self>) -> Stateful<Div> {
    let button = icon_button(
      "sequence-menu",
      Icon::Timelines,
      self.project_tabs.menu.is_some(),
      "Choose a timeline    Next ⌃Tab  ·  Previous ⌃⇧Tab\nCompare at the playhead    ⌥Click a tab or ⌥Return in the list",
    )
    .w(px(26.))
    .when_else(
      self.can_navigate_project().is_ok(),
      |b| {
        b.on_click(cx.listener(|v, _, w, cx| {
          let result = v.set_sequence_menu(v.project_tabs.menu.is_none(), None, w, cx);
          if let Err(e) = result {
            v.drafts.error = Some(e);
            cx.notify();
          }
        }))
      },
      |b| b.opacity(0.4).cursor_default(),
    );
    #[cfg(feature = "visual-tests")]
    let button = button.when(self.offscreen, |b| {
      b.child(self.measure_monitor("sequence-menu"))
    });
    button
  }

  fn sequence_choice(&self, index: usize, s: &Sequence, entity: &Entity<Self>) -> Div {
    let (shots, duration) = self.sequence_size(s);
    let bookmark = self.tab_bookmark(&s.sequence_id);
    let at = bookmark.map(|b| b.position.min(duration));
    let monitor = bookmark.unwrap_or_default().monitor;
    let active = self.tape.sequence_id.as_ref() == Some(&s.sequence_id);
    let highlighted = self
      .project_tabs
      .menu
      .as_ref()
      .is_some_and(|m| m.row == index);
    let dirty = self.has_draft(&s.sequence_id);
    let tip = self.sequence_tab_tip(s, dirty);
    let weak = entity.downgrade();
    let clocks = format!(
      "{}  /  {}",
      at.map(playhead::format).unwrap_or_else(|| "—".into()),
      playhead::format(duration)
    );
    let button = div()
      .id(("choose-sequence", index))
      .role(gpui::Role::Button)
      .aria_label(tip.clone())
      .tooltip(hint(tip))
      .relative()
      .flex_1()
      .min_w(px(0.))
      .h(px(ROW_HEIGHT))
      .rounded(px(3.))
      .px_2()
      .flex()
      .gap_2()
      .items_center()
      .cursor_pointer()
      .hover(|d| d.bg(rgb(0x315054)))
      .child(
        div()
          .flex_none()
          .w(px(16.))
          .when(active, |d| d.child(Icon::Check.glyph(ACCENT))),
      )
      .child(
        div()
          .min_w(px(0.))
          .flex_1()
          .flex()
          .flex_col()
          .child(
            div()
              .flex()
              .items_center()
              .gap_1()
              .child(
                div()
                  .min_w(px(0.))
                  .truncate()
                  .text_ellipsis_middle()
                  .text_color(rgb(if active { ACCENT } else { TEXT }))
                  .child(s.name.clone()),
              )
              .when(dirty, |d| d.child(unsaved_dot())),
          )
          .child(
            div()
              .text_size(px(10.))
              .text_color(rgb(MUTED))
              .child(if dirty {
                format!("{}  ·  Unsaved changes", shot_count_label(shots))
              } else {
                shot_count_label(shots)
              }),
          ),
      )
      .when(monitor != View::Program, |row| {
        let icon = if monitor.is_framing() {
          Icon::Crop
        } else {
          Icon::Original
        };
        row.child(icon.glyph(ACCENT).flex_none().size(px(16.)))
      })
      .child(
        div()
          .flex_none()
          .font_family("Menlo")
          .text_size(px(10.5))
          .text_color(rgb(if at.is_some() { TEXT } else { MUTED }))
          .child(clocks),
      )
      .on_click(move |event, w, cx| {
        let _ = weak.update(cx, |v, cx| {
          v.select_sequence_tab(index, event.modifiers().alt, w, cx)
        });
      });
    #[cfg(feature = "visual-tests")]
    let button = button.when(self.offscreen && highlighted, |b| {
      b.child(self.measure_monitor("sequence-choice"))
    });
    let action = div().flex_none().w(px(34.)).when(
      !active && self.can_compare_sequence(&s.sequence_id),
      |slot| {
        let id = s.sequence_id.clone();
        let weak = entity.downgrade();
        let compare = icon_button(
          ("compare-sequence", index),
          Icon::Compare,
          false,
          format!(
            "Compare {} with the active timeline at the playhead    ⌥Return",
            s.name
          ),
        )
        .relative()
        .on_click(move |_, w, cx| {
          let _ = weak.update(cx, |v, cx| v.compare_sequence_click(id.clone(), w, cx));
        });
        #[cfg(feature = "visual-tests")]
        let compare = compare.when(self.offscreen && highlighted, |b| {
          b.child(self.measure_monitor("sequence-compare"))
        });
        slot.child(compare)
      },
    );
    div()
      .flex()
      .items_center()
      .h(px(ROW_HEIGHT))
      .w_full()
      .rounded(px(3.))
      .when(highlighted, |d| d.bg(rgb(SELECTED)))
      .child(button)
      .child(action)
  }

  pub(in crate::review) fn sequence_menu_overlay(
    &self,
    window: &Window,
    cx: &Context<Self>,
  ) -> Option<Div> {
    let menu = self.project_tabs.menu.as_ref()?;
    let count = self.project.as_ref()?.sequences.len();
    let entity = cx.entity();
    let list = uniform_list("sequence-choices", count, move |range, _, cx| {
      let v = entity.read(cx);
      range
        .filter_map(|index| {
          Some(v.sequence_choice(index, v.project.as_ref()?.sequences.get(index)?, &entity))
        })
        .collect()
    })
    .track_scroll(&menu.scroll)
    .flex_1()
    .min_h(px(0.));
    let left = (self.project_tabs.strip.bounds().left() - px(30.))
      .clamp(px(6.), window.viewport_size().width - px(414.));
    let panel = div()
      .id("timelines")
      .absolute()
      .occlude()
      .left(left)
      .top(px(37.))
      .w(px(408.))
      .h(px(ROW_HEIGHT * count.min(MAX_ROWS) as f32 + 42.))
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
          .h(px(30.))
          .px_2()
          .flex()
          .items_center()
          .justify_between()
          .border_b_1()
          .border_color(rgb(BORDER))
          .text_color(rgb(MUTED))
          .text_size(px(11.))
          .child(format!("Timelines   {count}"))
          .child(div().mr(px(34.)).child("Playhead   /   Duration")),
      )
      .child(list)
      .when(count > MAX_ROWS, |panel| {
        panel.child(workspace::scroll_indicator(
          &menu.scroll.0.borrow().base_handle,
        ))
      });
    let dismiss = div()
      .id("dismiss-sequence-menu")
      .absolute()
      .inset_0()
      .occlude()
      .on_any_mouse_down(cx.listener(|v, _, _, cx| {
        cx.stop_propagation();
        v.project_tabs.close();
        cx.notify();
      }));
    Some(div().absolute().inset_0().child(dismiss).child(panel))
  }
}
