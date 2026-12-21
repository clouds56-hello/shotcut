//! One working project, with a persistent tab for each sequence. Only
//! the inspected, deleted sequence comes from the earlier revision.
use super::*;
use gpui::ScrollHandle;
use std::{cell::Cell, collections::BTreeMap};

#[derive(Default)]
pub struct TabStrip {
  strip: ScrollHandle,
  followed: Cell<Option<(usize, Pixels)>>,
  menu: ScrollHandle,
}

impl TabStrip {
  fn follow(&self, active: Option<usize>, width: Pixels) {
    let next = active.map(|index| (index, width));
    if self.followed.replace(next) != next
      && let Some(index) = active
    {
      self.strip.scroll_to_item(index);
    }
  }
}

pub(super) fn frame_rate(step: Time) -> String {
  let rate = 1. / step.as_seconds();
  if rate.fract().abs() < 0.001 {
    format!("{rate:.0}")
  } else if step == Time::new(1001, 24000).unwrap() {
    format!("{rate:.3}")
  } else {
    format!("{rate:.2}")
  }
}

pub(super) fn format_label(sequence: &review_core::Sequence) -> String {
  let fps = frame_rate(sequence.frame_duration);
  format!(
    "{} × {}   /   {fps} fps",
    sequence.size.width, sequence.size.height
  )
}

struct Tab<'a> {
  id: &'a Id,
  name: &'a str,
  duplicate: bool,
  archived: bool,
  active: bool,
  shots: usize,
  format: String,
}

impl Tab<'_> {
  fn tip(&self, inspecting: bool) -> String {
    let label = if self.name == self.id.as_str() {
      self.name.to_owned()
    } else {
      format!("{} · {}", self.name, self.id)
    };
    let label = if inspecting && self.active {
      format!("Return to {label}")
    } else {
      label
    };
    let state = if self.archived { " · Only in A" } else { "" };
    format!(
      "{label}    {} · {}{state}    Switch tabs    ⌃Tab / ⌃⇧Tab",
      count_label(self.shots, "shot"),
      self.format
    )
  }
  fn action(&self) -> Action {
    if self.active {
      Action::SelectSource {
        id: None,
        at: None,
        layer: None,
      }
    } else {
      Action::SelectSequence {
        id: self.id.clone(),
      }
    }
  }
}

impl Review {
  pub(super) fn cycle_sequence(&self, reverse: bool) -> Option<Action> {
    let sequences = &self.library.sequences;
    let n = sequences.len();
    if n == 0 || n == 1 && !self.model.reference_only() {
      return None;
    }
    let current = sequences
      .iter()
      .position(|id| Some(id) == self.model.sequence.as_ref());
    let index = if reverse {
      (current.unwrap_or(0) + n - 1) % n
    } else {
      current.map_or(0, |i| (i + 1) % n)
    };
    Some(Action::SelectSequence {
      id: sequences[index].clone(),
    })
  }

