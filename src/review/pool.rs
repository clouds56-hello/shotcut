use super::*;
use crate::thumbnails::POOL_THUMBNAILS;
use gpui::{FontWeight, ObjectFit, RenderImage, img};
use std::{cell::Cell, rc::Rc, sync::Arc};

pub(super) const POOL_WIDTH: f32 = 302.;

const STRIP_ROW_HEIGHT: f32 = 136.;

// Odd counts reuse the poster as the middle tile. The toolbar and pool
// controls take more than one row of the full viewport, leaving room for
// partial rows. Allow an extra row for the virtual list's layout pass.
fn samples_per_row(aspect: f32, height: f32) -> usize {
  let target = if aspect >= 1.2 {
    3
  } else if aspect >= 0.8 {
    5
  } else {
    9
  };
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

  pub(super) fn media_pool(&self, cx: &mut Context<Self>) -> Div {
    let view = cx.entity();
    let filmstrips = self.panels.filmstrips;
    let id = if filmstrips { "pool-strips" } else { "clips" };
    let rows = uniform_list(id, self.visible.len(), move |range, window, cx| {
      let state = view.read(cx);
      range
        .filter_map(|row| {
          let &index = state.visible.get(row)?;
          let clip = &state.library.clips[index];
          let selected = state.selected == Some(index);
          let mut frames = state.pool_frames(clip, window, cx);
          let cursor = state.skim.fraction(index, clip);
          if let Some(frame) = state.skim.preview(index) {
            let fraction =
              (frame.source_ms - clip.start_ms) as f64 / (clip.end_ms - clip.start_ms) as f64;
            let at = ((frames.len() as f64 * fraction) as usize).min(frames.len() - 1);
            frames[at] = Some(frame.image.clone());
          }
          let label = state.skim.label(index);
          let slot = pool_thumbnail(
            &view,
            index,
            frames,
            cursor,
            filmstrips,
            !state.skim.disabled && state.source_dir.is_some(),
          );
          let weak = view.downgrade();
          Some(
            clip_row(clip, selected, slot, label, filmstrips).on_click(move |_, window, cx| {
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
          .flex_1()
          .on_click(cx.listener(move |view, _, _, cx| {
            view.usage = filter;
            view.filter(cx, false);
          }))
      });
    let scores = (0..=5u8).map(|score| {
      let value = (score != 0).then_some(score);
      let label = value.map_or("Any".into(), |n| n.to_string());
      button(("quality", score as usize), label, self.score == value)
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
      .w(px(POOL_WIDTH))
      .flex_none()
      .flex()
      .flex_col()
      .bg(rgb(PANEL))
      .border_r_1()
      .border_color(rgb(0x070809))
      .child(
        section_header("Media Pool")
          .gap_2()
          .child(
            div()
              .flex_1()
              .truncate()
              .text_color(rgb(MUTED))
              .child(count),
          )
          .child(
            button("skim", "Skim", !self.skim.disabled)
              .h(px(22.))
              .flex_none()
              .tooltip(|_, cx| {
                cx.new(|_| transport::Tip("Preview by moving across a thumbnail    S"))
                  .into()
              })
              .on_click(cx.listener(|view, _, window, cx| view.toggle_skim(window, cx))),
          )
          .child(
            button("pool-view", "Filmstrip", filmstrips)
              .h(px(22.))
              .flex_none()
              .tooltip(|_, cx| {
                cx.new(|_| transport::Tip("Switch between list and filmstrip    V"))
                  .into()
              })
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
          ),
      )
      .child(rows)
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

  fn pool_frames(&self, clip: &Clip, window: &Window, cx: &App) -> Vec<Option<Arc<RenderImage>>> {
    let source = self.source_dir.as_deref();
    let poster = self.thumbnails.get(source, clip, window, cx);
    if !self.panels.filmstrips {
      return vec![poster];
    }
    let Some(image) = poster else {
      return vec![None; 3];
    };
    let size = image.size(0);
    let count = samples_per_row(
      size.width.0 as f32 / size.height.0 as f32,
      f32::from(window.viewport_size().height),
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
  cursor: Option<f32>,
  filmstrips: bool,
  enabled: bool,
) -> Stateful<Div> {
  let width = if filmstrips { POOL_WIDTH - 25. } else { 92. };
  let ratio = (width - (frames.len() - 1) as f32) / frames.len() as f32 / 53.;
  let slot = div()
    .id("thumbnail")
    .relative()
    .flex_none()
    .w(px(width))
    .h(px(53.))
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
        .when_some(image, |tile, image| {
          tile.child(
            img(image)
              .size_full()
              .aspect_ratio(ratio)
              .object_fit(ObjectFit::Contain),
          )
        })
    }));
  if !enabled {
    return slot;
  }
  let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
  let at = {
    let bounds = bounds.clone();
    move |x: Pixels| {
      bounds
        .get()
        .map(|b| ((x - b.left()) / b.size.width.max(px(1.))).clamp(0., 1.))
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
          .inset_0()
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
        && let Some(fraction) = pointer(event.position.x)
      {
        let _ = hover.update(cx, |view, cx| view.skim_at(index, fraction, cx));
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
      if let Some(fraction) = at(event.position().x) {
        cx.stop_propagation();
        let _ = click.update(cx, |view, cx| {
          view.open_thumbnail(index, fraction, window, cx)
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
) -> Stateful<Div> {
  let duration = format!("{:.2}s", (clip.end_ms - clip.start_ms) as f64 / 1000.);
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
        .when(filmstrips, |info| info.w_full())
        .flex()
        .flex_col()
        .gap_1()
        .child(
          div()
            .flex()
            .items_center()
            .gap_1()
            .child(
              div()
                .flex_1()
                .min_w(px(0.))
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(if selected { ACCENT } else { TEXT }))
                .child(clip.source_file.clone()),
            )
            .child(
              div()
                .text_color(rgb(MUTED))
                .child(format!("{}/5", clip.image_quality.score)),
            ),
        )
        .child(div().truncate().child(clip.description.clone()))
        .child(
          div()
            .flex()
            .justify_between()
            .text_color(rgb(MUTED))
            .text_size(px(11.))
            .child(
              div()
                .truncate()
                .font_family("Menlo")
                .when(skim.is_some(), |label| label.text_color(rgb(ACCENT)))
                .child(skim.unwrap_or_else(|| format_time(clip.start_ms))),
            )
            .child(duration)
            .child(if clip.used_in.is_empty() {
              "Unused"
            } else {
              "Used"
            }),
        ),
    )
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_middle_tile_reuses_the_poster_in_every_layout() {
    let span = timeline::Span {
      start: 1200,
      end: 8765,
    };
    for aspect in [0.5625, 1., 1.333, 1.777] {
      for height in [540., 803., 1440., 2160., 4320.] {
        let count = samples_per_row(aspect, height);
        assert_eq!(count % 2, 1);
        assert_eq!(span.sample(count / 2, count), 4982);
        let rows = ((height - 190.) / STRIP_ROW_HEIGHT).ceil() as usize + 2;
        assert!((count - 1) * rows <= POOL_THUMBNAILS);
      }
    }
    assert_eq!(samples_per_row(16. / 9., 803.), 3);
    assert_eq!(samples_per_row(9. / 16., 803.), 9);
  }
}
