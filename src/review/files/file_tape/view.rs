use super::*;
use crate::{
  review::{
    filmstrip::{FrameGrid, Tile},
    timeline::Span,
  },
  thumbnails::TAPE_THUMBNAILS,
};
use std::rc::Rc;

fn needle(fraction: f32, color: u32) -> Div {
  div()
    .absolute()
    .top_0()
    .bottom_0()
    .left(relative(fraction))
    .ml(px(-1.))
    .w(px(2.))
    .bg(rgb(color))
    .child(
      div()
        .absolute()
        .top(px(-2.))
        .left(px(-3.))
        .w(px(8.))
        .h(px(5.))
        .rounded(px(1.))
        .bg(rgb(color)),
    )
}

impl Entry {
  fn frames(&self, grid: &mut FrameGrid, width: f32, height: f32) -> Vec<Tile> {
    // The current-file line occupies two pixels. Pack vertical images
    // more closely without changing the time span of the recording.
    let cell = (height - 2.) * self.aspect();
    grid.fill_shots(height.min(cell));
    grid.band(self.span.clone(), width, cell)
  }
}

impl Browser {
  // A skim replaces the viewer, but the source ruler always edits the loaded file.
  // Use the playable order on both surfaces, even if some rows were skipped.
  pub(in crate::review) fn file_tape_label(
    &self,
    file: usize,
    color: u32,
    compact: bool,
  ) -> Option<Div> {
    let index = self.tape.index.as_ref()?;
    let number = index.row(file)? + 1;
    Some(
      div()
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .text_color(rgb(color))
        .child(Icon::MatchFile.glyph(color).size(px(15.)))
        .child(if compact {
          format!("{number:02}")
        } else {
          format!("{number} / {}", index.entries.len())
        }),
    )
  }
}

