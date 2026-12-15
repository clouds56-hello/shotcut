//! One virtualized list for both source layouts. The picture area maps
//! to the complete recording or to its marked range in the Marked tab.
use super::order::Field;
use super::view::size_label;
use super::*;
use crate::thumbnails::FileInfo;
use gpui::{ObjectFit, img};
use std::rc::Rc;

impl Mode {
  pub(super) fn other(self) -> Self {
    match self {
      Self::List => Self::Grid,
      Self::Grid => Self::List,
    }
  }
  pub(in crate::review) fn columns(self, width: u16, preferred: grid::Columns) -> usize {
    match self {
      Self::List => 1,
      Self::Grid => preferred.resolved(grid::Pool::Files, width),
    }
  }
}

#[derive(Clone, Copy)]
pub(super) enum ScrollRequest {
  First,
  Center(usize),
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Layout {
  grid: bool,
  width: u16,
  columns: usize,
  tile: f32,
  image_width: f32,
  image_height: f32,
}

impl Layout {
  fn new(mode: Mode, width: u16, preferred: grid::Columns) -> Self {
    let columns = mode.columns(width, preferred);
    let grid = mode == Mode::Grid;
    let tile = ((f32::from(width) - 1.) / columns as f32).floor();
    let image_width = if grid { tile - 12. } else { 72. };
    let image_height = (image_width * 9. / 16.).round();
    Self {
      grid,
      width,
      columns,
      tile,
      image_width,
      image_height,
    }
  }

  fn row_height(self) -> f32 {
    if !self.grid {
      56.
    } else {
      self.image_height + 52.
    }
  }
}

impl Browser {
  pub(super) fn reveal(&self) {
    self.scroll_request.set(None);
    if let Some(layout) = self.layout.get()
      && let Some(row) = self.row()
    {
      self
        .scroll
        .scroll_to_item(row / layout.columns, ScrollStrategy::Nearest);
    }
  }

  pub(in crate::review) fn drawn_rows(&self, width: u16) -> Option<grid::Visible> {
    let layout = self.layout.get()?;
    if !self.active() || width == 0 || layout != Layout::new(self.mode, width, self.grid_columns) {
      return None;
    }
    grid::Visible::read(
      &self.scroll,
      layout.columns,
      layout.row_height(),
      self.visible_count(),
    )
  }

  fn reflow(&self, layout: Layout) {
    let previous = self.layout.replace(Some(layout));
    if let Some(request) = self.scroll_request.get()
      && !self.sorting_files()
    {
      self.scroll_request.set(None);
      let target = match request {
        ScrollRequest::First => Some((0, ScrollStrategy::Top)),
        ScrollRequest::Center(i) => self
          .row_by_file
          .get(&i)
          .map(|row| (row / layout.columns, ScrollStrategy::Center)),
      };
      if let Some((row, strategy)) = target {
        if !self.visible.is_empty() {
          self.scroll.scroll_to_item_strict(row, strategy);
        }
        return;
      }
    }
    match previous {
      Some(previous)
        if previous.columns != layout.columns || previous.row_height() != layout.row_height() =>
      {
        if let Some(visible) = grid::Visible::read(
          &self.scroll,
          previous.columns,
          previous.row_height(),
          self.visible_count(),
        ) {
          let anchor = if previous.grid && layout.grid {
            self.row()
          } else {
            None
          };
          visible.restore(&self.scroll, layout.columns, anchor);
        }
      }
      None => self.scroll.scroll_to_item_strict(
        self.row().unwrap_or(0) / layout.columns,
        ScrollStrategy::Center,
      ),
      _ => {}
    }
  }
}

fn duration_label(info: FileInfo) -> String {
  let seconds = ((info.end_ms - info.start_ms) / 1000).max(1);
  if seconds >= 3600 {
    format!(
      "{}:{:02}:{:02}",
      seconds / 3600,
      seconds / 60 % 60,
      seconds % 60
    )
  } else {
    format!("{}:{:02}", seconds / 60, seconds % 60)
  }
}

fn marked_duration(ms: u64) -> String {
  if ms < 60_000 {
    format!("{}s", ms as f64 / 1000.)
  } else if ms < 3_600_000 {
    format_time(ms)
      .trim_end_matches('0')
      .trim_end_matches('.')
      .to_owned()
  } else {
    format!(
      "{}:{:02}:{:02}",
      ms / 3_600_000,
      ms / 60_000 % 60,
      ms / 1_000 % 60
    )
  }
}

pub(super) fn range_badge(range: &Range<u64>) -> Div {
  div()
    .flex_none()
    .h(px(16.))
    .rounded(px(2.))
    .flex()
    .items_center()
    .gap(px(2.))
    .px(px(3.))
    .bg(rgb(ACCENT))
    .text_color(rgb(BASE))
    .child(Icon::MarkRange.glyph(BASE).size(px(12.)))
    .child(
      div()
        .font_family("Menlo")
        .text_size(px(10.))
        .child(marked_duration(range.end - range.start)),
    )
}

impl Review {
  pub(in crate::review) fn set_file_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
    if mode == self.files.mode {
      return;
    }
    self.clear_skim(cx);
    self.files.sort_open = false;
    self.files.mode = mode;
    // Let reflow keep the top recording when changing list density.
    cx.notify();
  }

