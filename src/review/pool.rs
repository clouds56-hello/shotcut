use super::skim::PoolPosition;
use super::*;
use crate::thumbnails::POOL_THUMBNAILS;
use gpui::{FontWeight, RenderImage};
use std::{cell::Cell, rc::Rc, sync::Arc};

const STRIP_ROW_HEIGHT: f32 = 150.;
const IMAGE_HEIGHT: f32 = 53.;
const ROW_INSETS: f32 = 25.;

struct Marker {
  start: f32,
  end: Option<f32>,
  selected: bool,
}

impl Marker {
  fn row(clip: &Clip, selected: Option<usize>) -> Vec<Self> {
    let span = timeline::Span {
      start: clip.start_ms,
      end: clip.end_ms,
    };
    clip
      .time_points
      .iter()
      .enumerate()
      .map(|(point, note)| Self {
        start: span.fraction(note.time_ms),
        end: note.end_ms.map(|end| span.fraction(end)),
        selected: selected == Some(point),
      })
      .collect()
  }

  fn hit(markers: &[Self], fraction: f32, width: f32) -> Option<usize> {
    // Give each square a usable hit area. A square takes precedence over
    // an overlapping duration bar, even with notes out of time order.
    let distance = |marker: &Self| (fraction - marker.start).abs();
    let nearest = |a: &Self, b: &Self| distance(a).total_cmp(&distance(b));
    markers
      .iter()
      .enumerate()
      .filter(|(_, marker)| distance(marker) * width <= 7.)
      .min_by(|(_, a), (_, b)| nearest(a, b))
      .or_else(|| {
        markers
          .iter()
          .enumerate()
          .filter(|(_, m)| m.start <= fraction && m.end.is_some_and(|end| fraction < end))
          .min_by(|(_, a), (_, b)| nearest(a, b))
      })
      .map(|(point, _)| point)
  }

  fn rail(markers: &[Self]) -> Div {
    div()
      .relative()
      .w_full()
      .h(px(14.))
      .flex_none()
      .child(
        div()
          .absolute()
          .top(px(7.))
          .w_full()
          .h(px(1.))
          .bg(rgb(BORDER)),
      )
      .children(markers.iter().map(|marker| {
        let color = if marker.selected { TEXT } else { ACCENT };
        div()
          .absolute()
          .top_0()
          .bottom_0()
          .left(relative(marker.start))
          .right(relative(1. - marker.end.unwrap_or(marker.start)))
          .when(marker.end.is_some(), |track| {
            track.child(
              div()
                .absolute()
                .top(px(6.))
                .w_full()
                .h(px(3.))
                .bg(rgb(color)),
            )
          })
          .child(
            div()
              .absolute()
              .top(px(4.))
              .ml(px(-3.))
              .size(px(7.))
              .rounded(px(1.))
              .bg(rgb(color)),
          )
      }))
  }
}

// Odd counts reuse the poster as the middle tile. The toolbar and pool
// controls take more than one row of the full viewport, leaving room for
// partial rows. Allow an extra row for the virtual list's layout pass.
fn samples_per_row(aspect: f32, height: f32, width: f32) -> usize {
  // The middle sample is the cached poster. Keep an odd count as the row
  // widens so the remaining tiles cover equal portions on either side.
  let desired = width / (aspect.clamp(0.5, 2.) * IMAGE_HEIGHT);
  let target = 1 + 2 * ((desired / 2.).floor() as usize).max(1);
  let rows = (height / STRIP_ROW_HEIGHT).ceil() as usize + 1;
  let pairs = POOL_THUMBNAILS / rows / 2;
  target.min(1 + 2 * pairs)
}

