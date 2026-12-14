use super::*;
use crate::{session::TimelineThumbnails, thumbnails::TAPE_THUMBNAILS};
use frames::FrameGrid;
use gpui::{
  MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, PinchEvent, RenderImage, ScrollEvent,
  img,
};
use std::{cell::Cell, rc::Rc, sync::Arc};

fn tape_image(frame: Arc<RenderImage>, width: f32, height: f32, fill: bool) -> Div {
  let size = frame.size(0);
  let ratio = width / height;
  // Crop the sides of narrow tiles, preserving the full height of portraits.
  let fit = if fill || ratio < size.width.0 as f32 / size.height.0 as f32 {
    ObjectFit::Cover
  } else {
    ObjectFit::Contain
  };
  div()
    .flex_none()
    .overflow_hidden()
    .w(px(width))
    .h(px(height))
    .child(img(frame).size_full().aspect_ratio(ratio).object_fit(fit))
}

fn include_thumbnail(count: usize, track_width: f32, left: f32, right: f32) -> bool {
  if right - left < 6. {
    return false;
  }
  if count <= TAPE_THUMBNAILS {
    return true;
  }
  // Sample evenly in tape time. A duration threshold would leave entire
  // sequences of short clips blank on longer tapes.
  let bucket = |x: f32| (x / track_width * TAPE_THUMBNAILS as f32 + 0.5).floor();
  bucket(left) != bucket(right)
}

