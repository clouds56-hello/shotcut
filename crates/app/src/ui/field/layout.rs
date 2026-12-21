//! GPUI shapes paragraphs in UTF-8. Split them into visual rows only
//! for cursor movement, range painting and lookup. A soft wrap and a
//! paragraph break do not consume the same number of bytes.
use super::*;
use gpui::WrappedLine;

struct Row {
  paragraph: usize,
  range: Range<usize>,
  origin: Pixels,
}

pub(super) struct Layout {
  lines: Vec<WrappedLine>,
  starts: Vec<usize>,
  rows: Vec<Row>,
  line_height: Pixels,
  origin: Point<Pixels>,
  width: Pixels,
  max_scroll: Pixels,
  length: usize,
}

impl Layout {
  fn row(&self, index: usize) -> usize {
    self
      .rows
      .partition_point(|r| r.range.start <= index)
      .saturating_sub(1)
  }

  fn x(&self, row: &Row, index: usize) -> Pixels {
    let line = &self.lines[row.paragraph];
    let i = index.clamp(row.range.start, row.range.end) - self.starts[row.paragraph];
    self.origin.x + line.unwrapped_layout.x_for_index(i) - row.origin
  }

  fn at(&self, index: usize) -> Point<Pixels> {
    let i = self.row(index);
    point(
      self.x(&self.rows[i], index),
      self.origin.y + self.line_height * i,
    )
  }

  fn index(&self, pos: Point<Pixels>) -> usize {
    if self.length == 0 {
      return 0;
    }
    let i = (((pos.y - self.origin.y) / self.line_height) as usize).min(self.rows.len() - 1);
    let row = &self.rows[i];
    let layout = &self.lines[row.paragraph].unwrapped_layout;
    let offset = layout.closest_index_for_x(pos.x - self.origin.x + row.origin);
    (self.starts[row.paragraph] + offset).clamp(row.range.start, row.range.end)
  }

  fn rect(&self, range: Range<usize>) -> Bounds<Pixels> {
    let start = self.at(range.start);
    let row = &self.rows[self.row(range.start)];
    let end = self.x(row, range.end).max(start.x + px(1.));
    Bounds::from_corners(start, point(end, start.y + self.line_height))
  }

  fn highlight(
    &self,
    range: Range<usize>,
    visible: Bounds<Pixels>,
    underline: bool,
    window: &mut Window,
  ) {
    if range.is_empty() {
      return;
    }
    for i in self.row(range.start)..=self.row(range.end) {
      let y = self.origin.y + self.line_height * i;
      let row = &self.rows[i];
      if y + self.line_height <= visible.top()
        || y >= visible.bottom()
        || row.range.start >= range.end
      {
        continue;
      }
      let start = self.x(row, range.start);
      let mut end = self.x(row, range.end);
      if range.end > row.range.end && !underline {
        end += px(3.);
      }
      if end > start {
        let bottom = y + self.line_height;
        let top = if underline { bottom - px(1.) } else { y };
        window.paint_quad(fill(
          Bounds::from_corners(point(start, top), point(end, bottom)),
          rgb(if underline { MINT } else { 0x245954 }),
        ));
      }
    }
  }

  fn paint(&self, field: &Field, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut gpui::App) {
    let focus = field.focus.is_focused(window);
    let sel = field.value.selection();
    if focus {
      self.highlight(sel.clone(), bounds, false, window);
    }
    let mut top = self.origin;
    for line in &self.lines {
      if top.y >= bounds.bottom() {
        break;
      }
      let height = line.size(self.line_height).height;
      if top.y + height > bounds.top() {
        let _ = line.paint(
          top,
          self.line_height,
          gpui::TextAlign::Left,
          None,
          window,
          cx,
        );
      }
      top.y += height;
    }
    if let Some(mark) = &field.value.marked {
      self.highlight(mark.clone(), bounds, true, window);
    }
    if focus && sel.is_empty() {
      let pos = self.at(field.value.caret);
      window.paint_quad(fill(
        Bounds::new(
          point(pos.x, pos.y + px(1.)),
          size(px(1.3), self.line_height - px(2.)),
        ),
        rgb(MINT),
      ));
    }
  }
}