  pub(super) fn reveal_file(
    &mut self,
    name: Option<&str>,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if !self.files.active() {
      return Err("Open Files before revealing a recording.".into());
    }
    let file = match name {
      Some(name) => self.files.find(name).ok_or("Unknown source file.")?,
      None => self.files.selected.ok_or("Open a recording first.")?,
    };
    self.clear_skim(cx);
    self.files.sort_open = false;
    self.panels.show_pool();
    if !self.files.row_by_file.contains_key(&file) {
      self.reset_file_filters(cx);
    }
    self
      .files
      .scroll_request
      .set(Some(ScrollRequest::Center(file)));
    cx.notify();
    Ok(())
  }

  pub(in crate::review) fn file_position_button(
    &self,
    current: Option<usize>,
    total: usize,
    cx: &Context<Self>,
  ) -> Option<Stateful<Div>> {
    let file = self.files.selected()?;
    let action = if self.files.row().is_some() {
      "Reveal in Files"
    } else {
      "Clear filters and reveal in Files"
    };
    let position = current.map_or_else(|| "–".to_owned(), |row| (row + 1).to_string());
    let button = icon_button(
      "reveal-file",
      Icon::Locate,
      false,
      format!("{action}    {}", file.name),
    )
    .w_auto()
    .px(px(2.))
    .gap_1()
    .child(
      div()
        .text_color(rgb(MUTED))
        .child(format!("{position} / {total}")),
    )
    .on_click(cx.listener(|v, _, w, cx| {
      let result = v.reveal_file(None, cx);
      v.finish_navigation(result, w, cx);
    }));
    #[cfg(feature = "visual-tests")]
    let button = button.when(self.offscreen, |b| {
      b.child(self.measure_file_button(control::FileButton::RevealFile, 0))
    });
    Some(button)
  }