impl Review {
  pub(super) fn toggle_pool_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.scrub.is_some() || self.tape.dragging() {
      return;
    }
    self.clear_skim(cx);
    self.panels.show_pool();
    self.panels.filmstrips = !self.panels.filmstrips;
    self.scroll = UniformListScrollHandle::new();
    if let Some(row) = self.current_row() {
      self
        .scroll
        .scroll_to_item_strict(row, ScrollStrategy::Center);
    }
    self.focus_player(window, cx);
    cx.notify();
  }

  pub(super) fn media_pool(&self, width: u16, cx: &mut Context<Self>) -> Div {
    let view = cx.entity();
    let filmstrips = self.panels.filmstrips;
    let thumbnail_width = if filmstrips {
      f32::from(width) - ROW_INSETS
    } else {
      92.
    };
    let id = if filmstrips { "pool-strips" } else { "clips" };
    let rows = uniform_list(id, self.visible.len(), move |range, window, cx| {
      let state = view.read(cx);
      range
        .filter_map(|row| {
          let &index = state.visible.get(row)?;
          let clip = &state.library.clips[index];
          let selected = state.selected == Some(index);
          let mut frames = state.pool_frames(clip, thumbnail_width, window, cx);
          let cursor = state.skim.fraction(index, clip);
          if let Some(frame) = state.skim.preview(index) {
            let fraction =
              (frame.source_ms - clip.start_ms) as f64 / (clip.end_ms - clip.start_ms) as f64;
            let at = ((frames.len() as f64 * fraction) as usize).min(frames.len() - 1);
            frames[at] = Some(frame.image.clone());
          }
          let label = state.skim.label(index);
          let marker = state
            .skim
            .marker(index)
            .or(state.point_index.filter(|_| selected));
          let slot = pool_thumbnail(
            &view,
            index,
            frames,
            thumbnail_width,
            cursor,
            filmstrips.then(|| Marker::row(clip, marker)),
            !state.skim.disabled && state.source_dir.is_some() && clip.image_sha256.is_none(),
          );
          let slot = slot.children(state.library_uses.thumbnail(clip, thumbnail_width, false));
          let weak = view.downgrade();
          Some(
            clip_row(
              clip,
              selected,
              slot,
              label,
              filmstrips,
              state.flags.get(index),
              state.library_uses.label(clip),
            )
            .on_click(move |_, window, cx| {
              let _ = weak.update(cx, |view, cx| {
                view.clear_skim(cx);
                view.focus_player(window, cx);
                view.select(index, cx);
              });
            }),
          )
        })
        .collect()
    })
    .track_scroll(&self.scroll)
    .flex_1()
    .min_h(px(0.));

    let usage = Usage::OPTIONS
      .into_iter()
      .enumerate()
      .map(|(index, (filter, label))| {
        button(("usage", index), label, self.usage == filter)
          .role(gpui::Role::Button)
          .aria_label(format!("Filter by usage · {label}"))
          .flex_1()
          .on_click(cx.listener(move |view, _, _, cx| {
            view.usage = filter;
            view.filter(cx, false);
          }))
      });
    let scores = (0..=5u8).map(|score| {
      let value = (score != 0).then_some(score);
      let label = value.map_or("Any".into(), |n| n.to_string());
      button(
        ("quality", score as usize),
        label.clone(),
        self.score == value,
      )
      .role(gpui::Role::Button)
      .aria_label(format!("Filter by image quality · {label}"))
      .px_0()
      .w(px(if score == 0 { 37. } else { 33. }))
      .h(px(23.))
      .on_click(cx.listener(move |view, _, _, cx| {
        view.score = value;
        view.filter(cx, false);
      }))
    });
    let shown = self.visible.len();
    let total = self.library.clips.len();
    let count = if self.loading {
      "Loading…".into()
    } else if shown == total {
      format!("{total} clips")
    } else {
      format!("{shown} of {total}")
    };
    div()
      .w(px(f32::from(width)))
      .flex_none()
      .flex()
      .flex_col()
      .bg(rgb(PANEL))
      .border_r_1()
      .border_color(rgb(0x070809))
      .child(
        self
          .file_review_header(cx)
          .unwrap_or_else(|| {
            section_header("Media Pool").gap_2().child(
              div()
                .flex_1()
                .truncate()
                .text_color(rgb(MUTED))
                .child(count),
            )
          })
          .when(self.filters_active(cx) && !self.loading, |header| {
            header.child(self.clear_filters_button("reset-filters", cx))
          })
          .child(
            icon_button(
              "skim",
              Icon::Skim,
              !self.skim.disabled,
              "Skim across thumbnails to preview    S",
            )
            .on_click(cx.listener(|view, _, window, cx| view.toggle_skim(window, cx))),
          )
          .child(
            icon_button(
              "pool-view",
              Icon::Filmstrip,
              filmstrips,
              "Switch between list and filmstrip    V",
            )
            .on_click(cx.listener(|view, _, window, cx| view.toggle_pool_view(window, cx))),
          ),
      )
      .child(
        div()
          .flex()
          .flex_col()
          .flex_none()
          .gap_2()
          .p_3()
          .border_b_1()
          .border_color(rgb(BORDER))
          .child(self.search.clone())
          .child(div().flex().gap_1().children(usage))
          .child(
            div()
              .flex()
              .items_center()
              .gap_1()
              .text_color(rgb(MUTED))
              .child(div().flex_1().child("Quality"))
              .children(scores),
          )
          .child(self.flag_filter_bar(cx)),
      )
      .child(rows)
      .children(self.saved_edit_picker(cx))
      .child(self.pick_summary(cx))
      .when(!self.library.errors.is_empty(), |pool| {
        pool.child(
          div()
            .py_2()
            .px_3()
            .text_color(rgb(0xf2ba8d))
            .child(format!("{} unreadable files", self.library.errors.len())),
        )
      })
  }

  fn pool_frames(
    &self,
    clip: &Clip,
    width: f32,
    window: &Window,
    cx: &App,
  ) -> Vec<Option<Arc<RenderImage>>> {
    let source = self.source_dir.as_deref();
    let poster = self.thumbnails.get(source, clip, window, cx);
    if !self.panels.filmstrips || clip.image_sha256.is_some() {
      return vec![poster];
    }
    let Some(image) = poster else {
      return vec![None; 3];
    };
    let size = image.size(0);
    let count = samples_per_row(
      size.width.0 as f32 / size.height.0 as f32,
      f32::from(window.viewport_size().height),
      width,
    );
    let span = timeline::Span {
      start: clip.start_ms,
      end: clip.end_ms,
    };
    self
      .thumbnails
      .strip(source, clip, count, |i| span.sample(i, count), window, cx)
  }
}

