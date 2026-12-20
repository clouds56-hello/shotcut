use super::{
  density::{Detail, Lane, Overview},
  *,
};

mod recording_bands;
use crate::review::filmstrip::{FrameGrid, Tile, placeholder};
use crate::{
  session::TimelineThumbnails,
  thumbnails::{ROW_LIMIT, TAPE_THUMBNAILS, decode_order},
};
use gpui::{MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, RenderImage, img};
use std::{cell::Cell, rc::Rc, sync::Arc};

// Let GPUI fit the optional metadata as a whole. Width varies with the
// zoom controls, marked range, version and clock length as well as the window.
fn timeline_caption(
  prefix: Option<String>,
  title: String,
  detail: Option<String>,
) -> Stateful<Div> {
  let fixed = prefix.is_some();
  let mut tip = prefix
    .as_ref()
    .map_or_else(|| title.clone(), |n| format!("{n}  {title}"));
  if let Some(extra) = &detail {
    tip.push_str(&format!("  ·  {extra}"));
  }
  // Give the shot number or hover timecode its own column. If there is too little room
  // even for an abbreviated name, wrap all metadata below the visible row.
  let line = || div().h(px(20.)).flex().items_center();
  let metadata = div()
    .flex_1()
    .min_w(px(0.))
    .flex()
    .flex_wrap()
    .content_start()
    .gap(px(6.))
    .h(px(20.))
    .overflow_hidden()
    .child(
      line().min_w(px(0.)).max_w_full().child(
        div()
          .min_w(px(0.))
          .truncate()
          .text_ellipsis_middle()
          .child(title),
      ),
    )
    .when_some(detail, |d, extra| {
      d.child(line().flex_none().child(format!("·  {extra}")))
    });
  div()
    .id("timeline-caption")
    .aria_label(tip.clone())
    .tooltip(hint(tip))
    .flex()
    .flex_wrap()
    .content_start()
    .gap(px(6.))
    .h(px(20.))
    .overflow_hidden()
    .when_some(prefix, |d, n| d.child(line().flex_none().child(n)))
    .child(metadata.when(fixed, |d| d.min_w(px(32.))))
}

pub(super) fn tape_image(frame: Arc<RenderImage>, width: f32, height: f32) -> Div {
  div()
    .flex_none()
    .overflow_hidden()
    .w(px(width))
    .h(px(height))
    .child(
      img(frame)
        .size_full()
        .aspect_ratio(width / height)
        .object_fit(ObjectFit::Cover),
    )
}

fn include_thumbnail(count: usize, limit: usize, track_width: f32, left: f32, right: f32) -> bool {
  if right - left < 3. {
    return false;
  }
  if count <= limit {
    return true;
  }
  // Sample evenly in tape time. A duration threshold would leave entire
  // sequences of short clips blank on longer tapes.
  let bucket = |x: f32| (x / track_width * limit as f32 + 0.5).floor();
  bucket(left) != bucket(right)
}

