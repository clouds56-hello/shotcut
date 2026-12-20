use super::view::{layer_color, source_label};
use super::*;

mod strip;
use crate::session::TimelineThumbnails;
const LABEL_HEIGHT: f32 = 20.;
const MAX_VISIBLE: usize = 6;

// The gutter names a track, which may carry many different inputs. Label
// the current picture inside its span, leaving its center free. Panoramic
// posters need more room than a standard filmstrip at the same row height.
fn caption_width(span: f32, row: f32, wide: bool, focused: bool) -> Option<f32> {
  if focused && span >= 132. && span >= row * if wide { 7. } else { 3. } {
    Some((span * 0.4).min(192.))
  } else if !wide && row >= 44. && span >= row * 3. {
    Some(span * 0.84)
  } else {
    None
  }
}

#[derive(Clone, Copy, Debug)]
struct Layout {
  row: f32,
  visible: usize,
}

impl Layout {
  fn new(screen: Pixels, count: usize, mode: TimelineThumbnails, requested: u8) -> Self {
    let (auto, budget): (f32, f32) = if screen < px(680.) {
      (30., 90.)
    } else if screen < px(790.) {
      (36., 128.)
    } else if screen < px(940.) {
      (42., 168.)
    } else {
      (48., 252.)
    };
    let row = if mode == TimelineThumbnails::None {
      LABEL_HEIGHT
    } else if requested == 0 {
      // Prefer the entire stack when every eye and its row divider fit.
      // When scrolling is inevitable, keep larger thumbnails.
      let fit = (budget / count.max(1) as f32).floor();
      if count <= MAX_VISIBLE && fit > LABEL_HEIGHT {
        auto.min(fit)
      } else {
        let minimum = if screen < px(680.) { 22. } else { 24. };
        auto.min(fit.max(minimum))
      }
    } else {
      (f32::from(requested) * 0.75)
        .round()
        .clamp(28., budget.min(82.))
    };
    let visible = count.min((budget / row).floor() as usize).min(MAX_VISIBLE);
    Self { row, visible }
  }

  fn limited(mut self, available: f32) -> Self {
    if self.visible > 0 && self.height() > available {
      let budget = available.max(LABEL_HEIGHT);
      self.row = self.row.min(budget);
      self.visible = self.visible.min((budget / self.row).floor() as usize);
    }
    self
  }

  // Keep the same space above V1 as the visible interval moves. In
  // automatic mode share it among the remaining rows so the viewer and
  // playback controls never jump to a different height.
  fn filtered(self, count: usize, auto: bool) -> Self {
    if !auto || count == 0 || self.visible == 0 {
      return self;
    }
    let visible = count
      .min((self.height() / LABEL_HEIGHT).floor() as usize)
      .max(1);
    Self {
      row: self.height() / visible as f32,
      visible,
    }
  }

  fn height(self) -> f32 {
    self.row * self.visible as f32
  }
}

// Cover both ends of the viewport first, then its halves, quarters
// and smaller divisions. Recomputing on each paint keeps pending
// work local to the visible area even during a rapid zoom.
fn overview_pass(start: f64, end: f64) -> u8 {
  if start <= 0. || end >= 1. {
    return 0;
  }
  for pass in 1..=6 {
    let scale = f64::from(1 << pass);
    if (start * scale).ceil() < end * scale {
      return pass;
    }
  }
  7
}

// The time filter is independent of visibility, opacity and solo. A
// hidden input must remain reachable via its eye. Use half-open intervals.
fn layer_rows(stage: &Stage, range: Option<std::ops::Range<u64>>) -> Vec<(usize, &Track)> {
  stage
    .tracks
    .iter()
    .enumerate()
    .rev()
    .filter(|(_, t)| {
      range
        .as_ref()
        .is_none_or(|span| !t.overlapping(span).is_empty())
    })
    .collect()
}