fn pool_thumbnail(
  view: &Entity<Review>,
  index: usize,
  frames: Vec<Option<Arc<RenderImage>>>,
  width: f32,
  cursor: Option<f32>,
  markers: Option<Vec<Marker>>,
  enabled: bool,
) -> Stateful<Div> {
  let images = div()
    .relative()
    .flex_none()
    .w(px(width))
    .h(px(IMAGE_HEIGHT))
    .bg(rgb(0x101214))
    .overflow_hidden()
    .rounded(px(2.))
    .flex()
    .gap(px(1.))
    .children(frames.into_iter().map(|image| {
      div()
        .flex_1()
        .min_w(px(0.))
        .h_full()
        .overflow_hidden()
        .when_some(image, |tile, image| tile.child(fitted_frame(image)))
    }));
  let slot = div()
    .id("thumbnail")
    .relative()
    .w(px(width))
    .flex_none()
    .flex()
    .flex_col()
    .child(images)
    .when_some(markers.as_deref(), |slot, markers| {
      slot.child(Marker::rail(markers))
    });
  if !enabled && markers.is_none() {
    return slot;
  }
  let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
  let at = {
    let bounds = bounds.clone();
    let markers = Rc::new(markers.unwrap_or_default());
    move |position: gpui::Point<Pixels>| {
      let b = bounds.get()?;
      let fraction = ((position.x - b.left()) / b.size.width.max(px(1.))).clamp(0., 1.);
      if position.y >= b.top() + px(IMAGE_HEIGHT)
        && let Some(point) = Marker::hit(&markers, fraction, f32::from(b.size.width))
      {
        return Some(PoolPosition::Marker(point));
      }
      enabled.then_some(PoolPosition::Time(fraction))
    }
  };
  let pointer = at.clone();
  let hover = view.downgrade();
  let leave = view.downgrade();
  let click = view.downgrade();
  slot
    .child(
      canvas(move |b, _, _| bounds.set(Some(b)), |_, (), _, _| {})
        .absolute()
        .size_full(),
    )
    .when_some(cursor, |slot, position| {
      slot.child(
        div()
          .absolute()
          .top_0()
          .w_full()
          .h(px(IMAGE_HEIGHT))
          .border_b_2()
          .border_color(rgb(ACCENT))
          .child(
            div()
              .absolute()
              .left(relative(position))
              .ml(px(-1.))
              .h_full()
              .w(px(2.))
              .bg(rgb(PLAYHEAD)),
          ),
      )
    })
    .on_mouse_move(move |event, _, cx| {
      if event.pressed_button.is_none()
        && let Some(position) = pointer(event.position)
      {
        let _ = hover.update(cx, |view, cx| view.skim_at(index, position, cx));
      }
    })
    .on_hover(move |over, _, cx| {
      if !*over {
        let _ = leave.update(cx, |view, cx| {
          if view.skim.hovering(index) {
            view.clear_skim(cx);
          }
        });
      }
    })
    .on_click(move |event, window, cx| {
      if let Some(position) = at(event.position()) {
        cx.stop_propagation();
        let _ = click.update(cx, |view, cx| {
          view.open_thumbnail(index, position, window, cx)
        });
      }
    })
}

