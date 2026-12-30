//! Native text fields. GPUI's platform input uses UTF-16, while shaping
//! uses byte offsets. Keyboard movement and deletion operate on graphemes.
mod layout;
use super::*;
use gpui::{
  ClipboardItem, ElementInputHandler, EntityInputHandler, EventEmitter, FocusHandle,
  MouseMoveEvent, Point, TextRun, UTF16Selection,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

pub enum Event {
  Change,
  Submit,
  Cancel,
  Blur,
}

#[derive(Default)]
struct Buffer {
  text: String,
  anchor: usize,
  caret: usize,
  marked: Option<Range<usize>>,
  multiline: bool,
  address: bool,
  refused: bool,
}

fn byte(text: &str, offset: usize) -> usize {
  let mut units = 0;
  for (i, ch) in text.char_indices() {
    if units >= offset {
      return i;
    }
    units += ch.len_utf16();
  }
  text.len()
}

impl Buffer {
  fn selection(&self) -> Range<usize> {
    self.anchor.min(self.caret)..self.anchor.max(self.caret)
  }

  fn to_units(&self, r: Range<usize>) -> Range<usize> {
    let at = |i| self.text[..i].encode_utf16().count();
    at(r.start)..at(r.end)
  }

  fn bytes(&self, r: Range<usize>) -> Range<usize> {
    byte(&self.text, r.start)..byte(&self.text, r.end.max(r.start))
  }

  fn select(&mut self, r: Range<usize>) {
    self.anchor = r.start;
    self.caret = r.end;
  }

  fn replace(
    &mut self,
    range: Option<Range<usize>>,
    text: &str,
    marked: bool,
    selection: Option<Range<usize>>,
  ) {
    let range = range
      .map(|r| self.bytes(r))
      .or(self.marked.take())
      .unwrap_or_else(|| self.selection());
    if self.address {
      self.refused =
        text.chars().any(char::is_control) || self.text.len() - range.len() + text.len() > 4096;
      if self.refused {
        return;
      }
    }
    let mut insertion: String = text
      .chars()
      .take(8193)
      .map(|ch| {
        if self.multiline && matches!(ch, '\n' | '\r') {
          ch
        } else if ch.is_control() {
          ' '
        } else {
          ch
        }
      })
      .collect();
    if self.multiline {
      insertion = insertion.replace("\r\n", "\n").replace('\r', "\n");
      self.refused = self.text.chars().count() - self.text[range.clone()].chars().count()
        + insertion.chars().count()
        > 8192;
      if self.refused {
        return;
      }
    } else {
      let capacity = (4096usize).saturating_sub(self.text.len() - range.len());
      insertion.truncate(insertion.floor_char_boundary(capacity.min(insertion.len())));
    }
    let start = range.start;
    let end = start + insertion.len();
    self.text.replace_range(range, &insertion);
    self.marked = (marked && start != end).then_some(start..end);
    let selected = selection
      .map(|r| start + byte(&insertion, r.start)..start + byte(&insertion, r.end.max(r.start)))
      .unwrap_or(end..end);
    self.select(selected);
  }

  fn move_to(&mut self, forward: bool, extend: bool, edge: bool, word: bool) {
    let selection = self.selection();
    self.caret = if edge {
      if forward { self.text.len() } else { 0 }
    } else if !extend && !word && !selection.is_empty() {
      if forward {
        selection.end
      } else {
        selection.start
      }
    } else if word && forward {
      self
        .text
        .unicode_word_indices()
        .map(|(i, s)| i + s.len())
        .find(|i| *i > self.caret)
        .unwrap_or(self.text.len())
    } else if word {
      self
        .text
        .unicode_word_indices()
        .rev()
        .find(|(i, _)| *i < self.caret)
        .map_or(0, |(i, _)| i)
    } else if forward {
      self
        .text
        .grapheme_indices(true)
        .find(|(i, _)| *i > self.caret)
        .map_or(self.text.len(), |(i, _)| i)
    } else {
      self
        .text
        .grapheme_indices(true)
        .rev()
        .find(|(i, _)| *i < self.caret)
        .map_or(0, |(i, _)| i)
    };
    if !extend {
      self.anchor = self.caret;
    }
  }
}

pub struct Field {
  pub focus: FocusHandle,
  placeholder: &'static str,
  value: Buffer,
  layout: Option<layout::Layout>,
  reveal: bool,
  preferred_x: Option<Pixels>,
  scroll: Pixels,
  dragging: bool,
}

impl EventEmitter<Event> for Field {}

impl Field {
  pub fn new(
    text: String,
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Self {
    let focus = cx.focus_handle();
    window.focus(&focus, cx);
    Self {
      focus,
      placeholder,
      value: Buffer {
        anchor: 0,
        caret: text.len(),
        text,
        ..Default::default()
      },
      layout: None,
      reveal: true,
      preferred_x: None,
      scroll: px(0.),
      dragging: false,
    }
  }

  pub fn comment(text: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let mut field = Self::new(text, "Write a comment", window, cx);
    field.value.multiline = true;
    field.value.anchor = field.value.caret;
    field
  }

  #[cfg(windows)]
  pub fn address(text: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let mut field = Self::new(text, "smb://server/share", window, cx);
    field.value.address = true;
    field
  }

  pub fn marked(&self) -> bool {
    self.value.marked.is_some()
  }

  pub fn refused(&self) -> bool {
    self.value.refused
  }

  pub fn text(&self) -> &str {
    &self.value.text
  }

  fn changed(&mut self, window: &Window, cx: &mut Context<Self>) {
    self.reveal = true;
    self.layout = None;
    self.preferred_x = None;
    window.notify_text_input_changed(&self.focus);
    if self.value.marked.is_none() {
      cx.emit(Event::Change);
    }
    cx.notify()
  }

  fn moved(&mut self, window: &Window, cx: &mut Context<Self>) {
    self.reveal = true;
    window.notify_text_selection_changed(&self.focus);
    cx.notify()
  }

  fn key(&mut self, event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
    let key = event.keystroke.key.as_str();
    let mods = event.keystroke.modifiers;
    if self.value.marked.is_some() {
      return;
    }
    if !matches!(key, "up" | "down") {
      self.preferred_x = None;
    }
    let range = self.value.selection();
    let command = mods.secondary(cx) && !mods.alt;
    let word = if cfg!(windows) {
      mods.control
    } else {
      mods.alt
    };
    match (command, key) {
      (true, "a" | "f") => self.value.select(0..self.value.text.len()),
      (true, "x" | "c") if !range.is_empty() => {
        cx.write_to_clipboard(ClipboardItem::new_string(self.text()[range].to_owned()));
        if key == "x" {
          self.replace_text_in_range(None, "", window, cx)
        }
      }
      (true, "v") => {
        if let Some(t) = cx.read_from_clipboard().and_then(|i| i.text()) {
          self.replace_text_in_range(None, &t, window, cx);
        }
      }
      (_, "backspace" | "delete") => {
        if range.is_empty() {
          self
            .value
            .move_to(key == "delete", true, mods.platform, word);
        }
        self.replace_text_in_range(None, "", window, cx);
      }
      (_, "left" | "right" | "home" | "end") => self.value.move_to(
        matches!(key, "right" | "end"),
        mods.shift,
        mods.platform || matches!(key, "home" | "end"),
        word,
      ),
      (false, "up" | "down") if self.value.multiline => self.vertical(key == "down", mods.shift),
      (true, "enter") if self.value.multiline => cx.emit(Event::Submit),
      (false, "enter") if self.value.multiline => {
        self.replace_text_in_range(None, "\n", window, cx)
      }
      (false, "tab") if self.value.multiline || self.value.address => cx.emit(Event::Blur),
      (false, "enter" | "tab") => cx.emit(Event::Submit),
      (false, "escape") => cx.emit(Event::Cancel),
      _ => return,
    }
    window.prevent_default();
    cx.stop_propagation();
    self.moved(window, cx);
  }
}

impl EntityInputHandler for Field {
  fn selected_text_range(
    &mut self,
    _: bool,
    _: &mut Window,
    _: &mut Context<Self>,
  ) -> Option<UTF16Selection> {
    Some(UTF16Selection {
      range: self.value.to_units(self.value.selection()),
      reversed: self.value.caret < self.value.anchor,
    })
  }

  fn text_for_range(
    &mut self,
    r: Range<usize>,
    actual: &mut Option<Range<usize>>,
    _: &mut Window,
    _: &mut Context<Self>,
  ) -> Option<String> {
    let r = self.value.bytes(r);
    *actual = Some(self.value.to_units(r.clone()));
    Some(self.text()[r].to_owned())
  }

  fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
    self.value.marked.clone().map(|r| self.value.to_units(r))
  }
  fn unmark_text(&mut self, w: &mut Window, cx: &mut Context<Self>) {
    if self.value.marked.take().is_some() {
      self.changed(w, cx);
    }
  }
  fn replace_text_in_range(
    &mut self,
    range: Option<Range<usize>>,
    text: &str,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) {
    self.value.replace(range, text, false, None);
    self.changed(w, cx);
  }
  fn replace_and_mark_text_in_range(
    &mut self,
    range: Option<Range<usize>>,
    text: &str,
    selected: Option<Range<usize>>,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) {
    self.value.replace(range, text, true, selected);
    self.changed(w, cx);
  }
  fn bounds_for_range(
    &mut self,
    r: Range<usize>,
    _: Bounds<Pixels>,
    _: &mut Window,
    _: &mut Context<Self>,
  ) -> Option<Bounds<Pixels>> {
    self.field_bounds(self.value.bytes(r))
  }
  fn character_index_for_point(
    &mut self,
    position: Point<Pixels>,
    _: &mut Window,
    _: &mut Context<Self>,
  ) -> Option<usize> {
    let i = self.index(position)?;
    Some(self.value.to_units(0..i).end)
  }
  fn set_selected_text_range(&mut self, r: Range<usize>, w: &mut Window, cx: &mut Context<Self>) {
    self.value.select(self.value.bytes(r));
    self.moved(w, cx);
  }
  fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
    Some(self.text().encode_utf16().count())
  }
}