// Anchor the view on a deliberate selection or on the smallest band that
// shows the active tracks. Keep the track order and leave manual scrolling
// alone between changes in that band.
fn band(
  rows: &[(usize, &Track)],
  at: u64,
  selected: Option<&str>,
  max: usize,
) -> (usize, usize, usize) {
  let mut first = usize::MAX;
  let mut last = 0;
  let mut focus = None;
  let mut active = Vec::new();
  for (i, &(_, t)) in rows.iter().enumerate() {
    if selected == Some(&t.id) {
      focus = Some(i)
    }
    if let Some(p) = t.at(at)
      && !t.hidden
      && !p.surface.hidden
      && p.surface.pose_at(at - p.start_ms).opacity > 0.
    {
      active.push(i);
      first = first.min(i);
      last = last.max(i);
    }
  }
  if first == usize::MAX {
    first = focus.unwrap_or(0);
    last = first
  }
  let anchor = focus.unwrap_or(first);
  let centered = anchor.saturating_sub(max / 2);
  let start = if (first..=last).contains(&anchor) {
    // A sparse stack can have gaps on both sides of the selection.
    // Keep the most live neighbors, then prefer a centered selection.
    let lo = (anchor + 1).saturating_sub(max);
    let hi = anchor.min(rows.len().saturating_sub(max));
    (lo..=hi)
      .min_by_key(|&start| {
        let shown =
          active.partition_point(|&i| i < start + max) - active.partition_point(|&i| i < start);
        (max - shown, centered.abs_diff(start))
      })
      .unwrap_or(centered)
  } else {
    centered
  };
  (start.min(rows.len().saturating_sub(max)), first, last)
}