fn clip_row(
  clip: &Clip,
  selected: bool,
  slot: Stateful<Div>,
  skim: Option<String>,
  filmstrips: bool,
  flag: Option<crate::decisions::Decision>,
  usage: String,
) -> Stateful<Div> {
  let image = clip.image_sha256.is_some();
  let quality = clip.reviewed_quality();
  div()
    .id(SharedString::from(clip.segment_id.clone()))
    .w_full()
    .cursor_pointer()
    .flex()
    .px_3()
    .when_else(
      filmstrips,
      |row| row.flex_col().h(px(STRIP_ROW_HEIGHT)).py_2().gap_1(),
      |row| row.items_center().gap_3().h(px(79.)),
    )
    .border_b_1()
    .border_color(rgb(0x101214))
    .bg(rgb(if selected { SELECTED } else { PANEL }))
    .when(!selected, |row| row.hover(|style| style.bg(rgb(RAISED))))
    .child(slot)
    .child(
      div()
        .flex_1()
        .min_w(px(0.))
        .id("clip-label")
        .tooltip(hint(format!("{}\n{}", clip.source_file, clip.description)))
        .when(filmstrips, |info| info.w_full())
        .flex()
        .flex_col()
        .gap_1()
        .child(
          div()
            .flex()
            .items_center()
            .gap_1()
            .when(image, |row| {
              row.child(Icon::Image.glyph(ACCENT).size(px(14.)))
            })
            .child(
              source_label(&clip.source_file)
                .flex_1()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(if selected { ACCENT } else { TEXT })),
            )
            .when_some(flag, |row, flag| row.child(flag.badge()))
            .when_some(quality, |row, q| {
              row.child(div().text_color(rgb(MUTED)).child(format!("{}/5", q.score)))
            }),
        )
        .child(
          div()
            .truncate()
            .child(if image && clip.description == clip.source_file {
              if quality.is_none() {
                "Still image · Unrated"
              } else {
                "Still image"
              }
              .to_owned()
            } else {
              clip.description.clone()
            }),
        )
        .child(
          div()
            .flex()
            .justify_between()
            .text_color(rgb(MUTED))
            .text_size(px(11.))
            .when(!image, |row| {
              row
                .child(
                  div()
                    .truncate()
                    .font_family("Menlo")
                    .when(skim.is_some(), |label| label.text_color(rgb(ACCENT)))
                    .child(skim.unwrap_or_else(|| format_time(clip.start_ms))),
                )
                .child(format!(
                  "{:.2}s",
                  (clip.end_ms - clip.start_ms) as f64 / 1000.
                ))
            })
            .child(usage),
        ),
    )
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn marker_squares_win_over_overlapping_ranges_and_retain_note_indices() {
    let marker = |start, end| Marker {
      start,
      end,
      selected: false,
    };
    let markers = [
      marker(0.6, None),
      marker(0.2, Some(0.8)),
      marker(0.4, Some(0.7)),
      marker(0.61, None),
      marker(0.6, None),
    ];
    assert_eq!(Marker::hit(&markers, 0.3, 277.), Some(1));
    assert_eq!(Marker::hit(&markers, 0.5, 277.), Some(2));
    assert_eq!(Marker::hit(&markers, 0.6, 277.), Some(0));
    assert_eq!(Marker::hit(&markers, 0.609, 277.), Some(3));
    assert_eq!(Marker::hit(&markers, 0.7, 277.), Some(1));
    assert_eq!(Marker::hit(&markers, 0.8, 277.), None);
    assert_eq!(Marker::hit(&[], 0.1, 277.), None);
    assert_eq!(Marker::hit(&markers, 0.58, 277.), Some(0));
    assert_eq!(Marker::hit(&markers, 0.58, 570.), Some(2));
  }

  #[test]
  fn the_middle_tile_reuses_the_poster_in_every_layout() {
    let span = timeline::Span {
      start: 1200,
      end: 8765,
    };
    for aspect in [0.5625, 1., 1.333, 1.777] {
      for height in [540., 803., 1440., 2160., 4320.] {
        let count = samples_per_row(aspect, height, 615.);
        assert_eq!(count % 2, 1);
        assert_eq!(span.sample(count / 2, count), 4982);
        let rows = ((height - 190.) / STRIP_ROW_HEIGHT).ceil() as usize + 2;
        assert!((count - 1) * rows <= POOL_THUMBNAILS);
      }
    }
    assert_eq!(samples_per_row(16. / 9., 803., 277.), 3);
    assert_eq!(samples_per_row(9. / 16., 803., 277.), 9);
  }
}
