use std::ops::Range;

use gpui::{
  App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, ElementInputHandler,
  EntityInputHandler, EventEmitter, FocusHandle, Focusable, KeyBinding, MouseButton,
  MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ShapedLine, SharedString, TextAlign,
  TextRun, UTF16Selection, UnderlineStyle, Window, actions, canvas, div, fill, point, prelude::*,
  px, rgb, rgba,
};
use unicode_segmentation::UnicodeSegmentation;

const CONTEXT: &str = "ClipSearch";

actions!(
  clip_search,
  [
    Backspace,
    Delete,
    Left,
    Right,
    SelectLeft,
    SelectRight,
    Home,
    End,
    SelectHome,
    SelectEnd,
    SelectAll,
    Copy,
    Cut,
    Paste,
  ]
);

pub fn install_key_bindings(cx: &mut App) {
  cx.bind_keys([
    KeyBinding::new("backspace", Backspace, Some(CONTEXT)),
    KeyBinding::new("delete", Delete, Some(CONTEXT)),
    KeyBinding::new("left", Left, Some(CONTEXT)),
    KeyBinding::new("right", Right, Some(CONTEXT)),
    KeyBinding::new("shift-left", SelectLeft, Some(CONTEXT)),
    KeyBinding::new("shift-right", SelectRight, Some(CONTEXT)),
    KeyBinding::new("home", Home, Some(CONTEXT)),
    KeyBinding::new("end", End, Some(CONTEXT)),
    KeyBinding::new("cmd-left", Home, Some(CONTEXT)),
    KeyBinding::new("cmd-right", End, Some(CONTEXT)),
    KeyBinding::new("cmd-shift-left", SelectHome, Some(CONTEXT)),
    KeyBinding::new("cmd-shift-right", SelectEnd, Some(CONTEXT)),
    KeyBinding::new("cmd-a", SelectAll, Some(CONTEXT)),
    KeyBinding::new("cmd-c", Copy, Some(CONTEXT)),
    KeyBinding::new("cmd-x", Cut, Some(CONTEXT)),
    KeyBinding::new("cmd-v", Paste, Some(CONTEXT)),
  ]);
}

pub struct SearchChanged;

struct SearchGeometry {
  bounds: Bounds<Pixels>,
  scroll_x: Pixels,
  line: ShapedLine,
}

pub struct SearchInput {
  focus: FocusHandle,
  element_id: &'static str,
  placeholder: &'static str,
  text: String,
  query: String,
  anchor: usize,
  caret: usize,
  marked: Option<Range<usize>>,
  geometry: Option<SearchGeometry>,
  dragging: bool,
}

impl EventEmitter<SearchChanged> for SearchInput {}

impl SearchInput {
  pub fn new(cx: &mut Context<Self>) -> Self {
    Self {
      focus: cx.focus_handle(),
      element_id: "clip-search-input",
      placeholder: "Search clips and notes",
      text: String::new(),
      query: String::new(),
      anchor: 0,
      caret: 0,
      marked: None,
      geometry: None,
      dragging: false,
    }
  }

  pub fn for_files(cx: &mut Context<Self>) -> Self {
    Self {
      element_id: "file-search-input",
      placeholder: "Find source files    ⌘F",
      ..Self::new(cx)
    }
  }

  pub fn for_pool(cx: &mut Context<Self>) -> Self {
    Self {
      element_id: "pool-search-input",
      placeholder: "Find shots and clips    ⌘F",
      ..Self::new(cx)
    }
  }

  pub fn for_note(cx: &mut Context<Self>) -> Self {
    Self {
      element_id: "frame-note-input",
      placeholder: "Write a note at this frame…",
      ..Self::new(cx)
    }
  }

  pub fn query(&self) -> &str {
    &self.query
  }

  /// Includes any in-progress input method composition.
  pub fn text(&self) -> &str {
    &self.text
  }

  pub fn is_composing(&self) -> bool {
    self.marked.is_some()
  }

  pub fn clear(&mut self, cx: &mut Context<Self>) {
    self.set_text(String::new(), cx);
  }

  /// Prefill a single line without emitting a user edit.
  pub fn set_text(&mut self, text: String, cx: &mut Context<Self>) {
    self.query.clone_from(&text);
    self.text = text;
    self.caret = self.text.len();
    self.anchor = self.caret;
    self.marked = None;
    self.geometry = None;
    self.dragging = false;
    cx.notify();
  }

