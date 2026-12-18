use std::ops::Range;

use gpui::{
  App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, ElementInputHandler,
  EntityInputHandler, EventEmitter, FocusHandle, Focusable, KeyBinding, MouseButton,
  MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, SharedString, TextAlign, TextRun,
  UTF16Selection, UnderlineStyle, Window, WrappedLine, actions, canvas, div, fill, point,
  prelude::*, px, rgb, rgba,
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
  scroll: Point<Pixels>,
  line: WrappedLine,
  line_height: Pixels,
}

impl SearchGeometry {
  fn position(&self, index: usize) -> Point<Pixels> {
    let mut p = self
      .line
      .position_for_index(index, self.line_height)
      .unwrap_or_default();
    // GPUI reports an index shared by two rows at the previous row's end.
    // Carets and input method candidates belong at the next row's start.
    let row = (p.y / self.line_height) as usize;
    if let Some(b) = self.line.wrap_boundaries.get(row)
      && self.line.unwrapped_layout.runs[b.run_ix].glyphs[b.glyph_ix].index == index
    {
      p.x = px(0.);
      p.y += self.line_height;
    }
    p
  }

  fn closest(&self, mut p: Point<Pixels>) -> usize {
    if self.line.wrap_width.is_none() {
      return self.line.unwrapped_layout.closest_index_for_x(p.x);
    }
    if p.y >= self.line.size(self.line_height).height {
      return self.line.len();
    }
    p.y = p.y.max(px(0.));
    self
      .line
      .closest_index_for_position(p, self.line_height)
      .unwrap_or_else(|index| index)
  }

  fn follow(&mut self, caret: Point<Pixels>) {
    let height = self.bounds.size.height;
    let width = (self.bounds.size.width - px(2.)).max(px(0.));
    let size = self.line.size(self.line_height);
    self.scroll.x = self
      .scroll
      .x
      .min(caret.x)
      .max(caret.x - width)
      .min((size.width - width).max(px(0.)));
    self.scroll.y = self
      .scroll
      .y
      .min(caret.y)
      .max(caret.y + self.line_height - height)
      .min((size.height - height).max(px(0.)));
  }

  fn paint_selection(&self, range: Range<usize>, window: &mut Window) {
    let a = self.position(range.start);
    let b = self.position(range.end);
    let origin = self.bounds.origin - self.scroll;
    let mut y = a.y.max(self.scroll.y);
    while y <= b.y && y < self.scroll.y + self.bounds.size.height {
      let left = if y == a.y { a.x } else { px(0.) };
      let right = if y == b.y {
        b.x
      } else {
        self.bounds.size.width + self.scroll.x
      };
      window.paint_quad(fill(
        Bounds::from_corners(
          origin + point(left.min(right), y),
          origin + point(left.max(right), y + self.line_height),
        ),
        rgba(0x739bab50),
      ));
      y += self.line_height;
    }
  }
}

