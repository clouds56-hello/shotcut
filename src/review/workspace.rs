use super::*;
use gpui::{FontWeight, ObjectFit, RenderImage, img};
use std::{cell::Cell, rc::Rc, sync::Arc};

const POOL_WIDTH: f32 = 302.;
const INSPECTOR_WIDTH: f32 = 250.;

pub(super) struct Panels {
  pool: bool,
  inspector: bool,
  prefer_inspector: bool,
  pub(super) cinema: bool,
}

impl Default for Panels {
  fn default() -> Self {
    Self {
      pool: true,
      inspector: true,
      prefer_inspector: false,
      cinema: false,
    }
  }
}

impl Panels {
  pub(super) fn show_pool(&mut self) {
    self.pool = true;
    self.prefer_inspector = false;
    self.cinema = false;
  }

  fn visible(&self, width: Pixels) -> (bool, bool) {
    if self.cinema {
      return (false, false);
    }
    if width < px(POOL_WIDTH + INSPECTOR_WIDTH + 476.) && self.pool && self.inspector {
      return (!self.prefer_inspector, self.prefer_inspector);
    }
    (self.pool, self.inspector)
  }
}

impl Review {
  pub(super) fn toggle_cinema(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.scrub.is_some() || self.tape.dragging() {
      return;
    }
    self.panels.cinema = !self.panels.cinema;
    self.focus_player(window, cx);
    cx.notify();
  }

  fn toolbar(&self, pool: bool, inspector: bool, cx: &mut Context<Self>) -> Div {
    let source = self.source_dir.as_ref().map_or_else(
      || "Choose source".to_string(),
      |dir| format!("Media   {}", folder_name(dir)),
    );
    div()
      .flex()
      .items_center()
      .h(px(42.))
      .flex_none()
      .px_2()
      .gap_1()
      .bg(rgb(PANEL))
      .border_b_1()
      .border_color(rgb(0x08090a))
      .child(button("pool", "Media Pool", pool).on_click(cx.listener(
        move |view, _, window, cx| {
          if pool {
            view.panels.pool = false;
          } else {
            view.panels.show_pool();
          }
          view.focus_player(window, cx);
          cx.notify();
        },
      )))
      .child(div().mx_2().w(px(1.)).h(px(18.)).bg(rgb(BORDER)))
      .child(
        button(
          "clips-dir",
          format!("Clips   {}", folder_name(&self.clips_dir)),
          false,
        )
        .on_click(cx.listener(|view, _, _, cx| view.choose_dir(Directory::Clips, cx))),
      )
      .child(
        button("source-dir", source, self.source_dir.is_none())
          .on_click(cx.listener(|view, _, _, cx| view.choose_dir(Directory::Source, cx))),
      )
      .child(
        button("refresh", "Refresh", false).on_click(cx.listener(|view, _, _, cx| view.reload(cx))),
      )
      .child(div().flex_1())
      .child(
        button("tape", "Source Tape", self.tape.enabled)
          .tooltip(|_, cx| {
            cx.new(|_| transport::Tip("Play filtered clips in sequence    T"))
              .into()
          })
          .on_click(cx.listener(|view, _, window, cx| view.toggle_tape(window, cx))),
      )
      .child(
        button("cinema", "Cinema", self.panels.cinema)
          .on_click(cx.listener(|view, _, window, cx| view.toggle_cinema(window, cx))),
      )
      .child(
        button("inspector", "Inspector", inspector).on_click(cx.listener(
          move |view, _, window, cx| {
            view.panels.cinema = false;
            view.panels.inspector = !inspector;
            view.panels.prefer_inspector = true;
            view.focus_player(window, cx);
            cx.notify();
          },
        )),
      )
  }