impl Field {
  pub(super) fn draw(
    &mut self,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let empty = self.text().is_empty();
    let text: SharedString = if empty {
      self.placeholder.into()
    } else {
      self.text().to_owned().into()
    };
    let run = TextRun {
      len: text.len(),
      font: window.text_style().font(),
      color: rgb(if empty { DIM } else { TEXT }).into(),
      background_color: None,
      underline: None,
      strikethrough: None,
    };
    let multiline = self.value.multiline;
    let width = (bounds.size.width - px(2.)).max(px(1.));
    let line_height = if multiline {
      px(17.)
    } else {
      bounds.size.height.max(px(1.))
    };
    let Ok(shaped) =
      window
        .text_system()
        .shape_text(text, px(12.), &[run], multiline.then_some(width), None)
    else {
      self.layout = None;
      return;
    };
    let mut rows = Vec::new();
    let mut starts = Vec::new();
    let mut start = 0;
    for (paragraph, line) in shaped.iter().enumerate() {
      starts.push(start);
      let mut from = 0;
      for to in line
        .wrap_boundaries()
        .iter()
        .map(|b| line.runs()[b.run_ix].glyphs[b.glyph_ix].index)
        .chain([line.len()])
      {
        rows.push(Row {
          paragraph,
          range: start + from..start + to,
          origin: line.unwrapped_layout.x_for_index(from),
        });
        from = to;
      }
      start += line.len() + 1;
    }
    if rows.is_empty() {
      self.layout = None;
      return;
    }
    let max_scroll = if multiline {
      line_height * rows.len() - bounds.size.height
    } else {
      shaped[0].width() - width
    }
    .max(px(0.));
    let mut layout = Layout {
      lines: shaped.into_vec(),
      starts,
      rows,
      line_height,
      origin: bounds.origin,
      width,
      max_scroll,
      length: self.text().len(),
    };
    let cursor = layout.at(self.value.caret) - bounds.origin;
    if multiline {
      if self.reveal || self.layout.as_ref().is_none_or(|l| l.width != width) {
        self.scroll = self
          .scroll
          .min(cursor.y)
          .max(cursor.y + line_height - bounds.size.height);
      }
      self.scroll = self.scroll.clamp(px(0.), max_scroll);
      layout.origin.y -= self.scroll;
    } else {
      self.scroll = self
        .scroll
        .min(cursor.x)
        .max(cursor.x - width)
        .clamp(px(0.), max_scroll);
      layout.origin.x -= self.scroll;
    }
    layout.paint(self, bounds, window, cx);
    self.layout = Some(layout);
    self.reveal = false;
  }

  pub(super) fn field_bounds(&self, range: Range<usize>) -> Option<Bounds<Pixels>> {
    Some(self.layout.as_ref()?.rect(range))
  }

  pub(super) fn index(&self, pos: Point<Pixels>) -> Option<usize> {
    Some(self.layout.as_ref()?.index(pos))
  }

  pub(super) fn vertical(&mut self, down: bool, extend: bool) {
    let Some(layout) = self.layout.as_ref() else {
      return;
    };
    let caret = layout.at(self.value.caret);
    let x = *self.preferred_x.get_or_insert(caret.x);
    let i = layout.row(self.value.caret);
    self.value.caret = if !down && i == 0 {
      0
    } else if down && i + 1 == layout.rows.len() {
      self.text().len()
    } else {
      let y = if down {
        caret.y + layout.line_height
      } else {
        caret.y - layout.line_height
      };
      layout.index(point(x, y + px(1.)))
    };
    if !extend {
      self.value.anchor = self.value.caret;
    }
  }

  pub(super) fn scroll_input(
    &mut self,
    e: &gpui::ScrollEvent,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.value.multiline
      && let Some(layout) = self.layout.as_ref()
      && layout.max_scroll > px(0.)
    {
      let step = e.delta.pixel_delta(layout.line_height).y;
      self.scroll = (self.scroll - step).clamp(px(0.), layout.max_scroll);
      self.reveal = false;
      cx.stop_propagation();
      cx.notify();
    }
  }
}
