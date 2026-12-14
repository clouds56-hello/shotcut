mod picks;
mod store;

use super::*;
use crate::decisions::Decision;
use store::Change;

// Volatile editing context belongs to the undo entry, never the sidecar.
#[derive(Clone, Copy, Default)]
struct Position {
  source_ms: u64,
  marker: Option<usize>,
  marks: marks::Marks,
}
pub(super) use store::{Step, Store};

impl Decision {
  const ALL: [Self; 3] = [Self::Pick, Self::Maybe, Self::Reject];

  pub(super) fn label(self) -> &'static str {
    match self {
      Self::Pick => "Pick",
      Self::Maybe => "Maybe",
      Self::Reject => "Reject",
    }
  }

  pub(super) fn color(self) -> u32 {
    match self {
      Self::Pick => 0x82d7a1,
      Self::Maybe => 0xeabe6d,
      Self::Reject => 0xf5867e,
    }
  }

  pub(super) fn badge(self) -> Stateful<Div> {
    let label = format!("{} flag", self.label());
    div()
      .id("clip-flag")
      .flex_none()
      .aria_label(label.clone())
      .tooltip(hint(label))
      .child(Icon::Flag(self).glyph(self.color()))
  }

  fn button(self, index: usize, active: bool) -> Stateful<Div> {
    let label = if active {
      format!("Clear {} flag    0", self.label())
    } else {
      let key = index + 1;
      let flag = self.label();
      format!("{flag}    {key}     ·     {flag} and advance    Shift {key}")
    };
    icon_button(("flag", index), Icon::Flag(self), active, label).when(active, |button| {
      button
        .bg(rgb(self.background()))
        .border_1()
        .border_color(rgb(self.color()))
    })
  }

  fn background(self) -> u32 {
    match self {
      Self::Pick => 0x244437,
      Self::Maybe => 0x493b25,
      Self::Reject => 0x4b2c2f,
    }
  }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Filter {
  #[default]
  Any,
  #[serde(alias = "clear")]
  New,
  #[serde(untagged)]
  Only(Decision),
}

impl Filter {
  pub(super) const ALL: [Self; 5] = [
    Self::Any,
    Self::New,
    Self::Only(Decision::Pick),
    Self::Only(Decision::Maybe),
    Self::Only(Decision::Reject),
  ];

  pub(super) fn label(self) -> &'static str {
    match self {
      Self::Any => "Any",
      Self::New => "New",
      Self::Only(decision) => decision.label(),
    }
  }

  pub(super) fn matches(self, store: &Store, index: usize) -> bool {
    match self {
      Self::Any => true,
      Self::New => !store.blocked(index) && store.get(index).is_none(),
      Self::Only(decision) => store.get(index) == Some(decision),
    }
  }
}

/// Counts after applying search, usage and quality, before applying the flag.
#[derive(Default, Clone, Copy, serde::Serialize)]
pub(super) struct Counts {
  any: usize,
  new: usize,
  pick: usize,
  maybe: usize,
  reject: usize,
}

impl Counts {
  fn bucket(&mut self, decision: Option<Decision>) -> &mut usize {
    match decision {
      None => &mut self.new,
      Some(Decision::Pick) => &mut self.pick,
      Some(Decision::Maybe) => &mut self.maybe,
      Some(Decision::Reject) => &mut self.reject,
    }
  }

  pub fn include(&mut self, store: &Store, index: usize) {
    self.any += 1;
    if !store.blocked(index) {
      *self.bucket(store.get(index)) += 1;
    }
  }

  fn reflag(&mut self, before: Option<Decision>, after: Option<Decision>) {
    *self.bucket(before) -= 1;
    *self.bucket(after) += 1;
  }

  pub(super) fn count(self, filter: Filter) -> usize {
    match filter {
      Filter::Any => self.any,
      Filter::New => self.new,
      Filter::Only(Decision::Pick) => self.pick,
      Filter::Only(Decision::Maybe) => self.maybe,
      Filter::Only(Decision::Reject) => self.reject,
    }
  }
}