  fn selection(&self) -> Range<usize> {
    self.anchor.min(self.caret)..self.anchor.max(self.caret)
  }

  fn set_caret(&mut self, offset: usize, extend: bool, window: &Window, cx: &mut Context<Self>) {
    self.caret = offset;
    if !extend {
      self.anchor = offset;
    }
    window.notify_text_selection_changed(&self.focus);
    cx.notify();
  }

  fn previous(&self) -> usize {
    self.text[..self.caret]
      .grapheme_indices(true)
      .next_back()
      .map_or(0, |(offset, _)| offset)
  }

  fn next(&self) -> usize {
    self.caret
      + self.text[self.caret..]
        .graphemes(true)
        .next()
        .map_or(0, str::len)
  }

  fn move_left(&mut self, extend: bool, window: &Window, cx: &mut Context<Self>) {
    let selection = self.selection();
    let target = if extend || selection.is_empty() {
      self.previous()
    } else {
      selection.start
    };
    self.set_caret(target, extend, window, cx);
  }

  fn move_right(&mut self, extend: bool, window: &Window, cx: &mut Context<Self>) {
    let selection = self.selection();
    let target = if extend || selection.is_empty() {
      self.next()
    } else {
      selection.end
    };
    self.set_caret(target, extend, window, cx);
  }

  fn offset_at_point(&self, point: Point<Pixels>) -> Option<usize> {
    let geometry = self.geometry.as_ref()?;
    if self.text.is_empty() {
      return Some(0);
    }
    if geometry.line.text.as_ref() != self.text {
      return None;
    }
    Some(
      geometry
        .line
        .closest_index_for_x(point.x - geometry.bounds.left() + geometry.scroll_x),
    )
  }

  fn edit_range(&self, range_utf16: Option<Range<usize>>) -> Range<usize> {
    range_utf16
      .map(|range| self.utf8_range(range))
      .or_else(|| self.marked.clone())
      .unwrap_or_else(|| self.selection())
  }

  fn utf8_range(&self, range: Range<usize>) -> Range<usize> {
    let start = byte_offset(&self.text, range.start);
    start..byte_offset(&self.text, range.end).max(start)
  }

  fn utf16_range(&self, range: Range<usize>) -> Range<usize> {
    self.text[..range.start].encode_utf16().count()..self.text[..range.end].encode_utf16().count()
  }

  fn commit(&mut self, window: &Window, cx: &mut Context<Self>) {
    if self.query != self.text {
      self.query.clone_from(&self.text);
      cx.emit(SearchChanged);
    }
    window.notify_text_input_changed(&self.focus);
    cx.notify();
  }

  fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
    window.focus(&self.focus, cx);
    window.request_virtual_keyboard();
    self.dragging = true;
    let offset = self
      .offset_at_point(event.position)
      .unwrap_or(self.text.len());
    self.set_caret(offset, event.modifiers.shift, window, cx);
  }

  fn mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
    if self.dragging
      && let Some(offset) = self.offset_at_point(event.position)
    {
      self.set_caret(offset, true, window, cx);
    }
  }

  fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
    self.dragging = false;
  }

  fn erase(&mut self, backward: bool, window: &mut Window, cx: &mut Context<Self>) {
    if self.selection().is_empty() && self.marked.is_none() {
      self.anchor = if backward {
        self.previous()
      } else {
        self.next()
      };
    }
    self.replace_text_in_range(None, "", window, cx);
  }

  fn copy_selection(&self, cx: &mut Context<Self>) {
    let range = self.selection();
    if !range.is_empty() {
      cx.write_to_clipboard(ClipboardItem::new_string(self.text[range].to_owned()));
    }
  }

  fn select_all(&mut self, window: &Window, cx: &mut Context<Self>) {
    self.anchor = 0;
    self.set_caret(self.text.len(), true, window, cx);
  }
}

fn byte_offset(text: &str, units: usize) -> usize {
  let mut remaining = units;
  for (offset, character) in text.char_indices() {
    if remaining < character.len_utf16() {
      return offset;
    }
    remaining -= character.len_utf16();
  }
  text.len()
}

impl Focusable for SearchInput {
  fn focus_handle(&self, _: &App) -> FocusHandle {
    self.focus.clone()
  }
}