pub struct SearchInput {
  focus: FocusHandle,
  element_id: &'static str,
  placeholder: &'static str,
  // Metadata remains one logical line, but can wrap on a narrow Inspector.
  wrap: bool,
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
      wrap: false,
      text: String::new(),
      query: String::new(),
      anchor: 0,
      caret: 0,
      marked: None,
      geometry: None,
      dragging: false,
    }
  }

  pub fn field(id: &'static str, placeholder: &'static str, cx: &mut Context<Self>) -> Self {
    Self {
      element_id: id,
      placeholder,
      wrap: true,
      ..Self::new(cx)
    }
  }

  pub fn for_files(cx: &mut Context<Self>) -> Self {
    Self {
      element_id: "file-search-input",
      placeholder: "Find source files    ⌘F",
      ..Self::new(cx)
    }
  }

  pub fn for_file_markers(cx: &mut Context<Self>) -> Self {
    Self {
      element_id: "file-marker-search-input",
      placeholder: "Find markers",
      ..Self::new(cx)
    }
  }

  pub fn for_pool(cx: &mut Context<Self>) -> Self {
    Self {
      element_id: "pool-search-input",
      placeholder: "Search Media Pool    ⌘F",
      ..Self::new(cx)
    }
  }

  pub fn for_motions(cx: &mut Context<Self>) -> Self {
    Self {
      element_id: "motion-search-input",
      placeholder: "Find an animation by name or ID",
      ..Self::new(cx)
    }
  }

  pub fn for_assets(cx: &mut Context<Self>) -> Self {
    Self {
      element_id: "asset-search-input",
      placeholder: "Search media    ⌘F",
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

  pub fn set_placeholder(&mut self, placeholder: &'static str, cx: &mut Context<Self>) {
    if self.placeholder != placeholder {
      self.placeholder = placeholder;
      cx.notify();
    }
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
    Some(geometry.closest(point - geometry.bounds.origin + geometry.scroll))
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
    let start = geometry.position(range.start) - geometry.scroll;
    let end = geometry.position(range.end) - geometry.scroll;
    let top = start.y.clamp(
      px(0.),
      (bounds.size.height - geometry.line_height).max(px(0.)),
    );
    let left = start.x.clamp(px(0.), bounds.size.width);
    let right = if start.y == end.y {
      end.x.clamp(px(0.), bounds.size.width)
    } else {
      bounds.size.width
    };
    Some(Bounds::from_corners(
      bounds.origin + point(left.min(right), top),
      bounds.origin + point(left.max(right), top + geometry.line_height),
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
    let line_height = px(if self.wrap { 19. } else { 22. });
    let height = if self.wrap {
      line_height * 2.
    } else {
      line_height
    };
    let entity = cx.entity();
    div()
      .id(self.element_id)
      .key_context(CONTEXT)
      .track_focus(&self.focus)
      .tab_stop(true)
      .cursor(CursorStyle::IBeam)
      .w_full()
      .h(height + px(7.))
      .flex_none()
      .px(px(10.))
      .flex()
      .items_center()
      .rounded(px(3.))
      .border_1()
      .border_color(rgb(if focused { 0x4c9e99 } else { 0x363a40 }))
      .bg(rgb(0x111315))
      .text_color(rgb(0xe2e8eb))
      .text_size(px(13.))
      .line_height(line_height)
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
      .when(self.wrap, |d| {
        d.on_key_down(
          cx.listener(|input, event: &gpui::KeyDownEvent, window, cx| {
            let k = &event.keystroke;
            if input.marked.is_some()
              || k.modifiers.platform
              || k.modifiers.alt
              || k.modifiers.control
            {
              return;
            }
            let direction = match k.key.as_str() {
              "up" => -1.,
              "down" => 1.,
              _ => return,
            };
            if let Some(geometry) = &input.geometry
              && geometry.line.text.as_ref() == input.text
            {
              let at = geometry.position(input.caret);
              let point = point(at.x, at.y + geometry.line_height * (direction + 0.5));
              let next = if point.y < px(0.) {
                0
              } else {
                geometry.closest(point)
              };
              input.set_caret(next, k.modifiers.shift, window, cx);
            }
            cx.stop_propagation();
          }),
        )
      })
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
            let wrap = input.wrap.then(|| (bounds.size.width - px(2.)).max(px(1.)));
            let Ok(mut lines) = window
              .text_system()
              .shape_text(text, font_size, &runs, wrap, None)
            else {
              return;
            };
            let Some(line) = lines.pop() else {
              return;
            };
            let mut geometry = SearchGeometry {
              line,
              bounds,
              line_height,
              scroll: input
                .geometry
                .as_ref()
                .map(|g| g.scroll)
                .unwrap_or_default(),
            };
            let caret = geometry.position(input.caret);
            if focused {
              geometry.follow(caret);
            } else {
              geometry.scroll = Point::default();
            }
            let origin = bounds.origin - geometry.scroll;
            let selected = input.selection();

            window.handle_input(&focus, ElementInputHandler::new(bounds, entity.clone()), cx);
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
              if focus.is_focused(window) && !selected.is_empty() {
                geometry.paint_selection(selected.clone(), window);
              }
              let _ = geometry
                .line
                .paint(origin, line_height, TextAlign::Left, None, window, cx);
              if focused && selected.is_empty() {
                let pos = origin + caret;
                window.paint_quad(fill(
                  Bounds::from_corners(
                    pos + point(px(0.), px(2.)),
                    pos + point(px(1.), line_height - px(2.)),
                  ),
                  rgb(0xa8cedd),
                ));
              }
            });
            entity.update(cx, |input, _| {
              input.geometry = Some(geometry);
            });
          },
        )
        .w_full()
        .h(height),
      )
  }
}