  fn tabs(&self) -> Vec<Tab<'_>> {
    let m = &self.model;
    let archived = m.sequence.as_ref().filter(|_| m.reference_only());
    let mut names = BTreeMap::new();
    let mut tabs = archived
      .into_iter()
      .chain(&self.library.sequences)
      .filter_map(|id| {
        let earlier = Some(id) == archived;
        let project = if earlier {
          m.sequence_project()
        } else {
          &m.project
        };
        let entry = project.get(id).ok()?;
        let Object::Sequence(sequence) = &entry.object else {
          return None;
        };
        let name = entry.name.as_str();
        *names.entry(name).or_insert(0) += 1;
        Some(Tab {
          id,
          name,
          duplicate: false,
          archived: earlier,
          active: Some(id) == m.sequence.as_ref(),
          shots: sequence.shots.len(),
          format: format_label(sequence),
        })
      })
      .collect::<Vec<_>>();
    for tab in &mut tabs {
      tab.duplicate = names[tab.name] > 1;
    }
    tabs
  }

  pub(super) fn sequence_strip(&self, width: f32, cx: &mut Context<Self>) -> Div {
    let tabs = self.tabs();
    if tabs.is_empty() {
      return row()
        .flex_1()
        .gap_2()
        .child(Icon::Shot.draw(DIM, 16.))
        .child(txt("No sequence", SOFT, 13.));
    }
    let active = tabs.iter().position(|tab| tab.active);
    let many = tabs.len() > 4;
    let small = width < 1030.;
    let mut strip = row()
      .id("sequence-tabs")
      .role(gpui::Role::TabList)
      .aria_label("Sequences")
      .size_full()
      .gap(px(2.))
      .overflow_x_scroll()
      .track_scroll(&self.tab_strip.strip);
    for tab in &tabs {
      let selected = tab.active;
      let action = tab.action();
      let accent = if tab.archived { BLUE } else { MINT };
      let sub = if tab.archived {
        "Only in A".into()
      } else if tab.duplicate {
        tab.id.to_string()
      } else {
        count_label(tab.shots, "shot")
      };
      let inspecting = self.model.source.is_some();
      let control = clickable(
        SharedString::from(format!("sequence-tab-{}", tab.id)),
        tab.tip(inspecting),
      )
      .role(gpui::Role::Tab)
      .aria_selected(selected)
      .flex_col()
      .justify_center()
      .size_full()
      .px(px(6.))
      .border_b_2()
      .border_color(rgb(if selected { accent } else { HEADER }))
      .when(selected, |b| b.bg(rgb(RAISED)))
      .hover(|b| b.bg(rgb(HOVER)))
      .child(
        strong(
          tab.name.to_owned(),
          if selected { TEXT } else { SOFT },
          if small { 12. } else { 13. },
        )
        .line_height(px(18.))
        .max_w_full(),
      )
      .child(
        row()
          .gap(px(3.))
          .when(selected && inspecting, |r| {
            r.child(Icon::Back.draw(accent, 11.))
          })
          .child(txt(sub, if selected { accent } else { DIM }, 11.).line_height(px(15.))),
      )
      .on_click(cx.listener(move |v, _, w, c| {
        if !selected || v.model.source.is_some() {
          v.apply(action.clone(), w, c);
        }
      }));
      strip = strip.child(
        self.trace_control(
          format!("sequence-{}", tab.id),
          div()
            .h_full()
            .flex_1()
            .min_w(px(if many {
              104.
            } else if small {
              60.
            } else {
              76.
            }))
            .max_w(px(if tabs.len() == 1 { 240. } else { 152. }))
            .child(control),
        ),
      );
    }
    // Measure the actual space left by the library and revision controls.
    // Playback and ordinary document updates must respect horizontal scrolling.
    let entity = cx.entity();
    let follow = canvas(
      move |bounds, _, cx| {
        entity.read(cx).tab_strip.follow(active, bounds.size.width);
      },
      |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
    .size_full();
    let viewport = div()
      .relative()
      .h_full()
      .flex_1()
      .min_w_0()
      .child(follow)
      .child(strip);
    row()
      .flex_1()
      .h_full()
      .gap(px(4.))
      .child(viewport)
      .when(many, |r| {
        let menu = icons::menu_trigger("sequences", "All sequences", self.sequence_menu)
          .size(px(26.))
          .justify_center()
          .rounded(px(5.))
          .hover(|h| h.bg(rgb(HOVER)))
          .child(Icon::Down.draw(SOFT, 15.))
          .on_click(cx.listener(move |v, _, _, c| {
            v.sequence_menu = true;
            if let Some(index) = active {
              v.tab_strip.menu.scroll_to_item(index);
            }
            c.notify();
          }));
        r.child(self.trace_control("all-sequences", div().flex_none().child(menu)))
      })
  }

  pub(super) fn sequences(&self, cx: &mut Context<Self>) -> Div {
    let tabs = self.tabs();
    let right = self.tab_strip.strip.bounds().right() + px(30.);
    let mut list = column()
      .id("sequence-choices")
      .overflow_y_scroll()
      .track_scroll(&self.tab_strip.menu)
      .max_h(px(332.))
      .w_full();
    for tab in &tabs {
      let action = tab.action();
      let selected = tab.active;
      let item = clickable(
        SharedString::from(format!("choose-sequence-{}", tab.id)),
        tab.tip(self.model.source.is_some()),
      )
      .size_full()
      .px_2()
      .gap_2()
      .rounded(px(4.))
      .when(tab.active, |r| r.bg(rgb(SELECTED)))
      .hover(|s| s.bg(rgb(HOVER)))
      .child(
        column()
          .flex_1()
          .child(strong(tab.name.to_owned(), TEXT, 12.))
          .child(txt(
            if tab.archived {
              format!("{} · Only in A", tab.id)
            } else {
              tab.id.to_string()
            },
            SOFT,
            11.,
          )),
      )
      .when(tab.active, |b| b.child(Icon::Check.draw(MINT, 15.)))
      .on_click(cx.listener(move |v, _, w, c| {
        v.sequence_menu = false;
        if !selected || v.model.source.is_some() {
          v.apply(action.clone(), w, c);
        } else {
          c.notify();
        }
      }));
      list = list.child(self.trace_control(
        format!("choose-sequence-{}", tab.id),
        div().w_full().h(px(41.)).flex_none().child(item),
      ));
    }
    let panel = column()
      .absolute()
      .top(px(47.))
      .left((right - px(268.)).max(px(8.)))
      .w(px(268.))
      .p_1()
      .bg(rgb(RAISED))
      .border_1()
      .border_color(rgb(EDGE))
      .rounded(px(8.))
      .shadow_lg()
      .occlude()
      .child(list);
    div()
      .absolute()
      .inset_0()
      .child(div().absolute().inset_0().occlude().on_mouse_down(
        MouseButton::Left,
        cx.listener(|v, _, _, c| {
          v.sequence_menu = false;
          c.stop_propagation();
          c.notify();
        }),
      ))
      .child(panel)
  }
}