impl EntityInputHandler for SearchInput {
  fn text_for_range(
    &mut self,
    range: Range<usize>,
    adjusted_range: &mut Option<Range<usize>>,
    _: &mut Window,
    _: &mut Context<Self>,
  ) -> Option<String> {
    let range = self.utf8_range(range);
    *adjusted_range = Some(self.utf16_range(range.clone()));
    Some(self.text[range].to_owned())
  }

  fn selected_text_range(
    &mut self,
    _: bool,
    _: &mut Window,
    _: &mut Context<Self>,
  ) -> Option<UTF16Selection> {
    Some(UTF16Selection {
      range: self.utf16_range(self.selection()),
      reversed: self.caret < self.anchor,
    })
  }

  fn set_selected_text_range(
    &mut self,
    range: Range<usize>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let range = self.utf8_range(range);
    self.anchor = range.start;
    self.set_caret(range.end, true, window, cx);
  }

  fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
    Some(self.text.encode_utf16().count())
  }

  fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
    self.marked.clone().map(|range| self.utf16_range(range))
  }

  fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.marked = None;
    self.commit(window, cx);
  }

  fn replace_text_in_range(
    &mut self,
    range: Option<Range<usize>>,
    new_text: &str,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let range = self.edit_range(range);
    let text = new_text.replace(['\n', '\r', '\t'], " ");
    self.caret = range.start + text.len();
    self.anchor = self.caret;
    self.text.replace_range(range, &text);
    self.marked = None;
    self.commit(window, cx);
  }

  fn replace_and_mark_text_in_range(
    &mut self,
    range: Option<Range<usize>>,
    new_text: &str,
    selected: Option<Range<usize>>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let range = self.edit_range(range);
    let start = range.start;
    let text = new_text.replace(['\n', '\r', '\t'], " ");
    self.text.replace_range(range, &text);
    self.marked = (!text.is_empty()).then_some(start..start + text.len());
    let selected =
      selected.map(|range| byte_offset(&text, range.start)..byte_offset(&text, range.end));
    self.anchor = start + selected.as_ref().map_or(text.len(), |range| range.start);
    self.caret = start + selected.map_or(text.len(), |range| range.end);
    window.notify_text_input_changed(&self.focus);
    cx.notify();
  }

  fn bounds_for_range(
    &mut self,
    range: Range<usize>,
    bounds: Bounds<Pixels>,
    _: &mut Window,
    _: &mut Context<Self>,
  ) -> Option<Bounds<Pixels>> {
    let geometry = self.geometry.as_ref()?;
    let range = self.utf8_range(range);
    if !self.text.is_empty() && geometry.line.text.as_ref() != self.text {
      return None;
    }
    let start = geometry.line.x_for_index(range.start) - geometry.scroll_x;
    let end = geometry.line.x_for_index(range.end) - geometry.scroll_x;
    Some(Bounds::from_corners(
      point(
        bounds.left() + start.min(end).max(px(0.)).min(bounds.size.width),
        bounds.top(),
      ),
      point(
        bounds.left() + start.max(end).max(px(0.)).min(bounds.size.width),
        bounds.bottom(),
      ),
    ))
  }

  fn character_index_for_point(
    &mut self,
    point: Point<Pixels>,
    _: &mut Window,
    _: &mut Context<Self>,
  ) -> Option<usize> {
    Some(
      self.text[..self.offset_at_point(point)?]
        .encode_utf16()
        .count(),
    )
  }
}