  pub(super) fn file_pool_header(&self, width: u16, cx: &Context<Self>) -> Div {
    let mode = |id: &'static str, icon, mode, label: &'static str| {
      icon_button(id, icon, self.files.mode == mode, label).on_click(cx.listener(
        move |v, _, w, cx| {
          v.set_file_mode(mode, cx);
          v.focus_player(w, cx);
        },
      ))
    };
    section_header(if width < 346 { "Files" } else { "Source Files" })
      .gap_1()
      .px_2()
      .child(
        div()
          .flex_1()
          .min_w(px(0.))
          .truncate()
          .text_color(rgb(MUTED))
          .child(self.files.visible_count().to_string()),
      )
      .child(
        div()
          .flex()
          .items_center()
          .gap(px(2.))
          .when(
            self.files.mode == Mode::Grid && grid::Pool::Files.fits_header(width),
            |d| d.child(self.grid_control(grid::Pool::Files, width, cx)),
          )
          .child(self.file_sort_button(width, cx))
          .when(
            self.files.scope != Scope::All
              || self.files.usage != Usage::All
              || !self.file_search.read(cx).query().is_empty(),
            |d| {
              d.child(
                icon_button(
                  "reset-file-filters",
                  Icon::ClearFilters,
                  true,
                  "Clear search and all recording filters",
                )
                .on_click(cx.listener(|v, _, w, cx| {
                  v.reset_file_filters(cx);
                  v.focus_player(w, cx);
                })),
              )
            },
          )
          .child(
            icon_button(
              "skim-files",
              Icon::Skim,
              !self.skim.disabled,
              "Skim across thumbnails to preview    S",
            )
            .on_click(cx.listener(|v, _, w, cx| v.toggle_skim(w, cx))),
          )
          .child(mode(
            "file-grid",
            Icon::Grid,
            Mode::Grid,
            "Thumbnail view    V",
          ))
          .child(mode("file-list", Icon::List, Mode::List, "List view    V")),
      )
  }

  pub(super) fn file_rows(&self, width: u16, cx: &Context<Self>) -> impl IntoElement + use<> {
    let entity = cx.entity();
    let layout = Layout::new(self.files.mode, width, self.files.grid_columns);
    let columns = layout.columns;
    self.files.reflow(layout);
    uniform_list(
      ("source-files", columns),
      self.files.visible_count().div_ceil(columns),
      move |range, window, cx| {
        let state = entity.read(cx);
        range
          .map(|line| {
            let first = line * columns;
            div()
              .w_full()
              .flex()
              .children((first..first + columns).filter_map(|row| {
                let &index = state.files.visible.get(row)?;
                state.file_tile(index, layout, window, cx, &entity)
              }))
          })
          .collect()
      },
    )
    .track_scroll(&self.files.scroll)
    .flex_1()
    .min_h(px(0.))
  }