  fn media_pool(&self, cx: &mut Context<Self>) -> Div {
    let view = cx.entity();
    let rows = uniform_list("clips", self.visible.len(), move |range, window, cx| {
      let state = view.read(cx);
      range
        .filter_map(|row| {
          let &index = state.visible.get(row)?;
          let clip = &state.library.clips[index];
          let selected = state.selected == Some(index);
          let preview = state.skim.preview(index);
          let thumbnail = preview.map(|frame| frame.image.clone()).or_else(|| {
            state
              .thumbnails
              .get(state.source_dir.as_deref(), clip, window, cx)
          });
          let label = state.skim.label(index);
          let slot = pool_thumbnail(
            &view,
            index,
            thumbnail,
            state.skim.fraction(index, clip),
            !state.skim.disabled && state.source_dir.is_some(),
          );
          let weak = view.downgrade();
          Some(
            clip_row(clip, selected, slot, label).on_click(move |_, window, cx| {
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

  fn inspector(&self, clip: &Clip, cx: &mut Context<Self>) -> Div {
    let usage = if clip.used_in.is_empty() {
      "Unused".into()
    } else {
      clip
        .used_in
        .iter()
        .map(|name| name.replace('_', " "))
        .collect::<Vec<_>>()
        .join(" · ")
    };
    let markers = clip.time_points.iter().enumerate().map(|(index, point)| {
      let selected = self.point_index == Some(index);
      let time = match point.end_ms {
        Some(end) => format!("{} – {}", format_time(point.time_ms), format_time(end)),
        None => format_time(point.time_ms),
      };
      div()
        .id(("time-point", index))
        .flex()
        .flex_col()
        .flex_none()
        .gap_1()
        .cursor_pointer()
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(rgb(BORDER))
        .when(selected, |row| row.bg(rgb(SELECTED)))
        .hover(|row| row.bg(rgb(0x30373f)))
        .child(
          div()
            .flex()
            .gap_2()
            .items_center()
            .child(div().size(px(7.)).rounded(px(1.)).bg(rgb(ACCENT)))
            .child(timecode(time).text_color(rgb(ACCENT))),
        )
        .child(
          div()
            .line_height(px(19.))
            .pl(px(15.))
            .child(point.description.clone()),
        )
        .when_some(self.playable_marker(point), |row, range| {
          let marked = self.selection().as_ref() == Some(&range);
          row.child(
            div()
              .flex()
              .items_center()
              .justify_between()
              .pl(px(15.))
              .child(timecode(format_time(range.end - range.start)).text_color(rgb(MUTED)))
              .child(
                button(("mark-range", index), "Mark range  X", marked).on_click(cx.listener(
                  move |view, _, window, cx| {
                    cx.stop_propagation();
                    view.use_marker_range(index, window, cx);
                  },
                )),
              ),
          )
        })
        .on_click(cx.listener(move |view, _, window, cx| view.set_point(Some(index), window, cx)))
    });
    let quality = &clip.image_quality;
    div()
      .w(px(INSPECTOR_WIDTH))
      .flex_none()
      .flex()
      .flex_col()
      .border_l_1()
      .border_color(rgb(0x08090a))
      .bg(rgb(PANEL))
      .child(
        section_header("Inspector").child(button("show-json", "Show JSON", false).on_click(
          cx.listener(|view, _, _, cx| {
            if let Some(clip) = view.current() {
              cx.reveal_path(&clip.metadata_path);
            }
          }),
        )),
      )
      .child(
        div()
          .id(SharedString::from(format!("notes-{}", clip.segment_id)))
          .track_scroll(&self.inspector_scroll)
          .flex_1()
          .min_h(px(0.))
          .overflow_y_scroll()
          .child(
            div()
              .p_3()
              .flex()
              .flex_col()
              .gap_2()
              .child(
                div()
                  .text_size(px(14.))
                  .line_height(px(21.))
                  .child(clip.description.clone()),
              )
              .child(div().text_color(rgb(MUTED)).child(usage))
              .child(
                div()
                  .flex()
                  .justify_between()
                  .child(timecode(format_time(clip.start_ms)))
                  .child(div().text_color(rgb(MUTED)).child("–"))
                  .child(timecode(format_time(clip.end_ms))),
              ),
          )
          .when(!clip.time_points.is_empty(), |panel| {
            panel
              .child(section_header("Markers").child(clip.time_points.len().to_string()))
              .children(markers)
          })
          .child(
            section_header("Image quality").child(
              div()
                .text_color(rgb(ACCENT))
                .child(format!("{} / 5", quality.score)),
            ),
          )
          .child(
            div()
              .p_3()
              .line_height(px(19.))
              .text_color(rgb(MUTED))
              .child(quality.reason.clone()),
          )
          .when_some(clip.editorial_note.as_ref(), |this, note| {
            this.child(section_header("Editorial note")).child(
              div()
                .p_3()
                .line_height(px(19.))
                .text_color(rgb(MUTED))
                .child(note.clone()),
            )
          })
          .when(!self.library.errors.is_empty(), |this| {
            this.child(self.clip_errors().p_3())
          }),
      )
  }
}

impl Render for Review {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.follow_tape_view();
    let viewport = window.viewport_size();
    let (pool, inspector) = self.panels.visible(viewport.width);
    self.check_skim(pool, window, cx);
    let width = if pool {
      viewport.width - px(POOL_WIDTH)
    } else {
      viewport.width
    };
    div()
      .id("clip-review")
      .track_focus(&self.focus)
      .key_context("ClipReview")
      .capture_key_down(cx.listener(|view, _, _, cx| view.clear_skim(cx)))
      .on_action(cx.listener(|view, _: &FocusSearch, window, cx| view.focus_search(window, cx)))
      .on_action(cx.listener(|view, _: &ReloadClips, _, cx| view.reload(cx)))
      .on_action(
        cx.listener(|view, _: &TogglePlayback, window, cx| view.toggle_playback(window, cx)),
      )
      .on_action(
        cx.listener(|view, _: &LoopRange, window, cx| {
          view.preview_range(Audition::Loop, window, cx)
        }),
      )
      .on_key_down(cx.listener(Self::review_key))
      .size_full()
      .flex()
      .flex_col()
      .bg(rgb(BASE))
      .text_color(rgb(TEXT))
      .text_size(px(12.))
      .child(self.toolbar(pool, inspector, cx))
      .child(
        div()
          .flex_1()
          .min_h(px(0.))
          .flex()
          .overflow_hidden()
          .when(pool, |this| this.child(self.media_pool(cx)))
          .child(
            div()
              .flex()
              .flex_col()
              .flex_1()
              .min_w(px(0.))
              .min_h(px(0.))
              .map(|main| match self.current() {
                Some(clip) => main
                  .child(
                    div()
                      .flex()
                      .flex_1()
                      .min_h(px(0.))
                      .child(self.viewer(clip, cx))
                      .when(inspector, |this| this.child(self.inspector(clip, cx))),
                  )
                  .when(!self.panels.cinema, |this| {
                    // Give the current clip first use of the shared decoder.
                    let detail = self.timeline(clip, width, viewport.height, window, cx);
                    this
                      .when(self.tape.enabled, |stack| {
                        stack.child(self.tape_overview(width, viewport.height, window, cx))
                      })
                      .child(detail)
                  }),
                None => main.child(
                  div()
                    .id("empty")
                    .flex_1()
                    .overflow_y_scroll()
                    .child(self.empty_detail(cx)),
                ),
              }),
          ),
      )
  }
}

fn pool_thumbnail(
  view: &Entity<Review>,
  index: usize,
  image: Option<Arc<RenderImage>>,
  cursor: Option<f32>,
  enabled: bool,
) -> Stateful<Div> {
  let slot = div()
    .id("thumbnail")
    .relative()
    .flex_none()
    .w(px(92.))
    .h(px(53.))
    .bg(rgb(0x101214))
    .overflow_hidden()
    .rounded(px(2.))
    .when_some(image, |slot, image| {
      slot.child(
        img(image)
          .size_full()
          .aspect_ratio(92. / 53.)
          .object_fit(ObjectFit::Contain),
      )
    });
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
) -> Stateful<Div> {
  let duration = format!("{:.2}s", (clip.end_ms - clip.start_ms) as f64 / 1000.);
  div()
    .id(SharedString::from(clip.segment_id.clone()))
    .w_full()
    .cursor_pointer()
    .flex()
    .items_center()
    .gap_3()
    .px_3()
    .h(px(79.))
    .border_b_1()
    .border_color(rgb(0x101214))
    .bg(rgb(if selected { SELECTED } else { PANEL }))
    .when(!selected, |row| row.hover(|style| style.bg(rgb(RAISED))))
    .child(slot)
    .child(
      div()
        .flex_1()
        .min_w(px(0.))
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