// macOS can send shifted digits as punctuation (including fullwidth
// punctuation on CJK layouts) with no Shift modifier.
pub(super) fn shortcut(key: &str, shift: bool) -> Option<(Option<Decision>, bool)> {
  let decision = match key {
    "0" | ")" | "\u{ff09}" => None,
    "1" | "!" | "\u{ff01}" => Some(Decision::Pick),
    "2" | "@" | "\u{ff20}" => Some(Decision::Maybe),
    "3" | "#" | "\u{ff03}" => Some(Decision::Reject),
    _ => return None,
  };
  Some((decision, shift || !matches!(key, "0" | "1" | "2" | "3")))
}

pub(super) fn nearest(visible: &[usize], index: usize) -> Option<usize> {
  let row = visible.partition_point(|&value| value < index);
  visible.get(row).or_else(|| visible.last()).copied()
}

impl Review {
  pub(super) fn history_controls(&self, cx: &Context<Self>) -> Div {
    let actions = [
      (Step::Undo, "undo-flag", Icon::Undo, "Undo flag    ⌘Z"),
      (Step::Redo, "redo-flag", Icon::Redo, "Redo flag    ⇧⌘Z"),
    ];
    div()
      .flex()
      .gap_1()
      .flex_none()
      .children(actions.into_iter().map(|(step, id, icon, tip)| {
        let enabled = !self.loading && self.flags.next(step).is_some();
        icon_button(id, icon, false, tip).when_else(
          enabled,
          |item| {
            item
              .on_click(cx.listener(move |view, _, window, cx| view.revisit_flag(step, window, cx)))
          },
          |item| item.opacity(0.45).cursor_default(),
        )
      }))
  }

  pub(super) fn can_revisit_flag(&self, step: Step) -> bool {
    self.flags.next(step).is_some()
  }

  pub(super) fn revisit_flag(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
    if self.loading || self.scrub.is_some() || self.tape.dragging() {
      return;
    }
    let Some((change, position)) = self.flags.revisit(&self.library.clips, step) else {
      cx.notify();
      return;
    };
    self.clear_skim(cx);
    self.focus_player(window, cx);
    // Restore the affected row when the current filters permit it, even when
    // the previous flag left the pool empty.
    let previous = self.selected;
    self.filter_near(cx, false, Some(change.index));
    if self.selected == Some(change.index) && self.selected != previous {
      self.marks = position.marks;
      if let Some(point) = position.marker {
        self.set_point(Some(point), window, cx);
      }
      if matches!(self.media, MediaState::Loading) {
        self.tape.restore_paused(position.source_ms);
      }
    }
  }

  pub(super) fn set_flag_filter(
    &mut self,
    filter: Filter,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    self.focus_player(window, cx);
    self.flag_filter = filter;
    self.filter(cx, false);
  }

  pub(super) fn flag_filter_bar(&self, cx: &mut Context<Self>) -> Div {
    div()
      .flex()
      .gap(px(2.))
      .items_center()
      .child(div().flex_1().text_color(rgb(MUTED)).child("Flags"))
      .children(Filter::ALL.into_iter().enumerate().map(|(i, filter)| {
        let active = self.flag_filter == filter;
        let count = self.flag_counts.count(filter);
        let id = ("flag-filter", i);
        let description = match filter {
          Filter::Any => format!("Show all flags ({count})"),
          Filter::New => format!("Show unflagged clips ({count})"),
          Filter::Only(flag) => format!("Filter by {} ({count})", flag.label()),
        };
        let display = if count > 999 {
          "999+".into()
        } else {
          count.to_string()
        };
        let control = match filter {
          Filter::Only(flag) => icon_button(id, Icon::Flag(flag), active, description)
            .w(px(41.))
            .gap(px(if count > 999 { 0. } else { 2. }))
            .text_size(px(if count > 999 { 9. } else { 11. }))
            .when_else(
              active,
              |b| {
                b.bg(rgb(flag.background()))
                  .border_1()
                  .border_color(rgb(flag.color()))
              },
              |b| b.text_color(rgb(MUTED)),
            )
            .child(display),
          Filter::Any | Filter::New => {
            let (value, width) = if filter == Filter::New {
              (format!("New {display}"), 54.)
            } else {
              ("Any".to_string(), 37.)
            };
            button(id, value, active)
              .role(gpui::Role::Button)
              .aria_label(description.clone())
              .tooltip(hint(description))
              .text_size(px(11.))
              .w(px(width))
              .px_0()
          }
        };
        control
          .flex_none()
          .h(px(23.))
          .on_click(cx.listener(move |view, _, window, cx| {
            view.set_flag_filter(filter, window, cx);
          }))
      }))
  }