  fn file_tile(
    &self,
    i: usize,
    layout: Layout,
    window: &Window,
    cx: &App,
    entity: &Entity<Self>,
  ) -> Option<Stateful<Div>> {
    let file = self.files.sources.items.get(i)?;
    let selected = self.files.selected == Some(i);
    let grid = layout.grid;
    let dense = grid && layout.image_width < 122.;
    let info = file
      .path
      .as_deref()
      .and_then(|path| self.thumbnails.file_info(path));
    let range = self.files.preview_range(file);
    let span = range
      .map(|r| timeline::Span {
        start: r.start,
        end: r.end,
      })
      .or_else(|| {
        info.map(|m| timeline::Span {
          start: m.start_ms,
          end: m.end_ms,
        })
      });
    let frame = self.skim.file_preview(i);
    let picture = frame.map(|f| f.image.clone()).or_else(|| {
      self
        .thumbnails
        .file_poster(file.path.as_deref()?, range, window, cx)
    });
    let marker = self.files.marked_range(file);
    let shots = self.files.uses.get(&file.name);
    let usage = match shots {
      Some(shots) if shots.is_empty() => "Tagged as used".to_owned(),
      Some(shots) => format!(
        "{} in working timelines",
        projects::shot_count_label(shots.len())
      ),
      None => "Unused".to_owned(),
    };
    let cursor = self.skim.file_target().filter(|(index, _)| *index == i);
    // On very small tiles, the two top badges would overlap. Use
    // the duration corner for a marked length until the pointer scrubs.
    let bottom_mark = dense && marker.is_some() && shots.is_some();
    let badge = if let Some((_, t)) = cursor {
      Some(if self.skim.failed() {
        "Unavailable".into()
      } else {
        format_time(t)
      })
    } else {
      info.filter(|_| grid && !bottom_mark).map(duration_label)
    };
    let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
    let point = {
      let bounds = bounds.clone();
      move |x: Pixels| {
        let b = bounds.get()?;
        let span = span?;
        let fraction = ((x - b.left()) / b.size.width.max(px(1.))).clamp(0., 1.);
        Some(skim::source_time(span.start, span.end, fraction))
      }
    };
    let hover = entity.downgrade();
    let leave = hover.clone();
    let pick = hover.clone();
    let open = hover.clone();
    let generation = (self.load_generation, self.files.rows_generation);
    let current = move |v: &Review| {
      v.files.active()
        && (v.load_generation, v.files.rows_generation) == generation
        && v.files.layout.get() == Some(layout)
        && !v.loading
    };
    let photo = div()
      .id(("file-thumbnail", i))
      .relative()
      .flex_none()
      .w(px(layout.image_width))
      .h(px(layout.image_height))
      .bg(rgb(BASE))
      .overflow_hidden()
      .when_some(picture, |d, p| {
        d.child(img(p).size_full().object_fit(ObjectFit::Cover))
      })
      .when_some(shots, |d, shots| {
        let d = if shots.is_empty() {
          d.child(projects::usage_badge(0))
        } else {
          d.child(self.shot_count_button(i, shots.len(), entity, current))
        };
        d.when_some(span, |d, span| {
          d.children(projects::retained_strip(
            span,
            layout.image_width,
            shots.iter().map(|s| &s.placement.retained),
          ))
        })
      })
      .when_some(badge, |d, time| {
        d.child(
          div()
            .absolute()
            .bottom(px(3.))
            .right(px(2.))
            .text_size(px(10.))
            .font_family("Menlo")
            .text_color(rgb(TEXT))
            .px_1()
            .rounded(px(2.))
            .bg(gpui::rgba(0x090b0edb))
            .child(time),
        )
      })
      .when_some(marker, |d, m| {
        let (start, end) = span.map_or((0., 1.), |s| (s.fraction(m.start), s.fraction(m.end)));
        d.when(grid && !bottom_mark, |d| {
          d.child(range_badge(m).absolute().top(px(6.)).left(px(2.)))
        })
        .when(bottom_mark && cursor.is_none(), |d| {
          d.child(range_badge(m).absolute().bottom(px(4.)).left(px(2.)))
        })
        .child(
          div()
            .absolute()
            .bottom_0()
            .left(relative(start))
            .right(relative(1. - end))
            .min_w(px(4.))
            .h(px(3.))
            .bg(rgb(ACCENT)),
        )
      })
      .when_some(
        cursor
          .zip(span)
          .filter(|((_, t), s)| (s.start..s.end).contains(t)),
        |d, ((_, at), span)| {
          d.child(
            div()
              .absolute()
              .left(relative(span.fraction(at)))
              .ml(px(-1.))
              .top_0()
              .bottom_0()
              .w(px(2.))
              .bg(rgb(PLAYHEAD)),
          )
        },
      )
      .when(!self.skim.disabled && span.is_some(), |d| {
        let at = point.clone();
        d.child(
          canvas(move |b, _, _| bounds.set(Some(b)), |_, (), _, _| {})
            .absolute()
            .size_full(),
        )
        .on_mouse_move(move |e, _, cx| {
          if e.pressed_button.is_none()
            && let Some(t) = at(e.position.x)
          {
            let _ = hover.update(cx, |v, cx| {
              if current(v) {
                let _ = v.skim_file(i, t, false, cx);
              }
            });
          }
        })
        .on_hover(move |over, _, cx| {
          if !*over {
            let _ = leave.update(cx, |v, cx| {
              if !v.skim.pinned()
                && !v.skim.on_file_tape()
                && v.skim.file_target().is_some_and(|(index, _)| index == i)
              {
                v.clear_skim(cx);
              }
            });
          }
        })
        .on_click(move |e, w, cx| {
          if let Some(at) = point(e.position().x) {
            cx.stop_propagation();
            let _ = pick.update(cx, |v, cx| {
              if !current(v) {
                return;
              }
              let result = v.open_files(Some((i, Some(at))), cx);
              v.finish_navigation(result, w, cx);
            });
          }
        })
      });
    // Keep the take number at the end of long camera names legible.
    // The full filename is always available in the tooltip and inspector.
    let name = if dense && file.name.chars().count() > 12 {
      file
        .name
        .rsplit_once('.')
        .map_or(file.name.as_str(), |(stem, _)| stem)
    } else {
      &file.name
    };
    let title = source_label(name)
      .text_color(rgb(if selected { ACCENT } else { TEXT }))
      .when(dense, |d| d.text_size(px(11.)));
    let width = layout.width;
    let date = info.and_then(columns::created);
    let detail = if file.path.is_none() {
      "Offline".to_owned()
    } else if matches!(self.files.sort.by, Field::Created | Field::FilenameTime)
      && (grid || !self.files.sort.by.shown(width))
    {
      let value = if self.files.sort.by == Field::FilenameTime {
        &file.filename_time
      } else {
        &date
      };
      let stamp = value.as_deref().unwrap_or("–");
      if dense {
        stamp
          .split_once('-')
          .map_or(stamp, |(_, rest)| rest)
          .to_owned()
      } else {
        stamp.to_owned()
      }
    } else if dense {
      if self.files.sort.by == Field::Size {
        size_label(file)
      } else {
        count_label(file.clips.len())
      }
    } else if grid || !Field::Size.shown(width) {
      format!("{}  ·  {}", size_label(file), count_label(file.clips.len()))
    } else if !Field::Clips.shown(width) {
      count_label(file.clips.len())
    } else {
      info.map_or_else(String::new, |m| {
        format!("{} × {}", m.dimensions[0], m.dimensions[1])
      })
    };
    let summary = div()
      .text_size(px(if dense { 10. } else { 11. }))
      .text_color(rgb(if file.path.is_none() {
        TRANSITION
      } else {
        MUTED
      }))
      .truncate()
      .child(detail);
    let date_tip = date.map_or_else(String::new, |d| format!("\nCreated   {d} UTC"));
    let name_tip = file
      .filename_time
      .as_ref()
      .map_or_else(String::new, |t| format!("\nFilename time   {t}"));
    let info_label = info.map_or_else(String::new, |m| {
      format!(
        "   ·   {} × {}   ·   {}",
        m.dimensions[0],
        m.dimensions[1],
        format_time(m.end_ms - m.start_ms)
      )
    });
    let mark_label = marker.map_or_else(String::new, |m| {
      format!(
        "   ·   Marked {} – {}",
        format_time(m.start),
        format_time(m.end)
      )
    });
    let tile = div()
      .id(("source-file", i))
      .role(gpui::Role::Button)
      .aria_label(format!("{}  ·  {usage}{mark_label}", file.name))
      .cursor_pointer()
      .flex()
      .overflow_hidden()
      .border_b_1()
      .border_color(rgb(BASE))
      .bg(rgb(if selected { SELECTED } else { PANEL }))
      .hover(|d| d.bg(rgb(if selected { 0x2b5151 } else { RAISED })))
      .tooltip(hint(format!(
        "{}   ·   {}   ·   {}{info_label}{date_tip}{name_tip}\n{usage}{mark_label}",
        file.name,
        size_label(file),
        count_label(file.clips.len())
      )))
      .when_else(
        grid,
        |d| {
          d.flex_col()
            .w(px(layout.tile))
            .h(px(layout.row_height()))
            .p(px(6.))
            .gap(px(2.))
            .border_r_1()
        },
        |d| d.w_full().h(px(layout.row_height())).pl_2().items_center(),
      )
      .child(photo)
      .child(
        div()
          .flex()
          .flex_col()
          .when(!grid, |d| d.px_2())
          .gap(px(if grid { 0. } else { 4. }))
          .min_w(px(0.))
          .flex_1()
          .child(
            div()
              .flex()
              .items_center()
              .min_w(px(0.))
              .gap_1()
              .child(title.flex_1())
              .when(self.files.file_tape_range(i).is_some(), |d| {
                let frame = entity.downgrade();
                let button = icon_button(
                  ("frame-file", i),
                  Icon::ZoomFrames,
                  false,
                  format!("Frame on File Tape    {}", file.name),
                )
                .w(px(20.))
                .h(px(17.))
                .occlude()
                .on_click(move |_, w, cx| {
                  cx.stop_propagation();
                  let _ = frame.update(cx, |v, cx| {
                    if current(v) {
                      let name = v.files.sources.items[i].name.clone();
                      let _ = v.set_file_tape_window(Some(&name), None, None, None, cx);
                      v.focus_player(w, cx);
                    }
                  });
                });
                #[cfg(feature = "visual-tests")]
                let button = button.when(self.offscreen, |b| {
                  b.child(self.measure_file_button(control::FileButton::FrameFile, i))
                });
                d.child(button)
              }),
          )
          .child(summary),
      )
      .when(!grid, |d| d.children(self.file_cells(file, info, width)));
    Some(tile.on_click(move |_, w, cx| {
      let _ = open.update(cx, |v, cx| {
        if !current(v) {
          return;
        }
        let result = v.open_files(Some((i, None)), cx);
        v.finish_navigation(result, w, cx);
      });
    }))
  }