impl Review {
  fn tracks_in_view<'a>(&self, stage: &'a Stage) -> Vec<(usize, &'a Track)> {
    let range = self.shot_window().map(|v| v.start()..v.end()).or_else(|| {
      self.studio.tracks.occupied_only.then(|| {
        let view = self.projected_viewport();
        view.start()..view.end()
      })
    });
    layer_rows(stage, range)
  }

  pub(in crate::review) fn timeline_layer_rows(&self) -> Vec<usize> {
    let Some(stage) = self.tape.recipe.scene.as_deref() else {
      return Vec::new();
    };
    self
      .tracks_in_view(stage)
      .iter()
      .map(|(i, _)| i + 2)
      .collect()
  }

  fn layer_layout(&self, screen: Pixels) -> Layout {
    let count = if self.preview.is_none() {
      0
    } else {
      self
        .tape
        .recipe
        .scene
        .as_ref()
        .map_or(0, |s| s.tracks.len())
    };
    let tracks = &self.studio.tracks;
    let mut layout = Layout::new(screen, count, tracks.thumbnails, tracks.video_height);
    // On a short display the comparison scrolls the whole timeline. Keep
    // the first four automatic rows in that one scroll area with V1.
    if self.comparing_versions() && screen < px(680.) && tracks.video_height == 0 {
      if tracks.thumbnails != TimelineThumbnails::None {
        layout.row = 28.;
      }
      layout.visible = count.min(4);
    }
    if self.comparing_versions() {
      layout
    } else {
      layout.limited(self.layer_height_limit(screen))
    }
  }

  pub(in crate::review) fn layer_height(&self, height: Pixels) -> f32 {
    self.layer_layout(height).height()
  }

  fn empty_track_notice(&self, height: f32, cx: &Context<Self>) -> Div {
    let id = "show-all-layer-tracks";
    let clear = icon_button(id, Icon::ClearFilters, false, "Show all layer tracks").on_click(
      cx.listener(|v, _, w, cx| {
        v.studio.tracks.occupied_only = false;
        v.tape.layers.reveal_track();
        v.focus_player(w, cx);
        cx.notify();
      }),
    );
    #[cfg(feature = "visual-tests")]
    let clear = clear.child(self.measure_monitor(id));
    div()
      .flex_none()
      .h(px(height))
      .flex()
      .items_center()
      .justify_center()
      .gap_2()
      .text_color(rgb(MUTED))
      .child("No layers in this time range")
      .child(clear)
  }

  pub(in crate::review) fn scene_lanes(
    &self,
    gutter: f32,
    width: f32,
    screen: Pixels,
    window: &Window,
    cx: &Context<Self>,
  ) -> Option<Div> {
    let stage = self.tape.recipe.scene.as_deref()?;
    let layout = self.layer_layout(screen);
    let height = layout.height();
    if height == 0. {
      return None;
    }
    let rows = self.tracks_in_view(stage);
    let shot = self.shot_window();
    if rows.is_empty() {
      if shot.is_some() {
        return Some(
          div()
            .flex_none()
            .h(px(height))
            .flex()
            .items_center()
            .justify_center()
            .text_color(rgb(MUTED))
            .text_size(px(12.))
            .child("No additional video layers in this shot"),
        );
      }
      return Some(self.empty_track_notice(height, cx));
    }
    let tracks = &self.studio.tracks;
    let layout = layout.filtered(
      rows.len(),
      (tracks.occupied_only || shot.is_some())
        && tracks.video_height == 0
        && tracks.thumbnails != TimelineThumbnails::None,
    );
    let viewport = shot.unwrap_or_else(|| self.projected_viewport());
    let pos = self.scene_time();
    let pixel = |ms| (viewport.fraction(ms) as f32 * width).round();
    let cue = self.revision_layer();
    let selected = self.scene_target().or_else(|| cue.and_then(|(_, p)| p));
    let state = &self.tape.layers;
    let selected_track = self
      .inspected_track()
      .map(|t| t.id.as_str())
      .or_else(|| cue.map(|(t, _)| t));
    let band = band(&rows, pos, selected_track, layout.visible);
    let first = if state.band.replace(Some(band)) != Some(band) {
      state.lanes.scroll_to_top_of_item(band.0);
      band.0 as f32
    } else {
      -f32::from(state.lanes.offset().y) / layout.row
    };
    let mut requests = vec![];
    let mut lanes = div()
      .id("scene-tracks")
      .flex_none()
      .h(px(height))
      .overflow_y_scroll()
      .track_scroll(&state.lanes)
      .text_size(px(11.));
    let filter = self.layer_filter();
    for (position, (i, t)) in rows.into_iter().enumerate() {
      let index = position as f32;
      let onscreen = index >= first.floor() && index < (first + layout.visible as f32).ceil();
      let mut strip = strip::Strip::new(
        t,
        viewport,
        self.studio.tracks.thumbnails,
        width,
        layout.row - 4.,
      );
      let mut row = div()
        .id(("scene-row", i))
        .h(px(layout.row))
        .flex_none()
        .flex()
        .items_center()
        .border_b_1()
        .border_color(rgb(BASE));
      let active = t.at(self.scene_time()).filter(|p| !filter.hidden(t, p));
      let toggle = self.track_eye(i, t, cx);
      let track_name = if t.name.is_empty() {
        t.id.clone()
      } else {
        t.name.clone()
      };
      let header = self.track_destination(t, i, &track_name, cx);
      row = row.child(
        div()
          .when(selected_track == Some(&t.id), |b| b.bg(rgb(SELECTED)))
          .h_full()
          .flex()
          .items_center()
          .flex_none()
          .gap(px(2.))
          .w(px(gutter))
          .pr(px(2.))
          .text_color(rgb(active.map_or(MUTED, layer_color)))
          .child(toggle)
          .child(self.track_number_button(&t.id, i + 2, &track_name, cx))
          .child(header),
      );
      let mut bars = div()
        .relative()
        .flex_1()
        .h_full()
        .overflow_hidden()
        .bg(rgb(0x111519));
      let visible = strip.visible();
      if onscreen && visible.is_empty() {
        bars = bars.children(self.track_gap(t, i, viewport, width, cx));
      }
      for j in visible {
        let p = &t.placements[j];
        let left = pixel(p.start_ms.max(viewport.start()));
        let right = pixel(p.end_ms.min(viewport.end()));
        let selected = selected == Some(&p.id);
        let live = p.local(pos).is_some();
        let muted = filter.hidden(t, p);
        let asleep = live && p.surface.pose_at(pos - p.start_ms).opacity == 0.;
        let id = p.id.clone();
        let snapshot = self.comparing_versions();
        let seek =
          (snapshot || !live).then_some(shot.map_or(p.start_ms, |v| p.start_ms.max(v.start())));
        let caption = if let Some(name) = self.credited_label(p) {
          name.to_owned()
        } else {
          match &p.source {
            Source::Clip { .. } => self.layer_title(t, p).to_owned(),
            Source::Sequence { snapshot } => format!(
              "{}  ·  r{}",
              if t.name.is_empty() {
                &snapshot.sequence_id
              } else {
                &t.name
              },
              snapshot.revision
            ),
            Source::Animation { animation }
              if !t.name.is_empty() && t.placements.len() == 1 && t.name != animation.label =>
            {
              format!("{}  ·  {}", t.name, animation.label)
            }
            Source::Animation { animation } => animation.label.clone(),
            Source::Text { text, .. } => text.clone(),
            _ => source_label(&p.source),
          }
        };
        let mut tip = format!(
          "{}V{} · {caption}   {} – {}\n{}",
          if snapshot { "Go to start of " } else { "" },
          i + 2,
          format_time(p.start_ms),
          format_time(p.end_ms),
          self.layer_tip(p)
        );
        let hold = self.layer_hold(p);
        if let Some(h) = hold {
          tip.push_str(&format!("\n{}", h.description()));
        }
        let span = (right - left - 1.).max(2.);
        let sampled = onscreen && strip.include(left, right, selected || live);
        let color = layer_color(p);
        let (pictures, wide) = if sampled {
          let (pictures, wide) = strip.pictures(self, p, span, &mut requests);
          (Some(pictures), wide)
        } else {
          (None, false)
        };
        let poster = sampled
          .then(|| self.thumbnails.layer_poster_time(&self.layer_poster_key(p)))
          .flatten();
        let end = p.end_ms.min(viewport.duration());
        let locator = poster.filter(|&ms| {
          span >= 16.
            && (live || selected || span >= 96.)
            && ms != p.start_ms + (end - p.start_ms) / 2
            && (viewport.start()..viewport.end()).contains(&ms)
        });
        if let Some(ms) = poster
          && !self.comparison.active()
        {
          tip.push_str(&format!(
            "\nOption-click to go to the poster at {}",
            format_time(ms)
          ));
        }
        let bar = div()
          .id(("scene-span", i * 2048 + j))
          .group("scene-span")
          .role(gpui::Role::Button)
          .aria_label(tip.clone())
          .absolute()
          .left(px(left))
          .top(px(1.))
          .h(px(layout.row - 2.))
          .w(px(span))
          .rounded(px(3.))
          .bg(rgb(if sampled { 0x20262c } else { color }))
          .text_color(rgb(BASE))
          .overflow_hidden()
          .opacity(if muted || asleep {
            0.32
          } else if selected || live {
            1.
          } else if sampled {
            0.84
          } else {
            0.57
          })
          .when_some(pictures, |b, pictures| {
            b.child(pictures).child(
              div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .h(px(2.))
                .bg(rgb(color)),
            )
          })
          .when(selected, |b| b.border_1().border_color(rgb(TEXT)))
          .when(span > if sampled { 64. } else { 33. }, |b| {
            let text = labels::input_caption(caption).px_1();
            b.child(text.when(sampled, |d| {
              let width = caption_width(span, layout.row, wide, selected || live);
              d.absolute()
                .bottom(px(2.))
                .left_0()
                .max_w(px(width.unwrap_or(span * 0.84)))
                .bg(gpui::rgba(0x080d13cc))
                .text_color(rgb(TEXT))
                .text_size(px(10.))
                .when(width.is_none(), |caption| caption.opacity(0.))
                .group_hover("scene-span", |s| s.opacity(1.).max_w(relative(0.84)))
            }))
          })
          .when_some(
            hold.filter(|h| h.start_ms < viewport.end() && h.end_ms > viewport.start()),
            |bar, h| {
              let x = (pixel(h.start_ms.max(viewport.start())) - left).clamp(0., span);
              let width = span - x;
              bar
                .child(
                  div()
                    .absolute()
                    .top_0()
                    .left(px(x))
                    .right_0()
                    .h(px(2.))
                    .bg(rgb(GOLD)),
                )
                .when(width >= 22., |bar| {
                  bar.child(
                    div()
                      .absolute()
                      .top(px(2.))
                      .right(px(1.))
                      .rounded(px(2.))
                      .bg(gpui::rgba(0x10151de0))
                      .child(Icon::HoldFrame.glyph(GOLD).size(px(15.))),
                  )
                })
            },
          )
          // An off-center poster can be the only visible input in a
          // short flash. Locate it above the strip, away from pose keys.
          .when_some(locator, |bar, ms| {
            bar.child(
              div()
                .absolute()
                .top(px(1.))
                .left(px((pixel(ms) - left - 3.5).clamp(0., span - 9.)))
                .size(px(7.))
                .rounded_full()
                .bg(rgb(ACCENT))
                .border_1()
                .border_color(rgb(BASE)),
            )
          })
          .children(p.surface.keys.iter().filter_map(|k| {
            let ms = p.start_ms + k.time_ms;
            (viewport.contains(ms) && ms < p.end_ms).then(|| {
              div()
                .absolute()
                .left(px((pixel(ms) - left - 2.).max(0.)))
                .bottom(px(0.))
                .w(px(5.))
                .h(px(5.))
                .bg(rgb(BASE))
                .when(sampled, |d| d.border_1().border_color(rgb(GOLD)))
            })
          }))
          .when_else(
            input_tip::compact(span, self.studio.tracks.thumbnails),
            |b| {
              b.tooltip(input_tip::picture(
                cx.entity().downgrade(),
                input_tip::Input::Layer {
                  track: i,
                  id: id.clone(),
                },
              ))
            },
            |b| b.tooltip(hint(tip.clone())),
          )
          .when(!self.comparison.active(), |b| {
            b.cursor_pointer()
              .hover(|b| b.opacity(1.))
              .on_click(cx.listener(move |v, e: &gpui::ClickEvent, w, cx| {
                let target = if e.modifiers().alt {
                  let Some(p) = v
                    .tape
                    .recipe
                    .scene
                    .as_deref()
                    .and_then(|s| s.entries().find(|p| p.id == id))
                  else {
                    return;
                  };
                  let key = v.layer_poster_key(p);
                  let Some(ms) = v
                    .thumbnails
                    .layer_poster_time(&key)
                    .or_else(|| v.thumbnails.layer_card_time(&key))
                  else {
                    return;
                  };
                  if ms >= v.tape.duration() || p.local(ms).is_none() {
                    return;
                  }
                  Some(ms)
                } else {
                  seek
                };
                if let Some(at) = target {
                  v.seek_tape(at, 0., cx)
                }
                if !snapshot {
                  v.select_layer(id.clone(), w, cx)
                }
              }))
          });
        #[cfg(feature = "visual-tests")]
        let bar = match (i, live) {
          (0, true) => bar.child(self.measure_monitor("scene-track-first")),
          (1, true) => bar.child(self.measure_monitor("scene-track-second")),
          (_, true) if matches!(p.source, Source::Frames { .. }) => {
            bar.child(self.measure_monitor("scene-frames"))
          }
          _ => bar,
        };
        #[cfg(feature = "visual-tests")]
        let bar = bar.when(live && i + 1 == stage.tracks.len(), |b| {
          b.child(self.measure_monitor("scene-track-last"))
        });
        bars = bars.child(bar)
      }
      if viewport.contains(pos) {
        bars = bars.child(
          div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(pixel(pos)))
            .w(px(1.))
            .bg(rgb(PLAYHEAD)),
        )
      }
      lanes = lanes.child(row.child(bars));
    }
    // Prioritize the stack under the playhead across rows. Discard any
    // requests that do not win a decoder on this paint, so a fast pan
    // cannot leave hundreds of offscreen samples in a worker queue.
    let spread = requests.len() > 24;
    requests.sort_by_cached_key(|(_, p)| {
      let distance = pos.abs_diff(pos.clamp(p.start_ms, p.end_ms - 1));
      let pass = if spread && distance > 0 {
        1 + overview_pass(viewport.fraction(p.start_ms), viewport.fraction(p.end_ms))
      } else {
        0
      };
      (selected != Some(&p.id), pass, distance)
    });
    self
      .thumbnails
      .schedule_layers(requests.into_iter(), |p| self.layer_input(p), window, cx);
    Some(
      div()
        .relative()
        .flex_none()
        .h(px(height))
        .child(lanes)
        .child(workspace::scroll_indicator(&state.lanes)),
    )
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn current_names_leave_the_center_visible_on_short_and_wide_rows() {
    assert_eq!(caption_width(120., 24., false, true), None);
    assert_eq!(caption_width(164., 24., true, true), None);
    assert_eq!(caption_width(300., 28., true, true), Some(120.));
    assert_eq!(caption_width(300., 28., false, false), None);
    assert_eq!(caption_width(300., 28., false, true), Some(120.));
    assert_eq!(caption_width(900., 48., true, true), Some(192.));
    assert!(caption_width(300., 48., false, false).is_some());
  }
  #[test]
  fn occupancy_uses_visible_time_only_and_keeps_stack_indices() {
    let stage:Stage=serde_json::from_value(json!({"tracks":[
      {"id":"early","placements":[{"id":"a","start_ms":0,"end_ms":400,"source":{"kind":"solid","color":[1,0,0,1]}}]},
      {"id":"empty","placements":[]},
      {"id":"hidden","hidden":true,"placements":[{"id":"b","start_ms":400,"end_ms":600,"source":{"kind":"solid","color":[0,1,0,1]}}]},
      {"id":"after","placements":[{"id":"c","start_ms":600,"end_ms":800,"source":{"kind":"solid","color":[0,0,1,1]}}]}
    ]})).unwrap();
    let numbers = |span| {
      layer_rows(&stage, span)
        .into_iter()
        .map(|(i, _)| i + 2)
        .collect::<Vec<_>>()
    };
    assert_eq!(numbers(None), [5, 4, 3, 2]);
    assert_eq!(numbers(Some(400..600)), [4]);
    assert_eq!(numbers(Some(399..601)), [5, 4, 2]);
    assert!(numbers(Some(420..420)).is_empty());
  }

  #[test]
  fn filtering_keeps_the_viewer_stationary_and_preserves_row_controls() {
    let original = Layout::new(px(540.), 8, TimelineThumbnails::Filmstrip, 0);
    let small = original.limited(63.);
    assert_eq!(small.visible, 2);
    for layout in [small, original, original.limited(1.)] {
      for count in [1, 2, 4, 7, 48] {
        let filtered = layout.filtered(count, true);
        assert!(filtered.row >= LABEL_HEIGHT);
        assert!((filtered.height() - layout.height()).abs() < 0.01);
        assert!(filtered.visible >= 1 && filtered.visible <= count);
      }
    }
  }

  #[test]
  fn fit_short_stacks_and_keep_a_compact_labels_mode() {
    for mode in [
      TimelineThumbnails::Filmstrip,
      TimelineThumbnails::HeadTail,
      TimelineThumbnails::None,
    ] {
      let short = Layout::new(px(530.), 4, mode, 0);
      assert_eq!(short.visible, 4);
      assert!(short.row >= LABEL_HEIGHT && short.height() <= 90.);
      assert_eq!(Layout::new(px(736.), 5, mode, 0).visible, 5);
    }
    let manual = Layout::new(px(530.), 4, TimelineThumbnails::Filmstrip, 96);
    assert_eq!(manual.row, 72.);
    assert_eq!(manual.visible, 1);
    let fit = Layout::new(px(736.), 4, TimelineThumbnails::Filmstrip, 0);
    assert_eq!(fit.visible, 4);
    assert_eq!(fit.row, 32.);
    let compact = Layout::new(px(736.), 4, TimelineThumbnails::None, 96);
    assert_eq!(compact.height(), 80.);
    for h in [560., 680., 780., 920., 1050.] {
      let stack = Layout::new(px(h), 20, TimelineThumbnails::HeadTail, 128);
      assert!((1..=6).contains(&stack.visible));
      assert!(stack.height() < h * 0.3);
    }
  }

  #[test]
  fn auto_fit_keeps_both_ends_of_a_six_track_stack_reachable() {
    for height in [680., 720., 780., 789.] {
      for mode in [TimelineThumbnails::Filmstrip, TimelineThumbnails::HeadTail] {
        let fit = Layout::new(px(height), 6, mode, 0);
        assert_eq!(fit.visible, 6);
        assert!(fit.row > LABEL_HEIGHT && fit.height() <= 128.);
        let scroll = Layout::new(px(height), 7, mode, 0);
        assert!(scroll.row >= 24. && scroll.height() <= 128.);
        let manual = Layout::new(px(height), 6, mode, 52);
        assert_eq!(manual.row, 39.);
        assert_eq!(manual.visible, 3);
      }
    }
  }

  #[test]
  fn overview_decoding_covers_the_viewport_without_stealing_a_cut_from_its_successor() {
    let pass = |i: u32| overview_pass(i as f64 / 64., (i + 1) as f64 / 64.);
    assert_eq!((pass(0), pass(63)), (0, 0));
    assert_eq!((pass(32), pass(31)), (1, 6));
    assert_eq!((pass(16), pass(48)), (2, 2));
    assert_eq!((pass(8), pass(56)), (3, 3));
  }

  #[test]
  fn a_small_view_keeps_active_neighbors_around_the_selected_row() {
    let mut stage = Stage::default();
    for i in 0..10 {
      let id = format!("picture-{i}");
      let p:Placement=serde_json::from_value(json!({"id":id,"start_ms":if i>=6{0}else{500},"end_ms":1000,"source":{"kind":"solid","color":[1,1,1,1]}})).unwrap();
      stage.tracks.push(Track {
        id: format!("track-{i}"),
        name: String::new(),
        hidden: false,
        placements: vec![p],
      })
    }
    assert_eq!(
      band(&layer_rows(&stage, None), 100, Some("track-6"), 3),
      (1, 0, 3)
    );
    assert_eq!(
      band(&layer_rows(&stage, None), 100, Some("track-9"), 3),
      (0, 0, 3)
    );
    assert_eq!(
      band(&layer_rows(&stage, None), 600, Some("track-1"), 3),
      (7, 0, 9)
    );
    // Keep the chosen track visible while its comparison crosses a gap.
    assert_eq!(
      band(&layer_rows(&stage, None), 100, Some("track-1"), 3),
      (7, 0, 3)
    );
    stage.tracks[8].hidden = true;
    // The only live neighbor of track 7 in a two-row window is below it.
    assert_eq!(
      band(&layer_rows(&stage, None), 100, Some("track-7"), 2),
      (2, 0, 3)
    );
  }
}