impl Review {
  pub(in crate::review::files) fn file_tape_strip(
    &self,
    width: Pixels,
    height: Pixels,
    window: &Window,
    cx: &Context<Self>,
  ) -> Option<Div> {
    if !self.files.file_tape_enabled() {
      return None;
    }
    let w = (f32::from(width) - 36.).max(1.);
    let h = if height < px(650.) { 31. } else { 46. };
    let header = div()
      .flex()
      .h(px(27.))
      .items_center()
      .gap_2()
      .child(Icon::SourceTape.glyph(ACCENT).size(px(16.)).flex_none())
      .when(w >= 495., |d| {
        d.child(
          div()
            .flex_none()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .child("File Tape"),
        )
      });
    let Some(index) = &self.files.tape.index else {
      let count = self.files.visible.len();
      let read = count.saturating_sub(self.files.headers.remaining);
      return Some(header.child(format!("Reading recordings   {read} / {count}")));
    };
    if index.entries.is_empty() {
      return Some(header.child(if self.files.visible.is_empty() {
        "No files match these filters"
      } else {
        "No playable recordings"
      }));
    }
    let viewport = self.projected_viewport();
    let span = Span {
      start: viewport.start(),
      end: viewport.end(),
    };
    let position = self.file_tape_position();
    let skim = self.file_tape_preview();
    let current = self.files.selected.and_then(|file| index.row(file));
    let count = index.entries.len();
    let skipped = self.files.visible.len() - count;
    let header = header
      .child(timecode(position.map_or_else(|| "–".into(), format_time)).text_color(rgb(ACCENT)))
      .when(w >= 560. || skim.is_none(), |bar| {
        bar.child(timecode(format!("/ {}", format_time(index.duration))).text_color(rgb(MUTED)))
      })
      .when_some(skim, |bar, t| {
        bar
          .child(Icon::Skim.glyph(ACCENT).size(px(16.)).flex_none())
          .child(timecode(format_time(t)))
      })
      .child(
        div()
          .flex_1()
          .min_w(px(0.))
          .truncate()
          .text_color(rgb(MUTED))
          .when(skim.is_none() && current.is_none(), |d| {
            d.child("Outside filter")
          }),
      )
      .when(skipped > 0, |d| {
        d.child(
          div()
            .text_color(rgb(TRANSITION))
            .child(format!("{skipped} skipped")),
        )
      })
      .when(w >= 540. || skipped == 0, |d| {
        d.child(
          div()
            .flex_none()
            .text_color(rgb(MUTED))
            .child(if count == 1 {
              "1 file".into()
            } else {
              format!("{count} files")
            }),
        )
      })
      .child(self.file_tape_zoom_bar(w, current, cx));
    let geometry = Rc::new(Cell::new(None::<Bounds<Pixels>>));
    #[cfg(feature = "visual-tests")]
    let geometry = if self.offscreen {
      self.control.tape_strip.clone()
    } else {
      geometry
    };
    let wheel = geometry.clone();
    let hover = geometry.clone();
    let click = geometry.clone();
    let id = index.id.clone();
    let pressed = id.clone();
    let band = div()
      .id("file-tape-strip")
      .relative()
      .h(px(h))
      .w_full()
      .bg(rgb(BASE))
      .cursor_pointer()
      .child(
        canvas(
          move |bounds, _, _| geometry.set(Some(bounds)),
          |_, (), _, _| {},
        )
        .absolute()
        .size_full(),
      )
      .child(self.file_tape_frames(index, w, h, window, cx))
      .when_some(position.filter(|t| viewport.contains(*t)), |d, t| {
        d.child(needle(span.fraction(t), PLAYHEAD))
      })
      .when_some(skim.filter(|t| viewport.contains(*t)), |d, t| {
        d.child(needle(span.fraction(t), ACCENT))
      })
      .map(|strip| Self::ruler_gestures(strip, wheel, timeline::Ruler::Tape, cx))
      .on_mouse_move(cx.listener(move |v, event: &gpui::MouseMoveEvent, _, cx| {
        if v.files.file_tape_id() == Some(id.as_str())
          && let Some(time) = hover
            .get()
            .and_then(|b| span.scrub_time(b, event.position.x))
        {
          let _ = v.skim_file_tape(time.min(span.end - 1), false, cx);
        }
      }))
      .on_hover(cx.listener(|v, over: &bool, _, cx| {
        if !over && v.skim.on_file_tape() && !v.skim.pinned() {
          v.clear_skim(cx);
        }
      }))
      .on_click(cx.listener(move |v, event: &gpui::ClickEvent, window, cx| {
        if v.files.file_tape_id() == Some(pressed.as_str())
          && let Some(time) = click
            .get()
            .and_then(|b| span.scrub_time(b, event.position().x))
        {
          let result = v.seek_file_tape(time, cx);
          v.finish_navigation(result, window, cx);
        }
      }));
    Some(
      div()
        .flex_none()
        .flex()
        .flex_col()
        .child(header)
        .when(viewport.duration() > Viewport::MIN_SPAN, |d| {
          d.child(self.tape_navigator(cx))
        })
        .child(band),
    )
  }