impl Render for Field {
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let entity = cx.entity();
    let focus = self.focus.clone();
    let editor = canvas(
      |_, _, _| (),
      move |bounds, _, window, cx| {
        window.handle_input(&focus, ElementInputHandler::new(bounds, entity.clone()), cx);
        entity.update(cx, |field, cx| field.draw(bounds, window, cx));
      },
    )
    .size_full();
    div()
      .id(if self.value.multiline {
        "comment-field"
      } else {
        "field"
      })
      .role(gpui::Role::TextInput)
      .aria_label(self.placeholder)
      .track_focus(&self.focus)
      .cursor_text()
      .flex_1()
      .min_w_0()
      .overflow_hidden()
      .h(px(if self.value.multiline { 68. } else { 19. }))
      .on_scroll(cx.listener(Self::scroll_input))
      .on_key_down(cx.listener(Self::key))
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(|f, e: &gpui::MouseDownEvent, w, c| {
          w.focus(&f.focus, c);
          f.preferred_x = None;
          if let Some(i) = f.index(e.position) {
            if e.click_count >= 2 {
              f.value.select(0..f.text().len())
            } else {
              if !e.modifiers.shift {
                f.value.anchor = i
              }
              f.value.caret = i;
            }
            f.moved(w, c);
          }
          f.dragging = true;
        }),
      )
      .on_mouse_down_out(cx.listener(|f, _, w, c| {
        if f.focus.is_focused(w) {
          c.emit(Event::Blur)
        }
      }))
      .on_mouse_move(cx.listener(|f, e: &MouseMoveEvent, w, c| {
        if f.dragging
          && e.dragging()
          && let Some(i) = f.index(e.position)
        {
          f.value.caret = i;
          f.moved(w, c);
        }
      }))
      .on_mouse_up(
        MouseButton::Left,
        cx.listener(|f, _, _, _| f.dragging = false),
      )
      .on_mouse_up_out(
        MouseButton::Left,
        cx.listener(|f, _, _, _| f.dragging = false),
      )
      .child(editor)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn comments_keep_newlines_and_count_characters_across_pastes() {
    let mut note = Buffer {
      multiline: true,
      ..Default::default()
    };
    let cjk = "\u{96ea}".repeat(review_store::COMMENT_CHARS);
    note.replace(None, &cjk, false, None);
    assert_eq!(note.text, cjk);
    assert_eq!(note.to_units(note.selection()), 4096..4096);
    note.replace(None, &"a".repeat(5000), false, None);
    assert!(note.refused);
    assert_eq!(note.text, cjk);
    note.select(0..cjk.len());
    note.replace(None, "one\r\ntwo\r\n\nend", false, None);
    assert!(!note.refused);
    assert_eq!(note.text, "one\ntwo\n\nend");
    let mut search = Buffer::default();
    search.replace(None, &note.text, false, None);
    assert_eq!(search.text, "one two  end");
    search.replace(None, &cjk, false, None);
    assert!(search.text.len() <= 4096);
  }

  #[test]
  fn edit_marked_text_after_a_surrogate_pair_and_delete_a_combining_cluster() {
    let mut b = Buffer::default();
    b.replace(None, "A\u{1f3d4}e\u{301}", false, None);
    b.move_to(false, true, false, false);
    b.replace(None, "", false, None);
    assert_eq!(b.text, "A\u{1f3d4}");
    b.replace(None, "xue", true, Some(1..2));
    assert_eq!(b.to_units(b.selection()), 4..5);
    b.replace(None, "\u{96ea}", false, None);
    assert_eq!(b.text, "A\u{1f3d4}\u{96ea}");
    assert_eq!(b.to_units(b.selection()), 4..4);
    b.replace(Some(1..3), " B", false, None);
    assert_eq!(b.text, "A B\u{96ea}");
  }
}