impl Review {
  // Paint behind trim and marker controls. Even a bar spanning the entire
  // track is decoration and must never intercept scrubbing or drag handles.
  fn reuse_bars(&self, width: f32) -> impl Iterator<Item = Div> + '_ {
    let viewport = self.tape.viewport;
    self
      .reuses()
      .visible(viewport.start()..viewport.end())
      .map(move |(_, item)| {
        let left = (viewport.fraction(item.tape_ms) as f32 * width).min(width - 1.);
        let right = viewport.fraction(item.tape_end_ms) as f32 * width;
        div()
          .absolute()
          .top(px(if item.second_lane { 6. } else { 2. }))
          .left(px(left))
          .w(px((right - left).max(1.)))
          .h(px(4.))
          .bg(rgb(item.color()))
          .border_b_1()
          .border_color(rgb(BASE))
      })
  }

  pub(super) fn timeline_track_width(&self, width: Pixels) -> f32 {
    let gutter = if self.preview.is_some() {
      lanes::GUTTER
    } else {
      0.
    };
    (f32::from(width - self.mixer_width(width)) - 36. - gutter).max(1.)
  }

  pub(in crate::review) fn tape_overview(
    &self,
    width: Pixels,
    height: Pixels,
    window: &Window,
    cx: &mut Context<Self>,
  ) -> Div {
    if let Some(panel) = self.shot_timeline(width, height, window, cx) {
      return panel;
    }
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
    // Short comparisons show the active filmstrip and layers above the
    // two full-length maps. The latter are a short scroll away.
    let maps_below = self.comparing_versions() && height < px(760.);
    let audio_enabled = !self.waveforms.hidden && self.source_dir.is_some();
    let narrow = !preview && width <= px(620.);
    let add_music = (!self.comparing_versions())
      .then(|| self.add_music_button(cx))
      .flatten();
    // The range adds a duration, three actions and four gaps. Use the
    // same remaining width for the title, clocks, marks and zoom controls
    // so a wide window with extra actions can use a compact toolbar.
    let standalone = preview && self.project.is_none() && !self.comparison.active();
    let mut toolbar_width = if standalone { width - px(36.) } else { width };
    let show_modes = preview && !self.comparison.active() && !self.comparing_versions();
    if show_modes {
      toolbar_width -= px(if width >= px(1210.) { 145. } else { 88. })
    }
    if preview {
      if add_music.is_some() {
        toolbar_width -= px(38.);
      }
      if !self.comparison.active()
        && let Some(range) = self.timeline_play_range()
      {
        let digits = format_time(range.end - range.start).len() as f32;
        toolbar_width -= px(3. * 28. + 4. * 2. + 8. + digits * 7.);
      }
    }
    let (mark_buttons, range_bar) = if preview && !self.comparison.active() {
      let (marks, bar) = self.timeline_marks_bar(toolbar_width, cx);
      (Some(marks), bar)
    } else {
      (None, None)
    };
    let packed = preview && toolbar_width < px(825.);
    let tight = preview && toolbar_width < px(980.);
    let tool = |button: Stateful<Div>| button.when(packed, |b| b.w(px(24.)));
    let small = height < px(715.);
    let lanes = self.motion_layout(preview, small);
    let mixer_width = self.mixer_width(width);
    let tape_width = width - mixer_width;
    let track_width = self.timeline_track_width(width);
    let handles = preview && self.visible.len() > 1 && !self.comparing_versions();
    let heights = self.track_heights(window.viewport_size());
    let thumbnails = if preview {
      self.studio.tracks.thumbnails
    } else {
      TimelineThumbnails::Filmstrip
    };
    let source =
      (!preview).then(|| Overview::new(tape, viewport, track_width, compact, audio_enabled));
    let track_height = source.as_ref().map_or(heights.video, |t| t.height);
    let lane = source.as_ref().map_or(Lane::None, |t| t.lane);
    let bands = source.as_ref().map(|t| t.bands(tape)).unwrap_or_default();
    let film_height = track_height - if handles { order::HANDLE_HEIGHT } else { 0. };
    let fraction = |time: u64| viewport.fraction(time) as f32;
    let skim_time = self.tape_skim_time();
    let hover_ms = skim_time
      .or(self.tape.hover.map(Hover::time))
      .filter(|ms| viewport.contains(*ms));
    let hover = hover_ms.and_then(|ms| tape.at(ms));
    let hover_sample = hover_ms
      .filter(|_| !timing.is_empty())
      .map(|t| timing.sample(t as f64));
    let visible = source.as_ref().map_or_else(
      || tape.visible_entries(viewport.start(), viewport.end()),
      |t| t.rows.clone(),
    );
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
    let wave_height = source
      .as_ref()
      .map_or(heights.source_audio, |t| t.lane_height);
    let audio = (wave_height > 0.).then(|| {
      let row = div()
        .absolute()
        .bottom(px(music_height + lanes.height()))
        .left_0()
        .right_0()
        .h(px(wave_height));
      if lane == Lane::Recordings {
        return row.children(
          bands
            .iter()
            .filter_map(|band| self.recording_button(band, active, cx)),
        );
      }
      if lane == Lane::Ruler {
        return row.child(ruler::ruler(
          viewport,
          track_width,
          position,
          hover_ms,
          None,
        ));
      }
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
        let span = timing.placement_range(i);
        let left = (fraction(span.start) * track_width).round();
        let right = (fraction(span.end) * track_width).round();
        if right - left < 1. {
          return None;
        }
        let output = span.start.max(viewport.start())..span.end.min(viewport.end());
        let audio = preview.then(|| self.displayed_audio(entry.index));
        let fades = audio.map(|a| a.fades(timing, i)).filter(|f| f.active());
        let (interval, clock) = if timing.retimed(i) {
          (output.clone(), Some((timing.clone(), i)))
        } else {
          (entry.visible_source(output.clone())?, None)
        };
        Some(
          self
            .waveform_lane(
              entry.index,
              interval,
              waveforms::Lane::Tape {
                selected: active == i,
                width: right - left,
                gain: audio.map_or(1., |a| a.amplitude()),
                fades: fades.map(|f| (f, output.clone())),
                timing: clock,
              },
            )
            .group("a1-clip")
            .children(self.clip_gain_layer(
              entry.index,
              output,
              (right - left - 1.).max(1.),
              wave_height,
              cx,
            ))
            .absolute()
            .left(px(left))
            .w(px((right - left - 1.).max(1.)))
            .h_full(),
        )
      }))
    });
    let mut grid = FrameGrid::new(viewport, track_width, TAPE_THUMBNAILS.saturating_sub(count));
    grid.fill_shots(film_height);
    let selection = (preview && visible.contains(&active)).then(|| {
      let span = timing.placement_range(active);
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
    let mut overlays = self.transition_overlays(track_width, film_height, lanes.ruler, cx);
    if preview
      && !self.studio.tracks.hide_clip_markers
      && !self.comparison.active()
      && !self.tape.moving_shot()
    {
      self.add_clip_markers(&mut overlays, track_width, film_height, cx);
    }
    if preview {
      self.add_edit_handles(
        &mut overlays,
        visible.clone(),
        track_width,
        film_height,
        lanes.ruler,
        cx,
      );
    }
    let dense = source.as_ref().filter(|t| t.detail != Detail::Clips);
    let filmstrip =
      dense.map(|overview| self.recording_filmstrip(overview, &bands, active, window, cx));
    let limit = if preview { ROW_LIMIT } else { TAPE_THUMBNAILS };
    let show_thumbnail = |i, left, right| {
      thumbnails != TimelineThumbnails::None
        && (include_thumbnail(count, limit, track_width, left, right)
          || i == active && right - left >= 3.)
    };
    // Resolve a dense edit in playback priority, not paint order. Retain
    // the original drawing order for overlaps, labels and hit testing.
    let mut posters = std::collections::HashMap::new();
    let overview = preview && thumbnails == TimelineThumbnails::Filmstrip && count > 1;
    if overview {
      let rows: Vec<_> = visible
        .clone()
        .filter(|&i| {
          let range = timing.placement_range(i);
          let x = |t| (fraction(t) * track_width).round();
          show_thumbnail(i, x(range.start), x(range.end))
        })
        .collect();
      let rest = decode_order(rows.len())
        .into_iter()
        .map(|j| rows[j])
        .filter(|&i| i != active);
      let selected = rows.contains(&active).then_some(active);
      for i in selected.into_iter().chain(rest) {
        let item = &tape.entries()[i];
        let range = timing.placement_range(i);
        let at = item.source_at(range.start + (range.end - range.start) / 2);
        let source = self.clip_at(item.index);
        let image =
          self
            .thumbnails
            .primary_frame(self.source_dir.as_deref(), source, at, window, cx);
        posters.insert(i, image);
      }
    }
    let cells = (if dense.is_some() { 0..0 } else { visible }).filter_map(|i| {
      let entry = &tape.entries()[i];
      let selected = active == i;
      let highlighted = hover.is_some_and(|(row, _)| row == i);
      let span = timing.placement_range(i);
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
      let show = show_thumbnail(i, left, right);
      let still = show && source.image_sha256.is_some();
      let poster = if overview {
        posters.remove(&i)
      } else if show && (still || thumbnails == TimelineThumbnails::Filmstrip) {
        let midpoint = entry.source_at(span.start + (span.end - span.start) / 2);
        Some(self.thumbnails.primary_frame(
          self.source_dir.as_deref(),
          source,
          midpoint,
          window,
          cx,
        ))
      } else {
        None
      };
      let (image, missing) = match poster {
        Some(Ok(image)) => (Some(image), None),
        Some(Err(why)) => (None, Some(why)),
        None => (None, None),
      };
      let file_boundary = !preview && span.start >= viewport.start() && tape.recording_boundary(i);
      let band = if selected {
        0x265954
      } else if highlighted {
        0x425c70
      } else if i % 2 == 0 {
        0x344656
      } else {
        0x2b3b4a
      };
      // Neither transitions nor zoom should shorten a photo's displayed hold.
      let hold = (preview && source.image_sha256.is_some()).then(|| timing.body_duration(i));
      let under_handle =
        handles && show && cell_width < 24. + ((i + 1).ilog10().saturating_sub(1) * 6) as f32;
      let handle =
        handles.then(|| self.shot_handle(i, cell_width, selected, hold, under_handle, cx));
      #[cfg(feature = "visual-tests")]
      let handle = handle.map(|bar| {
        bar.when(self.offscreen && i == 0, |b| {
          b.child(self.measure_monitor("v1-first-handle"))
        })
      });
      let cell = div()
        .id(("timeline-cell", i))
        .when(preview && input_tip::compact(cell_width, thumbnails), |c| {
          c.tooltip(input_tip::picture(
            cx.entity().downgrade(),
            input_tip::Input::Shot {
              row: i,
              handle: false,
            },
          ))
        })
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
      let frame_height = if under_handle {
        track_height
      } else {
        film_height
      } - 2.;
      let poster_area = || {
        let start = i.checked_sub(1).map_or(0, |prev| timing.end_ms(prev));
        let end = timing.end_ms(i) - timing.outgoing(i).duration_ms;
        let pixel = |ms| (fraction(ms) * track_width).round();
        overlays.poster_span(left..right, pixel(start)..pixel(end))
      };
      let tiles = if still {
        if preview && thumbnails == TimelineThumbnails::Filmstrip {
          grid.still_tiles(span, frame_height * 16. / 9.)
        } else {
          None
        }
      } else if show && thumbnails == TimelineThumbnails::HeadTail {
        let area = poster_area();
        // Sample the same edit edges even when the thumbnails move inward.
        let width = area.end - area.start;
        let mut tiles =
          grid.head_tail(span, |t| entry.source_at(t), width, frame_height * 16. / 9.);
        for tile in &mut tiles {
          tile.left += area.start - left;
        }
        Some(tiles)
      } else if let Some(poster) = &image {
        let size = poster.size(0);
        let frame_width = frame_height * size.width.0 as f32 / size.height.0 as f32;
        grid.tiles(span, |t| entry.source_at(t), frame_width)
      } else {
        None
      };
      // Keep the same label and cell geometry while the poster gives way to
      // individual frames. Source Tape uses the same grid in compact windows.
      let pictured = tiles.is_some() || image.is_some();
      let cell = if let Some(why) = missing {
        let area = poster_area();
        let visible = area.start.max(0.)..area.end.min(track_width);
        cell.child(
          placeholder(
            why,
            (visible.end - visible.start - 1.).max(1.),
            frame_height,
          )
          .absolute()
          .top_0()
          .left(px(visible.start - left)),
        )
      } else if still && let (Some(tiles), Some(frame)) = (&tiles, &image) {
        let area = poster_area();
        let inset = area.start - left;
        cell.child(
          div()
            .absolute()
            .top_0()
            .left(px(inset))
            .h(px(frame_height))
            .w(px((area.end - area.start - 1.).max(1.)))
            .overflow_hidden()
            .children(tiles.iter().map(|tile| {
              div()
                .absolute()
                .top_0()
                .left(px(tile.left - inset))
                .w(px((tile.width - 1.).max(1.)))
                .h_full()
                .bg(rgb(BASE))
                .child(fitted_frame(frame.clone()))
            })),
        )
      } else if still {
        let area = poster_area();
        cell.child(
          timeline::still_strip(
            image,
            (area.end - area.start - 1.).max(1.),
            frame_height,
            !preview,
          )
          .absolute()
          .top_0()
          .left(px(area.start - left)),
        )
      } else if let Some(tiles) = tiles {
        let images = self.thumbnails.timeline_strip(
          self.source_dir.as_deref(),
          source,
          tiles.len(),
          |index| tiles[index].source_ms,
          window,
          cx,
        );
        cell.children(
          Tile::display(tiles, images, image.as_ref()).map(|(tile, frame)| {
            let width = (tile.width - 1.).max(1.);
            let body = match frame {
              Ok(frame) => tape_image(frame, width, frame_height),
              Err(why) => placeholder(why, width, frame_height),
            };
            body.absolute().top_0().left(px(tile.left))
          }),
        )
      } else if let Some(frame) = image {
        cell.child(
          tape_image(frame, (cell_width - 1.).max(1.), frame_height)
            .absolute()
            .top_0()
            .left_0(),
        )
      } else {
        cell
      };
      let label_width =
        if compact { 42. } else { 23. } + ((i + 1).ilog10().saturating_sub(1) * 6) as f32;
      #[cfg(feature = "visual-tests")]
      let cell = cell.when(preview && self.offscreen, |cell| {
        cell.child(self.measure_shot_cell(i))
      });
      Some(
        cell
          .when(preview, |cell| {
            cell.on_mouse_down(
              MouseButton::Right,
              cx.listener(move |v, event: &MouseDownEvent, w, cx| {
                cx.stop_propagation();
                let _ = v.open_source_menu(i, event.position, w, cx);
              }),
            )
          })
          .when(
            handles
              && thumbnails == TimelineThumbnails::None
              && cell_width >= 39.
              && (hold.is_none() || cell_width < 136.),
            |cell| {
              let span = overlays.label_span(self.video_label_span(i, left..right));
              if span.end - span.start < 39. {
                return cell;
              }
              let duration = timing.body_duration(i);
              cell.child(
                div()
                  .absolute()
                  .top_0()
                  .left(px(span.start - left + 5.))
                  .max_w(px(span.end - span.start - 7.))
                  .truncate()
                  .text_size(px(10.))
                  .text_color(rgb(0xb3cfe8))
                  .child(format!("{:.2}s", duration as f64 / 1000.)),
              )
            },
          )
          .when(
            preview && !self.comparison.active() && cell_width >= 2.,
            |cell| cell.child(self.video_fade_layer(i, left..right, film_height, &overlays, cx)),
          )
          .when(!handles && cell_width >= label_width, |cell| {
            let label = div()
              .absolute()
              .bottom(px(if flag.is_some() { 3. } else { 0. }))
              .left_0()
              .max_w(px(cell_width - 3.))
              .flex()
              .overflow_hidden()
              .px_1()
              .when(pictured, |d| {
                d.bg(gpui::rgba(if selected { 0x184642eb } else { 0x10171fd6 }))
              })
              .text_size(px(10.))
              .child(div().flex_none().child(format!("{:02}", i + 1)))
              .when(cell_width > 178. && !compact, |d| {
                let title = if preview {
                  self.shot_caption(self.shot_id(entry.index))
                } else {
                  None
                };
                let title = title.unwrap_or_else(|| source.recording_name());
                d.gap_1().child(source_label(title))
              })
              .when_some(hold.filter(|_| cell_width >= 74.), |d, duration| {
                d.gap_1().child(order::photo_hold(duration, cell_width))
              });
            cell.child(label)
          })
          .children(handle)
          .children(stripe)
          .when(file_boundary, |cell| {
            cell.child(
              div()
                .absolute()
                .top_0()
                .bottom_0()
                .left_0()
                .w(px(3.))
                .border_r_1()
                .border_color(rgb(BASE))
                .bg(rgb(TEXT)),
            )
          }),
      )
    });
    let geometry = Rc::new(Cell::new(None));
    #[cfg(feature = "visual-tests")]
    let geometry = if self.offscreen && !preview {
      self.control.tape_strip.clone()
    } else {
      geometry
    };
    let music_bounds = geometry.clone();
    let down = geometry.clone();
    let mark_bounds = geometry.clone();
    let marks = self
      .timeline_play_range()
      .filter(|_| preview && !self.comparison.active())
      .map(|range| selection::RulerMarks::new(viewport, track_width, range));
    let drag = geometry.clone();
    let up = geometry.clone();
    let outside = geometry.clone();
    let wheel = geometry.clone();
    let video_height = track_height + wave_height;
    let motion_top = lanes.ruler + video_height;
    let (graph, markers) = self.motion_lanes(lanes, track_width, motion_top, active);
    let markers = Rc::new(markers);
    let hover_key = self.hovered_key();
    let hit = {
      let markers = markers.clone();
      move |bounds: Bounds<Pixels>, pointer: gpui::Point<Pixels>| {
        let x = f32::from(pointer.x - bounds.left());
        let y = f32::from(pointer.y - bounds.top()) - motion_top;
        lanes
          .section(y)
          .map(|section| (section, markers.hit(section, x, y)))
      }
    };
    let press = hit.clone();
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
        let ruler = ruler::ruler(viewport, track_width, position, hover_ms, marks.as_ref());
        #[cfg(feature = "visual-tests")]
        let ruler = ruler.child(self.measure_monitor("timeline-ruler"));
        strip.child(ruler)
      })
      .child(
        div()
          .absolute()
          .top(px(lanes.ruler))
          .left_0()
          .right_0()
          .h(px(track_height))
          .when(preview && self.primary_hidden_in_monitor(), |d| {
            d.opacity(0.4)
          })
          .children(filmstrip)
          .children(cells)
          .children(overlays.bands)
          .when(
            preview
              && !self.studio.tracks.hide_reuse
              && !self.tape.moving_shot()
              && !self.comparison.active(),
            |track| track.children(self.reuse_bars(track_width)),
          )
          .children(selection)
          .children(self.edit_brackets(track_width, film_height))
          .children(overlays.anchors),
      )
      .children(audio)
      .when(lanes.height() > 0., |strip| strip.child(graph))
      .when(preview, |strip| {
        strip.child(
          self
            .music_clip(track_width, music_height - 1., music_bounds, cx)
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .h(px(music_height - 1.)),
        )
      })
      .when(
        !preview && music_height > 0. && !self.waveforms.hidden,
        |strip| {
          strip.children(
            self
              .music
              .lane(viewport.start()..viewport.end(), viewport.duration())
              .map(|music| {
                music
                  .absolute()
                  .bottom_0()
                  .left(relative(fraction(viewport.start())))
                  .right(relative(1. - fraction(viewport.end())))
                  .h(px(music_height - 1.))
              }),
          )
        },
      )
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
      .when_some(marks.as_ref(), |strip, marks| {
        strip.child(self.timeline_selection(marks, mark_bounds, cx))
      })
      .when(preview, |strip| {
        strip.children(self.preload_ticks(viewport, track_width, lanes.ruler))
      })
      .when_some(hover_ms, |strip, time| {
        strip.child(
          div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(relative(fraction(time)))
            .w(px(1.))
            .bg(rgb(TEXT))
            .when(skim_time.is_some(), |line| {
              line.ml(px(-1.)).w(px(2.)).bg(rgb(ACCENT)).child(
                div()
                  .absolute()
                  .top(px(-2.))
                  .left(px(-3.))
                  .w(px(8.))
                  .h(px(5.))
                  .rounded(px(1.))
                  .bg(rgb(ACCENT)),
              )
            }),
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
      .when(lanes.height() > 0., |strip| {
        strip
          .children(self.scene_camera_gap(lanes, track_width, motion_top, cx))
          .children(markers.group_buttons(self, lanes, track_width, motion_top, cx))
          .child(markers.overlay(motion_top, lanes.height(), hover_key))
      })
      .children(overlays.buttons)
      .children(self.note_markers(
        true,
        |time| viewport.contains(time).then(|| fraction(time)),
        cx,
      ))
      .when_some(hover_key, |strip, key| {
        strip.child(self.key_hint(key, track_width, motion_top))
      })
      .children(self.snap_guide(
        track_width,
        music_height + lanes.height() + wave_height + track_height,
      ))
      .children(self.insertion_line(music_height))
      .children(self.music_guide(track_width, music_height))
      .children(self.transition_guide(
        track_width,
        lanes.ruler,
        film_height,
        music_height + lanes.height() + wave_height + track_height,
      ))
      .children(self.video_fade_guide(
        track_width,
        music_height + lanes.height() + wave_height + track_height,
      ))
      .children(self.fade_guide(track_width, music_height + lanes.height() + wave_height))
      .when(
        self.tape.moving_shot() || self.tape.music_drag.is_some() || self.tape.gain_drag.is_some(),
        |strip| strip.cursor_grabbing(),
      )
      .map(|strip| Self::ruler_gestures(strip, wheel, timeline::Ruler::Tape, cx))
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |view, event: &MouseDownEvent, window, cx| {
          if let Some(bounds) = down.get() {
            let target = if preview && event.position.y - bounds.top() < px(lanes::RULER) {
              DragTarget::Ruler
            } else if let Some((section, marker)) = press(bounds, event.position)
              && view.require_sequence_seek().is_ok()
            {
              if let Some(key) = marker {
                DragTarget::Key(key, event.position)
              } else {
                section.inspect(view, cx);
                DragTarget::Tape
              }
            } else {
              DragTarget::Tape
            };
            view.begin_tape_drag(bounds, event.position, viewport, target, window, cx);
          }
        }),
      )
      .on_mouse_move(cx.listener(move |view, event: &MouseMoveEvent, _, cx| {
        if let Some(bounds) = drag.get() {
          if view.tape.gain_drag.is_some() && !view.horizontal_audio_drag() {
            if event.pressed_button == Some(MouseButton::Left) {
              view.adjust_clip_gain(event.position.y, event.modifiers.alt, false, cx);
            } else {
              view.cancel_clip_gain(cx);
            }
            return;
          }
          if view.tape.music_drag.is_some() {
            if event.pressed_button == Some(MouseButton::Left) {
              view.move_music_drag(event.position, event.modifiers.alt, false, cx);
            } else {
              view.cancel_music_drag(cx);
            }
            return;
          }
          if view.tape.dragging() {
            view.move_tape_drag(bounds, event.position, event.modifiers.alt, false, cx);
            return;
          }
          let marker = hit(bounds, event.position)
            .and_then(|(_, key)| key)
            .filter(|_| view.require_sequence_seek().is_ok());
          let hover = marker.map(Hover::Key).or_else(|| {
            let fraction = (event.position.x - bounds.left()) / bounds.size.width.max(px(1.));
            let time = viewport.hit(f64::from(fraction))?;
            let on_ruler = preview && event.position.y - bounds.top() < px(lanes::RULER);
            Some(Hover::Time(if on_ruler {
              viewport.ruler_time(time)
            } else {
              time
            }))
          });
          if view.tape.hover != hover {
            view.tape.hover = hover;
            cx.notify();
          }
          if !preview && event.pressed_button.is_none() {
            let on_film = event.position.y - bounds.top() < px(track_height);
            let time = hover.map(Hover::time).filter(|_| on_film);
            let _ = view.skim_tape(time, false, cx);
          }
        }
      }))
      .on_hover(cx.listener(move |view, over: &bool, _, cx| {
        if !*over {
          if !preview {
            let _ = view.skim_tape(None, false, cx);
          }
          if view.tape.hover.take().is_some() {
            cx.notify();
          }
        }
      }))
      .on_mouse_up(
        MouseButton::Left,
        cx.listener(move |view, event: &MouseUpEvent, _, cx| {
          if view.tape.gain_drag.is_some() && !view.horizontal_audio_drag() {
            view.adjust_clip_gain(event.position.y, event.modifiers.alt, true, cx);
          } else if view.tape.music_drag.is_some() {
            view.move_music_drag(event.position, event.modifiers.alt, true, cx);
          } else if let Some(bounds) = up.get() {
            view.move_tape_drag(bounds, event.position, event.modifiers.alt, true, cx);
          }
        }),
      )
      .on_mouse_up_out(
        MouseButton::Left,
        cx.listener(move |view, event: &MouseUpEvent, _, cx| {
          if view.tape.gain_drag.is_some() && !view.horizontal_audio_drag() {
            view.cancel_clip_gain(cx);
          } else if let Some(drag) = &view.tape.music_drag {
            // The bottom of the volume graph is silence. A downward drag
            // can naturally end below the lane without leaving A2 in time.
            if drag.adjusting_volume()
              && outside.get().is_some_and(|r| {
                event.position.x >= r.left()
                  && event.position.x < r.right()
                  && event.position.y >= r.bottom()
              })
            {
              view.move_music_drag(event.position, event.modifiers.alt, true, cx);
            } else {
              view.cancel_music_drag(cx);
            }
          } else if view.tape.cancel_move() {
            cx.notify();
          } else if let Some(bounds) = outside.get() {
            view.move_tape_drag(bounds, event.position, event.modifiers.alt, true, cx);
          }
        }),
      );

    let title_key = self.visible[hover.map_or(active, |(row, _)| row)];
    let title_index = self.tape.placements.source(title_key);
    let target = &self.library.clips[title_index];
    let title_flag = self.flags.get(title_index).filter(|_| !preview);
    let mut prefix = None;
    let mut detail = None;
    let title = if let Some(label) = self.move_label() {
      label
    } else if let Some(key) = hover_key {
      if let Some(row) = key.row {
        prefix = Some(format!("{:02}", row + 1));
        self.shot_title(self.visible[row]).to_owned()
      } else {
        prefix = Some(format_time(key.ms));
        "Scene camera".to_owned()
      }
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
      detail = Some(format!("{}  →  {}", label(sample.first), label(second)));
      format!("{:?}  {:.0}%", sample.kind, sample.video_progress() * 100.)
    } else if preview && let (Some(t), Some((row, source_ms))) = (hover_ms, hover) {
      let speed = studio::speed_label(timing.rate_at(row, t as f64));
      detail = Some(format!("{speed}    Source {}", format_time(source_ms)));
      prefix = Some(playhead::format(t));
      self.shot_title(self.visible[row]).to_owned()
    } else if let Some((row, source_ms)) = hover {
      prefix = Some(format!("{:02}    {}", row + 1, format_time(source_ms)));
      format!("{}    {}", target.recording_name(), target.description)
    } else if preview {
      prefix = Some(format!("{:02}", active + 1));
      detail = Some(studio::speed_label(timing.rate_at(active, position as f64)));
      self.shot_title(title_key).to_owned()
    } else {
      target.description.clone()
    };
    // Keep the transport and zoom controls on the full window width. Only
    // the tracks, navigator and audio controls share space with the mixer.
    let tracks = div()
      .flex()
      .flex_col()
      .flex_1()
      .min_w(px(0.))
      .px(px(18.))
      .pb(px(8.))
      .when(
        preview || viewport.duration() > Viewport::MIN_SPAN,
        |panel| panel.child(self.tape_navigator(cx)),
      )
      .children(self.scene_lanes(lanes::GUTTER, track_width, height, window, cx))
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
        row.children(self.music_controls(tape_width, music_position, cx))
      })
      .when(preview && self.studio.timeline_options, |panel| {
        panel.child(self.timeline_options_bar(heights, cx))
      });
    div()
      .flex_none()
      .flex()
      .flex_col()
      .border_t_1()
      .border_color(rgb(0x070809))
      .bg(rgb(0x16191d))
      .child(
        div()
          .flex()
          .flex_col()
          .flex_none()
          .px(px(if packed { 7. } else { 18. }))
          .when(!maps_below, |bar| {
            bar.children(self.version_tracks(width, cx))
          })
          .child(
            div()
              .h(px(if preview { 34. } else { 28. }))
              .flex()
              .items_center()
              .gap(px(if packed {
                1.
              } else if narrow || (preview && toolbar_width < px(1280.)) {
                4.
              } else {
                8.
              }))
              .when(standalone, |bar| {
                bar.child(tool(self.timeline_panel_button(cx)))
              })
              .when(show_modes, |bar| bar.child(self.timeline_modes(width, cx)))
              .when(preview, |bar| {
                bar.child(tool(self.timeline_options_button(cx)))
              })
              .when(preview && !self.comparison.active(), |bar| {
                bar
                  .child(tool(self.mixer_button(cx)))
                  .child(tool(self.snap_button(cx)))
              })
              .when(narrow, |bar| {
                bar.child(
                  div()
                    .id("source-tape-label")
                    .flex_none()
                    .aria_label("Source Tape")
                    .tooltip(hint("Source Tape"))
                    .child(Icon::SourceTape.glyph(TEXT).size(px(17.))),
                )
              })
              .when(!narrow && !tight, |bar| {
                bar.child(
                  self
                    .edit_title()
                    .when(preview && toolbar_width < px(1240.), |d| d.max_w(px(96.))),
                )
              })
              .when(!preview || toolbar_width >= px(930.), |bar| {
                bar.child(timecode(format_time(position)).text_color(rgb(ACCENT)))
              })
              .when(
                if preview {
                  toolbar_width > px(1180.)
                } else {
                  !narrow || (hover.is_none() && skim_time.is_none() && viewport.contains(position))
                },
                |bar| {
                  bar.child(timecode(format!("/ {}", format_time(duration))).text_color(rgb(MUTED)))
                },
              )
              .when_some(skim_time.filter(|_| !packed), |bar, time| {
                bar.child(
                  div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .flex_none()
                    .child(Icon::Skim.glyph(ACCENT).size(px(16.)))
                    .child(timecode(format_time(time)).text_color(rgb(TEXT))),
                )
              })
              .when_some(
                title_flag.filter(|_| !narrow || skim_time.is_none()),
                |bar, flag| bar.child(flag.badge()),
              )
              .children(mark_buttons)
              .child(
                div()
                  .flex_1()
                  .min_w(px(if prefix.is_some() && skim_time.is_none() {
                    24.
                  } else {
                    0.
                  }))
                  .overflow_hidden()
                  .text_color(rgb(if self.tape.moving_shot() {
                    order::INSERT
                  } else if hover.is_some() {
                    TEXT
                  } else {
                    MUTED
                  }))
                  .when(
                    skim_time.is_none() && (!narrow || hover.is_some() || self.tape.moving_shot()),
                    |d| d.child(timeline_caption(prefix, title, detail)),
                  ),
              )
              .when(
                toolbar_width >= px(if preview { 1380. } else { 700. })
                  && viewport.contains(position)
                  && hover.is_none()
                  && skim_time.is_none(),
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
              .children(add_music.map(tool))
              .when(preview, |bar| {
                bar
                  .child(self.notes_button(tight, cx))
                  .child(self.edit_controls(cx).when(packed, |d| d.gap(px(1.))))
              })
              .when(preview, |bar| {
                bar
                  .child(div().h(px(17.)).w(px(1.)).bg(rgb(BORDER)))
                  .child(tool(self.curves_button(cx)))
                  .child(self.waveform_button(tight, cx))
              })
              .child(self.zoom_controls(position, toolbar_width, cx)),
          )
          .children(range_bar)
          .when(preview && self.studio.playback_options, |bar| {
            bar.child(self.playback_options_bar(width, cx))
          }),
      )
      .child(
        div()
          .flex()
          .flex_none()
          .child(tracks)
          .when(mixer_width > px(0.), |row| {
            row.child(self.mixer_panel(mixer_width, cx))
          }),
      )
      .when(maps_below, |body| {
        body.child(
          div()
            .px(px(18.))
            .flex_none()
            .children(self.version_tracks(width, cx)),
        )
      })
  }

  pub(super) fn begin_tape_drag(
    &mut self,
    bounds: Bounds<Pixels>,
    pointer: gpui::Point<Pixels>,
    origin: Viewport,
    target: DragTarget,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.scrub.is_some() || self.tape.dragging() {
      return;
    }
    if self.comparison.active() {
      let fraction = ((pointer.x - bounds.left()) / bounds.size.width.max(px(1.))).clamp(0., 1.);
      let time = origin.time(f64::from(fraction));
      let time = if matches!(target, DragTarget::Ruler) {
        origin.ruler_time(time)
      } else {
        time
      };
      if let Some(cut) = self.tape.map.nearest_cut(time) {
        self.compare_cut(cut, window, cx);
      }
      return;
    }
    self.clear_skim(cx);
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
    if matches!(target, DragTarget::Key(..)) && resume_rate != 0. {
      self.pause_monitor(cx);
    }
    self.tape.drag = Some(Drag {
      origin,
      target,
      bounds,
      time_ms: self.tape_position(),
      resume_rate,
      down_x: pointer.x,
      last_x: None,
      grid: self.snap_grid(
        origin,
        f32::from(bounds.size.width),
        if matches!(target, DragTarget::Mark(_)) {
          snap::Operation::Mark
        } else {
          snap::Operation::Scrub
        },
      ),
      snapped: None,
      last_seek: None,
    });
    self.move_tape_drag(bounds, pointer, false, false, cx);
  }

  pub(super) fn move_tape_drag(
    &mut self,
    bounds: Bounds<Pixels>,
    pointer: gpui::Point<Pixels>,
    free: bool,
    finish: bool,
    cx: &mut Context<Self>,
  ) {
    let x = pointer.x;
    if self.timeline_drag_edge().is_some() {
      self.move_timeline_mark(x, free, finish, cx);
      if finish {
        self.end_timeline_mark(false, cx);
      }
      return;
    }
    if self.tape.moving_shot() {
      self.drag_shot(bounds, x, finish, cx);
      return;
    }
    let fraction =
      |rect: Bounds<Pixels>| f64::from((x - rect.left()) / rect.size.width.max(px(1.)));
    let Some(mut drag) = self.tape.drag.take() else {
      return;
    };
    if let DragTarget::Key(key, start) = drag.target {
      // A click seeks once. Crossing the threshold turns the rest of the
      // gesture into a normal scrub, even if it ends over another diamond.
      if (pointer.x - start.x).abs() <= px(3.) && (pointer.y - start.y).abs() <= px(3.) {
        if finish {
          key.seek(self, cx);
        } else {
          self.tape.drag = Some(drag);
        }
        return;
      }
      key.lane.inspect(self, cx);
      drag.target = DragTarget::Tape;
    }
    // Keep single clicks precise and never change a stationary preview
    // if the reviewer releases Option just before the mouse button.
    if !finish || drag.last_x != Some(x) {
      let raw = drag.origin.time(fraction(drag.bounds));
      drag.snapped = if free || (x - drag.down_x).abs() < px(3.) {
        None
      } else {
        drag.grid.nearest(raw, 0..=drag.origin.duration())
      };
      drag.time_ms = if let Some(hit) = drag.snapped {
        hit.tape_ms
      } else if matches!(drag.target, DragTarget::Ruler) {
        drag.origin.ruler_time(raw)
      } else {
        raw
      };
      drag.last_x = Some(x);
    }
    let position = drag.time_ms;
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
    let count = |cells: usize, limit| {
      (0..cells)
        .filter(|&index| {
          let x = |i: usize| (860. * i as f32 / cells as f32).round();
          include_thumbnail(cells, limit, 860., x(index), x(index + 1))
        })
        .count()
    };
    for limit in [TAPE_THUMBNAILS, ROW_LIMIT] {
      assert_eq!(count(51, limit), 51);
      assert_eq!(count(111, limit), 111.min(limit));
      assert_eq!(count(210, limit), limit);
      assert_eq!(count(1000, limit), 0);
      assert!(!include_thumbnail(4, limit, 860., 0., 1.));
    }
  }
}