impl Review {
  pub(in crate::review) fn tape_overview(
    &self,
    width: Pixels,
    height: Pixels,
    window: &Window,
    cx: &mut Context<Self>,
  ) -> Div {
    let tape = &self.tape.map;
    let timing = tape.timing();
    let duration = tape.duration_ms();
    let row = self.active_shot().unwrap_or_default();
    let position = self.tape_position();
    // The filmstrip stays on the original cut during a comparison. The
    // music playhead instead follows the proposed outgoing frame.
    let music_position = self.comparison_join().unwrap_or(position);
    let viewport = self.tape.viewport;
    let active = self
      .tape
      .drag
      .as_ref()
      .and_then(|drag| tape.at(drag.time_ms))
      .map_or(row, |(target, _)| target);
    let preview = self.preview.is_some();
    let compact = height < px(650.) && !preview;
    let small = height < px(715.);
    let lanes = lanes::Lanes::new(preview, small, !self.studio.hide_curves);
    let gutter = if preview { lanes::GUTTER } else { 0. };
    let track_width = (f32::from(width) - 36. - gutter).max(1.);
    let handles = preview && self.visible.len() > 1 && !self.comparing_versions();
    let heights = self.track_heights(window.viewport_size());
    let thumbnails = if preview {
      self.studio.tracks.thumbnails
    } else {
      TimelineThumbnails::Filmstrip
    };
    let track_height = if preview {
      heights.video
    } else if compact {
      21.
    } else {
      37.
    };
    let film_height = track_height - if handles { order::HANDLE_HEIGHT } else { 0. };
    let fraction = |time: u64| viewport.fraction(time) as f32;
    let hover_ms = self.tape.hover_ms.filter(|ms| viewport.contains(*ms));
    let hover = hover_ms.and_then(|ms| tape.at(ms));
    let hover_sample = hover_ms
      .filter(|_| !timing.is_empty())
      .map(|t| timing.sample(t as f64));
    let visible = tape.visible_entries(viewport.start(), viewport.end());
    let count = visible.len();
    let music_height = if preview {
      heights.music
    } else if !self.music.attached() || self.waveforms.hidden {
      0.
    } else if compact {
      13.
    } else {
      19.
    };
    let wave_height = if self.waveforms.hidden || self.source_dir.is_none() {
      0.
    } else if preview {
      heights.source_audio
    } else if compact {
      12.
    } else {
      18.
    };
    let audio = (wave_height > 0.).then(|| {
      let row = div()
        .absolute()
        .bottom(px(music_height + lanes.height()))
        .left_0()
        .right_0()
        .h(px(wave_height));
      if count > waveforms::MAX_VISIBLE {
        return row
          .flex()
          .items_center()
          .justify_center()
          .text_size(px(10.))
          .text_color(rgb(MUTED))
          .child("Zoom in for audio");
      }
      row.children(visible.clone().filter_map(|i| {
        let entry = &tape.entries()[i];
        let span = timing.dominant_range(i);
        let left = (fraction(span.start) * track_width).round();
        let right = (fraction(span.end) * track_width).round();
        if right - left < 1. {
          return None;
        }
        let output = span.start.max(viewport.start())..span.end.min(viewport.end());
        let (interval, clock) = if timing.retimed(i) {
          (output, Some((timing.clone(), i)))
        } else {
          (entry.visible_source(output)?, None)
        };
        Some(
          self
            .waveform_lane(
              entry.index,
              interval,
              waveforms::Lane::Tape {
                selected: active == i,
                width: right - left,
                timing: clock,
              },
            )
            .absolute()
            .left(px(left))
            .w(px((right - left - 1.).max(1.)))
            .h_full(),
        )
      }))
    });
    let mut grid = FrameGrid::new(viewport, track_width, TAPE_THUMBNAILS.saturating_sub(count));
    if preview {
      grid.fill_shots(film_height);
    }
    let selection = (preview && visible.contains(&active)).then(|| {
      let span = timing.dominant_range(active);
      let left = (fraction(span.start) * track_width).round();
      let right = (fraction(span.end) * track_width).round();
      div()
        .absolute()
        .left(px(left))
        .w(px((right - left - 1.).max(1.)))
        .h(px(track_height))
        .border_2()
        .border_color(rgb(0xff6859))
    });
    let cells = visible.clone().filter_map(|i| {
      let entry = &tape.entries()[i];
      let selected = active == i;
      let highlighted = hover.is_some_and(|(row, _)| row == i);
      let span = timing.dominant_range(i);
      let left = (fraction(span.start) * track_width).round();
      let right = (fraction(span.end) * track_width).round();
      let cell_width = right - left;
      if cell_width < 1. && !selected {
        return None;
      }
      let index = self.tape.placements.source(entry.index);
      let source = &self.library.clips[index];
      // Draw above the images in both the single-poster and tiled views.
      let flag = self.flags.get(index).filter(|_| !preview);
      let stripe = flag.map(|value| {
        div()
          .absolute()
          .left_0()
          .bottom_0()
          .w_full()
          .h(px(3.))
          .bg(rgb(value.color()))
      });
      let show = !compact
        && thumbnails != TimelineThumbnails::None
        && (include_thumbnail(count, track_width, left, right) || selected && cell_width >= 6.);
      let image = (show && thumbnails == TimelineThumbnails::Filmstrip)
        .then(|| {
          let midpoint = entry.source_at(span.start + (span.end - span.start) / 2);
          self.thumbnails.poster(
            self.source_dir.as_deref(),
            source,
            midpoint..midpoint.saturating_add(1),
            window,
            cx,
          )
        })
        .flatten();
      let band = if selected {
        0x265954
      } else if highlighted {
        0x425c70
      } else if i % 2 == 0 {
        0x344656
      } else {
        0x2b3b4a
      };
      let handle = handles.then(|| self.shot_handle(i, cell_width, selected, cx));
      let cell = div()
        .absolute()
        .left(px(left))
        .w(px((cell_width - 1.).max(1.)))
        .h(px(track_height))
        .flex()
        .items_center()
        .overflow_hidden()
        .bg(rgb(band))
        .border_t_2()
        .border_color(rgb(if selected {
          ACCENT
        } else if highlighted {
          TEXT
        } else {
          0x607b91
        }));
      let frame_height = film_height - 2.;
      let tiles = if show && thumbnails == TimelineThumbnails::HeadTail {
        Some(grid.head_tail(span, |t| entry.source_at(t), cell_width, frame_height))
      } else if let Some(poster) = &image {
        let size = poster.size(0);
        let frame_width = frame_height * size.width.0 as f32 / size.height.0 as f32;
        grid.tiles(span, |t| entry.source_at(t), frame_width)
      } else {
        None
      };
      if let Some(tiles) = tiles {
        let mut images = self.thumbnails.strip(
          self.source_dir.as_deref(),
          source,
          tiles.len(),
          |index| tiles[index].source_ms,
          window,
          cx,
        );
        // Keep one recognizable frame on screen as the strip fills.
        if images.iter().all(Option::is_none)
          && let Some(poster) = &image
          && let Some(first) = images.first_mut()
        {
          *first = Some(poster.clone());
        }
        let frames = tiles.into_iter().zip(images).filter_map(|(tile, frame)| {
          let width = (tile.width - 1.).max(1.);
          Some(
            tape_image(frame?, width, frame_height, preview)
              .absolute()
              .top_0()
              .left(px(tile.left)),
          )
        });
        return Some(
          cell
            .children(frames)
            .when(!handles, |cell| {
              cell.child(
                div()
                  .absolute()
                  .bottom(px(if flag.is_some() { 3. } else { 0. }))
                  .left_0()
                  .max_w(px(cell_width - 4.))
                  .truncate()
                  .text_ellipsis_middle()
                  .px_1()
                  .bg(gpui::rgba(if selected { 0x184642eb } else { 0x10171fde }))
                  .text_size(px(10.))
                  .child(if preview && cell_width > 178. {
                    format!("{:02}   {}", i + 1, source.source_file)
                  } else {
                    format!("{:02}", i + 1)
                  }),
              )
            })
            .children(handle)
            .children(stripe),
        );
      }
      let label = if cell_width >= 156. {
        source.source_file.clone()
      } else {
        format!("{:02}", i + 1)
      };
      let thumb_width = if preview && image.is_some() {
        (cell_width - 1.).max(1.)
      } else if image.is_some() {
        (cell_width - 1.).clamp(1., 60.)
      } else {
        0.
      };
      Some(
        cell
          .when_some(image, |cell, frame| {
            cell.child(
              tape_image(frame, thumb_width, film_height - 2., preview)
                .when(handles, |frame| frame.absolute().top_0().left_0()),
            )
          })
          .when(
            handles && thumbnails == TimelineThumbnails::None && cell_width >= 39.,
            |cell| {
              let duration = entry.end_ms - entry.start_ms;
              cell.child(
                div()
                  .absolute()
                  .top_0()
                  .left(px(5.))
                  .max_w(px(cell_width - 7.))
                  .truncate()
                  .text_size(px(10.))
                  .text_color(rgb(0xb3cfe8))
                  .child(format!("{:.2}s", duration as f64 / 1000.)),
              )
            },
          )
          .when(!handles && cell_width - thumb_width >= 26., |cell| {
            cell.child(
              div()
                .px_1()
                .truncate()
                .text_ellipsis_middle()
                .text_size(px(11.))
                .child(label),
            )
          })
          .children(handle)
          .children(stripe),
      )
    });
    // Show the full overlap across the two dominant cells. Hovering the
    // highlighted region reveals both source times, including either freeze.
    let overlaps = visible.filter_map(|row| {
      let start = timing.start_ms(row);
      let end = timing.end_ms(row.checked_sub(1)?);
      if start >= end || start >= viewport.end() || end <= viewport.start() {
        return None;
      }
      Some(
        div()
          .absolute()
          .top_0()
          .h(px(film_height))
          .left(relative(fraction(start)))
          .right(relative(1. - fraction(end)))
          .border_t_2()
          .border_color(rgb(0xeab367))
          .bg(gpui::rgba(0xeab36730)),
      )
    });
    let geometry = Rc::new(Cell::new(None));
    let down = geometry.clone();
    let drag = geometry.clone();
    let up = geometry.clone();
    let outside = geometry.clone();
    let wheel = geometry.clone();
    let pinch = geometry.clone();
    let video_height = track_height + wave_height;
    let motion_top = lanes.ruler + video_height;
    let strip = div()
      .id("source-tape-overview")
      .relative()
      .w_full()
      .h(px(motion_top + lanes.height() + music_height))
      .bg(rgb(0x07090c))
      .cursor_pointer()
      .child(
        canvas(
          move |bounds, _, _| geometry.set(Some(bounds)),
          |_, (), _, _| {},
        )
        .absolute()
        .size_full(),
      )
      .when(preview, |strip| {
        strip.child(ruler::ruler(viewport, track_width, position, hover_ms))
      })
      .child(
        div()
          .absolute()
          .top(px(lanes.ruler))
          .left_0()
          .right_0()
          .h(px(track_height))
          .children(cells)
          .children(overlaps)
          .children(selection),
      )
      .children(audio)
      .when(lanes.height() > 0., |strip| {
        strip.child(self.motion_lanes(lanes, track_width, motion_top, active))
      })
      .when(
        preview && (!self.music.attached() || self.waveforms.hidden),
        |strip| {
          strip.child(
            div()
              .absolute()
              .bottom_0()
              .left_0()
              .right_0()
              .h(px(music_height - 1.))
              .pl_2()
              .flex()
              .items_center()
              .bg(rgb(0x191522))
              .text_size(px(10.))
              .text_color(rgb(MUTED))
              .child(if self.waveforms.hidden {
                "Waveforms hidden"
              } else {
                "No soundtrack"
              }),
          )
        },
      )
      .when(music_height > 0. && !self.waveforms.hidden, |strip| {
        strip.children(
          self
            .music
            .lane(viewport.start()..viewport.end())
            .map(|music| {
              music
                .absolute()
                .bottom_0()
                .left(relative(fraction(viewport.start())))
                .right(relative(1. - fraction(viewport.end())))
                .h(px(music_height - 1.))
            }),
        )
      })
      .when_some(self.tape.cut, |strip, cut| {
        strip
          .when(
            cut.start_ms < viewport.end() && cut.end_ms > viewport.start(),
            |strip| {
              strip.child(
                div()
                  .absolute()
                  .top_0()
                  .bottom(px(music_height))
                  .left(relative(fraction(cut.start_ms)))
                  .right(relative(1. - fraction(cut.end_ms)))
                  .border_b_2()
                  .border_t_2()
                  .border_color(rgb(ACCENT))
                  .bg(gpui::rgba(0x73d6ce24)),
              )
            },
          )
          .when(viewport.contains(cut.join_ms), |strip| {
            strip.child(
              div()
                .absolute()
                .top_0()
                .bottom(px(music_height))
                .left(relative(fraction(cut.join_ms)))
                .ml(px(-1.))
                .w(px(2.))
                .bg(rgb(ACCENT)),
            )
          })
      })
      .when_some(hover_ms, |strip, time| {
        strip.child(
          div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(relative(fraction(time)))
            .w(px(1.))
            .bg(rgb(TEXT)),
        )
      })
      .when(viewport.contains(position), |strip| {
        strip.child(
          div()
            .absolute()
            .top(px(if preview { 0. } else { -3. }))
            .bottom(px(if music_height > 0. { music_height } else { -2. }))
            .left(relative(fraction(position)))
            .ml(px(-1.))
            .w(px(2.))
            .bg(rgb(PLAYHEAD))
            .when_else(
              preview,
              |head| head.child(lanes::playhead_cap()),
              |head| {
                head.child(
                  div()
                    .ml(px(-3.))
                    .w(px(8.))
                    .h(px(5.))
                    .rounded(px(1.))
                    .bg(rgb(PLAYHEAD)),
                )
              },
            ),
        )
      })
      .when(
        music_height > 0. && viewport.contains(music_position),
        |strip| {
          strip.child(
            div()
              .absolute()
              .bottom(px(-2.))
              .h(px(music_height + 2.))
              .left(relative(fraction(music_position)))
              .ml(px(-1.))
              .w(px(2.))
              .bg(rgb(PLAYHEAD)),
          )
        },
      )
      .children(self.note_markers(
        true,
        |time| viewport.contains(time).then(|| fraction(time)),
        cx,
      ))
      .children(self.insertion_line(music_height))
      .when(self.tape.moving_shot(), |strip| strip.cursor_grabbing())
      .on_scroll(cx.listener(move |view, event: &ScrollEvent, _, cx| {
        if let Some(bounds) = wheel.get() {
          let delta = event.delta.pixel_delta(px(24.));
          let distance = if delta.x.abs() > delta.y.abs() {
            delta.x
          } else {
            delta.y
          };
          let factor = event
            .modifiers
            .alt
            .then(|| 2.0f64.powf(f64::from(f32::from(distance)) / 120.));
          view.browse_tape(bounds, event.position.x, factor, distance, cx);
        }
      }))
      .on_pinch(cx.listener(move |view, event: &PinchEvent, _, cx| {
        if let Some(bounds) = pinch.get() {
          view.browse_tape(
            bounds,
            event.position.x,
            Some(1. + f64::from(event.delta)),
            px(0.),
            cx,
          );
        }
      }))
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |view, event: &MouseDownEvent, window, cx| {
          if let Some(bounds) = down.get() {
            let y = f32::from(event.position.y - bounds.top()) - motion_top;
            if preview && (0.0..lanes.height()).contains(&y) && !view.comparison.active() {
              view.studio.section = if y < lanes.camera {
                studio::Section::Camera
              } else {
                studio::Section::Speed
              };
            }
            let on_ruler = preview && event.position.y - bounds.top() < px(lanes::RULER);
            view.begin_tape_drag(bounds, event.position, viewport, on_ruler, window, cx);
          }
        }),
      )
      .on_mouse_move(cx.listener(move |view, event: &MouseMoveEvent, _, cx| {
        if let Some(bounds) = drag.get() {
          view.move_tape_drag(bounds, event.position, false, cx);
        }
      }))
      .on_hover(cx.listener(|view, over: &bool, _, cx| {
        if !*over && view.tape.hover_ms.take().is_some() {
          cx.notify();
        }
      }))
      .on_mouse_up(
        MouseButton::Left,
        cx.listener(move |view, event: &MouseUpEvent, _, cx| {
          if let Some(bounds) = up.get() {
            view.move_tape_drag(bounds, event.position, true, cx);
          }
        }),
      )
      .on_mouse_up_out(
        MouseButton::Left,
        cx.listener(move |view, event: &MouseUpEvent, _, cx| {
          if view.tape.cancel_move() {
            cx.notify();
          } else if let Some(bounds) = outside.get() {
            view.move_tape_drag(bounds, event.position, true, cx);
          }
        }),
      );

    let title_key = self.visible[hover.map_or(active, |(row, _)| row)];
    let title_index = self.tape.placements.source(title_key);
    let target = &self.library.clips[title_index];
    let title_flag = self.flags.get(title_index).filter(|_| !preview);
    let title = if let Some(label) = self.move_label() {
      label
    } else if let Some(sample) = hover_sample
      && let Some(second) = sample.second
    {
      let label = |point: crate::timing::Point| {
        let hold = if point.frozen { " Hold" } else { "" };
        format!(
          "{:02}  {}{hold}",
          point.row + 1,
          format_time(point.source_ms.round() as u64)
        )
      };
      format!(
        "{:?}  {:.0}%    {}  →  {}",
        sample.kind,
        sample.progress * 100.,
        label(sample.first),
        label(second)
      )
    } else if preview && let (Some(t), Some((row, source_ms))) = (hover_ms, hover) {
      let rate = timing.rate_at(row, t as f64);
      let speed = if rate == 0. {
        "Freeze".into()
      } else {
        format!("{rate:.2}×")
      };
      format!(
        "{}    {}    {speed}    Source {}",
        playhead::format(t),
        self.shot_id(self.visible[row]),
        format_time(source_ms)
      )
    } else if let Some((row, source_ms)) = hover {
      format!(
        "{:02}    {}    {}    {}",
        row + 1,
        target.source_file,
        format_time(source_ms),
        target.description
      )
    } else if preview {
      format!(
        "{:02}   {}    ·    {:.2}×",
        active + 1,
        self.shot_id(title_key),
        timing.rate_at(active, position as f64)
      )
    } else {
      target.description.clone()
    };
    div()
      .flex_none()
      .flex()
      .flex_col()
      .border_t_1()
      .border_color(rgb(0x070809))
      .bg(rgb(0x16191d))
      .px(px(18.))
      .pb(px(8.))
      .children(self.version_tracks(width, cx))
      .child(
        div()
          .h(px(if preview { 34. } else { 28. }))
          .flex()
          .items_center()
          .gap_2()
          .when(preview, |bar| bar.child(self.timeline_options_button(cx)))
          .child(
            div()
              .flex_none()
              .font_weight(gpui::FontWeight::SEMIBOLD)
              .child(if preview && width < px(950.) {
                self
                  .tape
                  .sequence_id
                  .clone()
                  .unwrap_or_else(|| self.edit_title())
              } else {
                self.edit_title()
              }),
          )
          .child(timecode(format_time(position)).text_color(rgb(ACCENT)))
          .when(!preview || width > px(900.), |bar| {
            bar.child(timecode(format!("/ {}", format_time(duration))).text_color(rgb(MUTED)))
          })
          .when_some(title_flag, |bar, flag| {
            bar.child(
              div()
                .flex_none()
                .text_color(rgb(flag.color()))
                .child(flag.label()),
            )
          })
          .child(
            div()
              .flex_1()
              .min_w(px(0.))
              .truncate()
              .text_color(rgb(if self.tape.moving_shot() {
                order::INSERT
              } else if hover.is_some() {
                TEXT
              } else {
                MUTED
              }))
              .when(
                !preview || width > px(940.) || hover.is_some() || self.tape.moving_shot(),
                |d| d.child(title),
              ),
          )
          .when(
            width >= px(if preview { 1260. } else { 700. })
              && viewport.contains(position)
              && hover.is_none(),
            |header| {
              header.child(
                timecode(format!(
                  "-{}",
                  format_time(duration.saturating_sub(position))
                ))
                .text_color(rgb(MUTED)),
              )
            },
          )
          .when(!self.comparing_versions(), |row| {
            row.children(self.add_music_button(cx))
          })
          .when(preview, |bar| {
            bar
              .child(self.notes_button(cx))
              .child(self.edit_controls(cx))
          })
          .when(preview, |bar| {
            bar
              .child(div().h(px(17.)).w(px(1.)).bg(rgb(BORDER)))
              .child(self.curves_button(cx))
              .child(self.waveform_button(cx))
          })
          .child(self.zoom_controls(position, width, cx)),
      )
      .when(viewport.zoomed() || viewport.pinned(), |panel| {
        panel.child(self.tape_navigator(position, cx))
      })
      .child(
        div()
          .flex_none()
          .flex()
          .when(preview, |d| {
            d.child(self.track_headers(lanes, track_height, wave_height, music_height, cx))
          })
          .child(div().flex_1().min_w(px(0.)).child(strip)),
      )
      .when(!self.comparing_versions(), |row| {
        row.children(self.music_controls(width, music_position, cx))
      })
      .when(preview && self.studio.timeline_options, |panel| {
        panel.child(self.timeline_options_bar(heights, cx))
      })
  }

  pub(super) fn begin_tape_drag(
    &mut self,
    bounds: Bounds<Pixels>,
    pointer: gpui::Point<Pixels>,
    origin: Viewport,
    on_ruler: bool,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.scrub.is_some() || self.tape.dragging() {
      return;
    }
    if self.comparison.active() {
      let fraction = ((pointer.x - bounds.left()) / bounds.size.width.max(px(1.))).clamp(0., 1.);
      let time = origin.time(f64::from(fraction));
      let time = if on_ruler {
        origin.ruler_time(time)
      } else {
        time
      };
      if let Some(cut) = self.tape.map.nearest_cut(time) {
        self.compare_cut(cut, window, cx);
      }
      return;
    }
    self.focus_player(window, cx);
    let resume_rate = if self.snapshot.audition.is_some() {
      0.
    } else {
      self.transport_rate()
    };
    self.tape.cancel();
    if let Ok(player) = &mut self.player {
      player.pause();
    }
    self.tape.drag = Some(Drag {
      origin,
      on_ruler,
      bounds,
      time_ms: 0,
      resume_rate,
      last_seek: None,
    });
    self.move_tape_drag(bounds, pointer, false, cx);
  }

  pub(super) fn move_tape_drag(
    &mut self,
    bounds: Bounds<Pixels>,
    pointer: gpui::Point<Pixels>,
    finish: bool,
    cx: &mut Context<Self>,
  ) {
    let x = pointer.x;
    if self.tape.moving_shot() {
      self.drag_shot(bounds, x, finish, cx);
      return;
    }
    let fraction =
      |rect: Bounds<Pixels>| f64::from((x - rect.left()) / rect.size.width.max(px(1.)));
    let Some(mut drag) = self.tape.drag.take() else {
      let view = self.tape.viewport;
      let on_ruler = self.preview.is_some() && pointer.y - bounds.top() < px(lanes::RULER);
      let hover = view
        .hit(fraction(bounds))
        .map(|t| if on_ruler { view.ruler_time(t) } else { t });
      if !finish && !self.tape.dragging() && self.tape.hover_ms != hover {
        self.tape.hover_ms = hover;
        cx.notify();
      }
      return;
    };
    let position = drag.origin.time(fraction(drag.bounds));
    let position = if drag.on_ruler {
      drag.origin.ruler_time(position)
    } else {
      position
    };
    drag.time_ms = position;
    if finish {
      self.seek_tape(position, drag.resume_rate, cx);
    } else {
      // Coalesce pointer events so a long drag cannot queue a decoder per pixel.
      if drag
        .last_seek
        .is_none_or(|last| last.elapsed() >= Duration::from_millis(60))
      {
        self.seek_tape(position, 0., cx);
        drag.last_seek = Some(std::time::Instant::now());
      }
      self.tape.drag = Some(drag);
      cx.notify();
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn overview_populates_short_clips_and_bounds_work_for_long_tapes() {
    let count = |cells: usize| {
      (0..cells)
        .filter(|&index| {
          let x = |i: usize| (860. * i as f32 / cells as f32).round();
          include_thumbnail(cells, 860., x(index), x(index + 1))
        })
        .count()
    };
    assert_eq!(count(51), 51);
    assert_eq!(count(100), TAPE_THUMBNAILS);
    assert_eq!(count(1000), 0);
    assert!(!include_thumbnail(4, 860., 0., 1.));
  }
}