impl Render for SearchInput {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let focused = self.focus.is_focused(window);
    let entity = cx.entity();
    div()
      .id(self.element_id)
      .key_context(CONTEXT)
      .track_focus(&self.focus)
      .tab_stop(true)
      .cursor(CursorStyle::IBeam)
      .w_full()
      .h(px(29.))
      .px(px(10.))
      .flex()
      .items_center()
      .rounded(px(3.))
      .border_1()
      .border_color(rgb(if focused { 0x4c9e99 } else { 0x363a40 }))
      .bg(rgb(0x111315))
      .text_color(rgb(0xe2e8eb))
      .text_size(px(13.))
      .line_height(px(22.))
      .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
      .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
      .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
      .on_mouse_move(cx.listener(Self::mouse_move))
      .on_action(cx.listener(|input, _: &Left, window, cx| input.move_left(false, window, cx)))
      .on_action(cx.listener(|input, _: &Right, window, cx| input.move_right(false, window, cx)))
      .on_action(cx.listener(|input, _: &SelectLeft, window, cx| input.move_left(true, window, cx)))
      .on_action(
        cx.listener(|input, _: &SelectRight, window, cx| input.move_right(true, window, cx)),
      )
      .on_action(cx.listener(|input, _: &Home, window, cx| input.set_caret(0, false, window, cx)))
      .on_action(cx.listener(|input, _: &End, window, cx| {
        input.set_caret(input.text.len(), false, window, cx)
      }))
      .on_action(
        cx.listener(|input, _: &SelectHome, window, cx| input.set_caret(0, true, window, cx)),
      )
      .on_action(cx.listener(|input, _: &SelectEnd, window, cx| {
        input.set_caret(input.text.len(), true, window, cx)
      }))
      .on_action(cx.listener(|input, _: &SelectAll, window, cx| input.select_all(window, cx)))
      .on_action(cx.listener(|input, _: &Backspace, window, cx| input.erase(true, window, cx)))
      .on_action(cx.listener(|input, _: &Delete, window, cx| input.erase(false, window, cx)))
      .on_action(cx.listener(|input, _: &Copy, _, cx| input.copy_selection(cx)))
      .on_action(cx.listener(|input, _: &Cut, window, cx| {
        if !input.selection().is_empty() {
          input.copy_selection(cx);
          input.replace_text_in_range(None, "", window, cx);
        }
      }))
      .on_action(cx.listener(|input, _: &Paste, window, cx| {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
          input.replace_text_in_range(None, &text, window, cx);
        }
      }))
      .child(
        canvas(
          |_, _, _| (),
          move |bounds, (), window, cx| {
            let input = entity.read(cx);
            let focus = input.focus.clone();
            let style = window.text_style();
            let empty = input.text.is_empty();
            let text: SharedString = if empty {
              input.placeholder.into()
            } else {
              input.text.clone().into()
            };
            let color = if empty {
              rgb(0x86949d).into()
            } else {
              style.color
            };
            let run = TextRun {
              len: text.len(),
              font: style.font(),
              color,
              background_color: None,
              underline: None,
              strikethrough: None,
            };
            let mut runs = match &input.marked {
              Some(marked) => vec![
                TextRun {
                  len: marked.start,
                  ..run.clone()
                },
                TextRun {
                  len: marked.end - marked.start,
                  underline: Some(UnderlineStyle {
                    color: Some(color),
                    thickness: px(1.),
                    wavy: false,
                  }),
                  ..run.clone()
                },
                TextRun {
                  len: input.text.len() - marked.end,
                  ..run
                },
              ],
              None => vec![run],
            };
            runs.retain(|run| run.len > 0);
            let font_size = style.font_size.to_pixels(window.rem_size());
            let line = window
              .text_system()
              .shape_line(text, font_size, &runs, None);
            let caret = line.x_for_index(input.caret);
            let prior_scroll = input
              .geometry
              .as_ref()
              .map_or(px(0.), |geometry| geometry.scroll_x);
            let visible_width = (bounds.size.width - px(2.)).max(px(0.));
            let scroll_x = prior_scroll
              .min(caret)
              .max(caret - visible_width)
              .min((line.width() - visible_width).max(px(0.)));
            let origin = point(bounds.left() - scroll_x, bounds.top());
            let selected = input.selection();

            window.handle_input(&focus, ElementInputHandler::new(bounds, entity.clone()), cx);
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
              if focus.is_focused(window) && !selected.is_empty() {
                let a = origin.x + line.x_for_index(selected.start);
                let b = origin.x + line.x_for_index(selected.end);
                window.paint_quad(fill(
                  Bounds::from_corners(
                    point(a.min(b), bounds.top()),
                    point(a.max(b), bounds.bottom()),
                  ),
                  rgba(0x739bab50),
                ));
              }
              let _ = line.paint(
                origin,
                bounds.size.height,
                TextAlign::Left,
                None,
                window,
                cx,
              );
              if focus.is_focused(window) && selected.is_empty() {
                let left = origin.x + caret;
                window.paint_quad(fill(
                  Bounds::from_corners(
                    point(left, bounds.top() + px(3.)),
                    point(left + px(1.), bounds.bottom() - px(3.)),
                  ),
                  rgb(0xa8cedd),
                ));
              }
            });
            entity.update(cx, |input, _| {
              input.geometry = Some(SearchGeometry {
                bounds,
                scroll_x,
                line,
              });
            });
          },
        )
        .w_full()
        .h(px(22.)),
      )
  }
}