  pub(in crate::review) fn file_skim_caption(
    &self,
    index: usize,
    at: u64,
    cx: &Context<Self>,
  ) -> Div {
    let mut bar = div()
      .flex_none()
      .flex()
      .items_center()
      .h(px(40.))
      .px_2()
      .gap_2()
      .bg(rgb(SELECTED));
    if let Some(file) = self.files.sources.items.get(index) {
      let message = self
        .file_clip_at(file, at)
        .map(|i| &self.library.clips[i])
        .map_or_else(
          || count_label(file.clips.len()),
          |clip| clip.description.clone(),
        );
      bar = bar
        .children(self.files.file_tape_label(index, ACCENT, false))
        .child(div().flex_1().min_w(px(0.)).truncate().child(message));
      // A pointer preview disappears as soon as it leaves the thumbnail.
      if !self.skim.pinned() {
        return bar;
      }
      bar = bar
        .child(
          icon_button(
            "open-file-skim",
            Icon::OpenVersion,
            false,
            "Open recording at the preview frame",
          )
          .on_click(cx.listener(move |v, _, w, cx| {
            if !v.skim.pinned() || v.skim.file_preview(index).is_none_or(|f| f.source_ms != at) {
              return;
            }
            let result = v.open_files(Some((index, Some(at))), cx);
            v.finish_navigation(result, w, cx);
          })),
        )
        .child(
          icon_button(
            "end-file-skim",
            Icon::Close,
            false,
            "Return to the loaded frame    Esc",
          )
          .on_click(cx.listener(|v, _, _, cx| v.clear_skim(cx))),
        );
    }
    bar
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn marked_durations_preserve_frame_length_for_short_actions() {
    assert_eq!(marked_duration(33), "0.033s");
    assert_eq!(marked_duration(1835), "1.835s");
    assert_eq!(marked_duration(4300), "4.3s");
    assert_eq!(marked_duration(15000), "15s");
    assert_eq!(marked_duration(60000), "01:00");
    assert_eq!(marked_duration(65_934), "01:05.934");
    assert_eq!(marked_duration(3_721_000), "1:02:01");
  }

  #[test]
  fn grid_rows_never_overflow_the_panel_or_change_list_density() {
    for width in 292..=640 {
      let grid = Layout::new(Mode::Grid, width, grid::Columns::default());
      assert!(grid.columns >= 2);
      assert!(grid.tile * grid.columns as f32 <= f32::from(width) - 1.);
      assert!(grid.image_width >= 125.);
      for count in 0..=grid::MAX_COLUMNS {
        let preference = grid::Columns::try_from(count).unwrap();
        let tiles = Layout::new(Mode::Grid, width, preference);
        let list = Layout::new(Mode::List, width, preference);
        assert!(tiles.grid && tiles.image_width >= 79.);
        assert!(!list.grid);
        assert_eq!(list.columns, 1);
        assert_eq!(list.row_height(), 56.);
        if count == 1 {
          assert_eq!(tiles.columns, 1);
          assert!(tiles.row_height() > list.row_height());
        }
      }
    }
  }
}