  fn file_tape_frames(&self, index: &Index, w: f32, h: f32, window: &Window, cx: &App) -> Div {
    let view = self.projected_viewport();
    let visible = index.visible(view);
    let count = visible.len();
    let frame = |tile: &Tile| {
      let (file, at) = index.at(tile.source_ms)?;
      let path = self.files.path(file)?;
      let picture = self.thumbnails.file_frame(path, at, window, cx)?;
      Some(
        div()
          .absolute()
          .left(px(tile.left))
          .w(px(tile.width))
          .h_full()
          .overflow_hidden()
          .child(fitted_frame(picture)),
      )
    };
    let strip = div().absolute().inset_0().overflow_hidden();
    if count > TAPE_THUMBNAILS || count as f32 * 9. > w {
      let tiles = FrameGrid::recording(view, 0, w, h * index.overview_aspect);
      return strip.children(Tile::progressive(&tiles).filter_map(frame));
    }
    let mut grid = FrameGrid::new(view, w, TAPE_THUMBNAILS - count);
    let x = |t| (view.fraction(t) as f32 * w).round();
    strip.children(visible.filter_map(|row| {
      let entry = &index.entries[row];
      let left = x(entry.span.start);
      let width = x(entry.span.end) - left;
      if width < 1. {
        return None;
      }
      let current = self.files.selected == Some(entry.file);
      let tiles = entry.frames(&mut grid, width, h);
      let file = &self.files.sources.items[entry.file];
      let marks = self.files.marked_range(file);
      Some(
        div()
          .absolute()
          .left(px(left))
          .w(px((width - 1.).max(1.)))
          .h_full()
          .overflow_hidden()
          .bg(rgb(if current { 0x265954 } else { 0x344656 }))
          .border_t_2()
          .border_color(rgb(if current { ACCENT } else { 0x607b91 }))
          .children(Tile::progressive(&tiles).filter_map(frame))
          .when(width >= 24., |d| {
            d.child(
              div()
                .absolute()
                .left_0()
                .bottom_0()
                .max_w(px(width - 1.))
                .overflow_hidden()
                .flex()
                .items_center()
                .gap_1()
                .px_1()
                .text_size(px(10.))
                .bg(gpui::rgba(if current { 0x184642eb } else { 0x10171fd6 }))
                .child(div().flex_none().child(format!("{:02}", row + 1)))
                .when(width >= 135., |d| d.child(source_label(&file.name))),
            )
          })
          .when_some(
            marks.filter(|range| {
              entry.position(range.end) > view.start() && entry.position(range.start) < view.end()
            }),
            |d, range| {
              let start = x(entry.position(range.start)) - left;
              let end = x(entry.position(range.end)) - left;
              d.child(
                div()
                  .absolute()
                  .left(px(start))
                  .bottom_0()
                  .w(px((end - start).max(1.)))
                  .h(px(3.))
                  .bg(rgb(ACCENT)),
              )
            },
          ),
      )
    }))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn file(dimensions: [u32; 2]) -> FileInfo {
    FileInfo {
      start_ms: 400,
      end_ms: 16400,
      dimensions,
      created_ms: None,
    }
  }

  #[test]
  fn mixed_aspects_use_the_same_time_scale_but_more_samples_for_portraits() {
    let mixed = Index::new([(0, "a", file([160, 90])), (1, "b", file([90, 160]))].into_iter());
    let wide = Index::new([(0, "a", file([160, 90])), (1, "b", file([160, 90]))].into_iter());
    assert_eq!(mixed.id, wide.id);
    assert_eq!(mixed.duration, wide.duration);
    assert!(mixed.overview_aspect < wide.overview_aspect);
    let mut view = Viewport::fit(mixed.duration);
    let mut grid = FrameGrid::new(view, 864., TAPE_THUMBNAILS - 2);
    let first = mixed.entries[0].frames(&mut grid, 432., 34.);
    let second = mixed.entries[1].frames(&mut grid, 432., 34.);
    assert!(second.len() > first.len() * 2);
    assert!(first.len() + second.len() <= TAPE_THUMBNAILS);
    for (i, tiles) in [first, second].iter().enumerate() {
      assert_eq!(tiles.iter().map(|tile| tile.width).sum::<f32>(), 432.);
      assert!(
        tiles
          .iter()
          .all(|tile| mixed.at(tile.source_ms).unwrap().0 == i)
      );
    }
    view.window_from(16_000, 16_000);
    let mut grid = FrameGrid::new(view, 864., TAPE_THUMBNAILS - 1);
    let zoomed = mixed.entries[1].frames(&mut grid, 864., 34.);
    assert!((35..=TAPE_THUMBNAILS).contains(&zoomed.len()));
    assert!(zoomed.iter().all(|t| mixed.at(t.source_ms).unwrap().0 == 1));
  }

  #[test]
  fn collapsed_portrait_recordings_reuse_their_shape_across_the_tape() {
    let index = Index::new((0..100).map(|i| (i, "file", file([90, 160]))));
    assert!((index.overview_aspect - 9. / 16.).abs() < 0.0001);
    let unknown = Index::new([(0, "unknown", file([0, 0]))].into_iter());
    assert_eq!(unknown.overview_aspect, 16. / 9.);
  }
}