  pub(super) fn flag_controls(&self, cx: &Context<Self>) -> Div {
    let current = self.selected.and_then(|index| self.flags.get(index));
    let disabled = self.loading || self.selected.is_none_or(|index| self.flags.blocked(index));
    div()
      .flex()
      .flex_none()
      .gap(px(4.))
      .items_center()
      .when(self.flags.saving(), |bar| {
        bar.child(div().text_color(rgb(MUTED)).child("Saving…"))
      })
      .children(Decision::ALL.into_iter().enumerate().map(|(i, flag)| {
        let active = current == Some(flag);
        flag.button(i, active).when_else(
          disabled,
          |button| button.opacity(0.4).cursor_default(),
          |button| {
            button.on_click(cx.listener(move |view, _, window, cx| {
              view.flag_current((!active).then_some(flag), false, window, cx);
            }))
          },
        )
      }))
  }

  pub(super) fn flag_current(
    &mut self,
    after: Option<Decision>,
    advance: bool,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.loading || self.scrub.is_some() || self.tape.dragging() {
      return;
    }
    let Some(index) = self.selected else { return };
    if self.flags.blocked(index) {
      return;
    }
    self.clear_skim(cx);
    self.focus_player(window, cx);
    let before = self.flags.get(index);
    if before != after {
      let change = Change {
        index,
        before,
        after,
      };
      let clip = &self.library.clips[index];
      let position = Position {
        source_ms: self.review_position(clip),
        marker: self.point_index,
        marks: self.marks,
      };
      if !self.flags.apply(clip, change, position) {
        self.filter_near(cx, false, Some(index));
        return;
      }
      self.flag_counts.reflag(before, after);
    }
    if !self.flag_filter.matches(&self.flags, index) {
      // The new occupant of this row is already the next result.
      self.filter_near(cx, false, Some(index));
    } else if advance {
      self.move_selection(1, cx);
    }
    cx.notify();
  }

  pub(super) fn poll_flags(&mut self, cx: &mut Context<Self>) {
    if self.flags.picks.expire_feedback() {
      cx.notify();
    }
    if !self.flags.saving() {
      return;
    }
    let failed = self.flags.poll();
    if !failed.is_empty() {
      self.flag_filter = Filter::Any;
      self.filter_near(cx, false, self.selected);
    }
    if !failed.is_empty() || !self.flags.saving() {
      cx.notify();
    }
  }

  pub(super) fn flag_error(&self) -> Option<String> {
    let (index, reason) = self.flags.error()?;
    let clip = self.library.clips.get(index)?;
    Some(format!(
      "Flag unavailable for {} at {}. {}   Refresh to reload.",
      clip.source_file,
      format_time(clip.start_ms),
      reason
    ))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn flag_icons_build_with_and_without_a_selection() {
    // GPUI rejects duplicate hover or tooltip registrations during construction.
    for (index, flag) in Decision::ALL.into_iter().enumerate() {
      for active in [false, true] {
        let _button = flag.button(index, active);
      }
    }
  }

  #[test]
  fn selection_advances_in_filter_order_and_stays_at_the_last_result() {
    assert_eq!(nearest(&[1, 9], 4), Some(9));
    assert_eq!(nearest(&[1, 4], 9), Some(4));
    assert_eq!(nearest(&[1, 4, 9], 4), Some(4));
    assert_eq!(nearest(&[], 9), None);
  }

  #[test]
  fn shifted_keys_work_with_or_without_layout_translation() {
    for (key, shifted) in [("0", ")"), ("1", "!"), ("2", "@"), ("3", "#")] {
      let (decision, advance) = shortcut(key, false).unwrap();
      assert!(!advance);
      assert_eq!(shortcut(key, true), Some((decision, true)));
      assert_eq!(shortcut(shifted, false), Some((decision, true)));
      let fullwidth = char::from_u32(shifted.as_bytes()[0] as u32 + 0xfee0).unwrap();
      assert_eq!(
        shortcut(&fullwidth.to_string(), false),
        Some((decision, true))
      );
    }
    assert_eq!(shortcut("4", false), None);
  }
}
