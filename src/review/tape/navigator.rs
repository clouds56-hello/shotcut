//! The slim overview uses the entire tape's clock at every zoom. Only the
//! detail tracks move under the navigator.
use super::*;
use gpui::{MouseDownEvent, MouseMoveEvent, MouseUpEvent, fill, point};
use std::{cell::Cell, ops::Range, rc::Rc};

pub(super) const HEIGHT: f32 = 18.;

// Each mark is a real join. Limit both allocation and per-frame painting when
// the project has more edits than the available display pixels.
fn divisions(times: impl ExactSizeIterator<Item = u64>, full: Viewport) -> Vec<f32> {
  let stride = times.len().div_ceil(512).max(1);
  times
    .step_by(stride)
    .map(|at| full.fraction(at) as f32)
    .collect()
}

fn focus_window(view: Viewport, previous: Option<Viewport>, fraction: f64) -> Viewport {
  let mut next = view;
  let at = Viewport::fit(view.duration()).time(fraction);
  next.inspect_at(at, None, previous);
  next
}

impl Review {
  // Keep the controls on either side of the locator stationary when the
  // playhead crosses a viewport edge. The arrow points toward the hidden frame.
  pub(in crate::review) fn playhead_locator(
    &self,
    id: &'static str,
    view: Viewport,
    at: Option<u64>,
    center: impl Fn(&mut Review, &mut Window, &mut Context<Review>) + 'static,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let outside = at.is_some_and(|t| !view.contains(t));
    let (icon, title) = match at {
      None => (Icon::Locate, "Playhead outside this tape"),
      Some(t) if t < view.start() => (Icon::PlayheadLeft, "Show the playhead to the left"),
      Some(t) if t > view.end() => (Icon::PlayheadRight, "Show the playhead to the right"),
      _ => (Icon::Locate, "Center the view on the playhead"),
    };
    let button = icon_button(id, icon, outside, title);
    if !view.zoomed() || view.pinned() || at.is_none() {
      return button.opacity(0.38).cursor_default();
    }
    #[cfg(feature = "visual-tests")]
    let button = button.when(self.offscreen, |b| b.child(self.measure_monitor(id)));
    button.on_click(cx.listener(move |v, _, w, cx| center(v, w, cx)))
  }

  fn navigator_divisions(&self, full: Viewport) -> Vec<f32> {
    if self.files.active() {
      divisions(self.files.file_tape_boundaries(), full)
    } else {
      let map = &self.tape.map;
      divisions(
        (1..map.entries().len()).map(|row| map.timing().cut_ms(row)),
        full,
      )
    }
  }

  // Resolve the active shot independently of the number of visible ticks.
  // In a transition the incoming shot takes over at the real overlap midpoint.
  fn navigator_selection(&self, at: u64) -> Option<Range<u64>> {
    if self.files.active() {
      self.files.selected_file_span()
    } else {
      let timing = self.tape.map.timing();
      let (row, _) = timing.at(at)?;
      Some(timing.placement_range(row))
    }
  }

  fn move_navigator(&mut self, bounds: Bounds<Pixels>, x: Pixels, cx: &mut Context<Self>) {
    let Some(grab) = self.tape.thumb_grab else {
      return;
    };
    self.tape.viewport.move_thumb(
      f32::from(x - bounds.left()) - grab,
      f32::from(bounds.size.width),
    );
    self.tape.detached = self
      .overview_position()
      .is_none_or(|t| !self.tape.viewport.contains(t));
    self.tape.hover = None;
    cx.stop_propagation();
    cx.notify();
  }

  fn hidden_range_button(
    &self,
    spans: &[hidden::HiddenRange],
    cx: &Context<Self>,
  ) -> Option<Stateful<Div>> {
    let next = hidden::destination(spans, self.scene_time(), false)?;
    let count = spans.len();
    let unit = if next.frames == 1 { "frame" } else { "frames" };
    let tip = format!(
      "Go to {} – {} · {} {unit} with all layers hidden in the edit    Shift-click for previous",
      format_time(next.start_ms),
      format_time(next.end_ms),
      next.frames,
    );
    let button = icon_button("hidden-ranges", Icon::Hidden, true, tip)
      .h(px(HEIGHT))
      .w(px(24. + 7. * count.to_string().len() as f32))
      .gap(px(3.))
      .text_size(px(10.))
      .child(count.to_string());
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor("hidden-ranges"));
    Some(
      button.on_click(cx.listener(|v, e: &gpui::ClickEvent, w, cx| {
        let Some(span) =
          hidden::destination(v.tape.hidden_ranges(), v.scene_time(), e.modifiers().shift)
        else {
          return;
        };
        v.clear_skim(cx);
        v.select_timeline(cx);
        v.seek_tape(span.first_frame_ms, 0., cx);
        v.focus_player(w, cx);
        cx.notify()
      })),
    )
  }

  pub(in crate::review) fn compact_timeline(&self, width: Pixels, cx: &Context<Self>) -> Div {
    let label = self
      .tape
      .map
      .timing()
      .at(self.tape_position())
      .and_then(|(row, _)| {
        self.visible.get(row).map(|&key| {
          let id = self.shot_id(key);
          format!("{:02}   {}", row + 1, self.shot_caption(id).unwrap_or(id))
        })
      });
    // Keep the rail still under the mouse as shot names and clocks change.
    let title_width = (width * 0.16).min(px(214.));
    div()
      .flex()
      .flex_none()
      .h(px(36.))
      .bg(rgb(PANEL))
      .border_t_1()
      .border_color(rgb(BORDER))
      .px_3()
      .gap_3()
      .items_center()
      .when(self.project.is_none(), |bar| {
        bar.child(self.timeline_panel_button(cx))
      })
      .when(
        self.preview.is_some() && !self.comparing_versions() && !self.comparison.active(),
        |bar| bar.child(self.timeline_modes(width, cx)),
      )
      .child(
        div()
          .id("compact-shot")
          .w(title_width)
          .flex_none()
          .truncate()
          .text_color(rgb(TEXT))
          .when_some(label, |d, title| {
            d.tooltip(hint(title.clone())).child(title)
          }),
      )
      .child(self.navigator(true, cx))
  }

  pub(in crate::review) fn tape_navigator(&self, cx: &Context<Self>) -> Div {
    self.navigator(false, cx)
  }

  fn navigator(&self, compact: bool, cx: &Context<Self>) -> Div {
    let position = self.overview_position();
    let full = Viewport::fit(self.tape.viewport.duration());
    let viewport = if compact { full } else { self.tape.viewport };
    let cuts = self.navigator_divisions(full);
    let hidden = (self.preview.is_some() && !self.files.active() && !self.comparison.active())
      .then(|| self.tape.hidden_ranges().clone())
      .filter(|spans| !spans.is_empty());
    let hidden_button = hidden
      .as_deref()
      .and_then(|spans| self.hidden_range_button(spans, cx));
    let selection = self.timeline_play_range();
    let selected = position
      .filter(|_| viewport.fitted())
      .and_then(|at| self.navigator_selection(at));
    let scrub = compact || viewport.pinned();
    let interactive = scrub || viewport.duration() > Viewport::MIN_SPAN;
    let label = if compact {
      "Click or drag to seek across the full sequence    T  Show tracks"
    } else if viewport.pinned() {
      "Scrub the timeline with the fixed playhead"
    } else if !interactive {
      "Timeline overview"
    } else if viewport.fitted() {
      "Click or drag to magnify a region without seeking"
    } else {
      "Drag the highlighted range or click outside it to pan without seeking"
    };
    let geometry = Rc::new(Cell::new(None));
    let down = geometry.clone();
    let drag = geometry.clone();
    let finish = geometry.clone();
    let release =
      move |view: &mut Self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>| {
        if view.tape.drag.is_some()
          && let Some(bounds) = finish.get()
        {
          view.move_tape_drag(bounds, event.position, event.modifiers.alt, true, cx);
        }
        if view.tape.thumb_grab.is_some() {
          // The last pointer event may be a release outside the rail.
          if let Some(bounds) = finish.get() {
            view.move_navigator(bounds, event.position.x, cx);
          }
          view.tape.thumb_grab = None;
          cx.notify();
        }
      };
    let rail = div()
      .id("tape-navigator")
      .relative()
      .flex_1()
      .min_w(px(0.))
      .h_full()
      .aria_label(label)
      .tooltip(hint(label))
      .when(interactive, |d| d.cursor_pointer())
      .child(
        canvas(
          move |bounds, _, _| geometry.set(Some(bounds)),
          move |bounds, (), window, _| {
            let width = f32::from(bounds.size.width);
            if width <= 2. {
              return;
            }
            let (left, size) = viewport.thumb(width);
            let mut bar = |x: f32, w: f32, inset: f32, color| {
              window.paint_quad(fill(
                Bounds::from_corners(
                  point(bounds.left() + px(x), bounds.top() + px(inset)),
                  point(bounds.left() + px(x + w), bounds.bottom() - px(inset)),
                ),
                rgb(color),
              ));
            };
            bar(0., width, 5., 0x394855);
            if viewport.fitted() {
              if let Some(range) = selected {
                let start = full.fraction(range.start) as f32;
                let end = full.fraction(range.end) as f32;
                bar(start * width, (end - start) * width, 5., 0x477d7a);
              }
            } else {
              bar(left, size, 4., 0x477d7a);
            }
            let mut last = -4.;
            for fraction in &cuts {
              let x = (width * fraction).round();
              if x - last >= 4. && x < width {
                bar(x, 1., 4., BASE);
                last = x;
              }
            }
            if !viewport.fitted() {
              let edge = size.min(2.);
              bar(left, edge, 4., ACCENT);
              bar(left + size - edge, edge, 4., ACCENT);
            }
            if let Some(spans) = &hidden {
              // Paint on the overview, independent of the detail viewport.
              // Keep one-frame gaps legible even on a very long tape.
              let mut right = 0.0_f32;
              for span in spans.iter() {
                let start = (width * full.fraction(span.start_ms) as f32).min(width - 2.);
                let end = (width * full.fraction(span.end_ms) as f32).max(start + 2.);
                if end > right {
                  let left = start.max(right);
                  bar(left, end - left, 6., GOLD);
                  right = end;
                }
              }
            }
            if let Some(position) = position {
              bar(
                (width - 2.) * full.fraction(position) as f32,
                2.,
                2.,
                PLAYHEAD,
              );
            }
            if let Some(range) = selection {
              let start = (width * full.fraction(range.start) as f32).min(width - 1.);
              let end = width * full.fraction(range.end) as f32;
              window.paint_quad(fill(
                Bounds::from_corners(
                  point(bounds.left() + px(start), bounds.bottom() - px(3.)),
                  point(
                    bounds.left() + px(end.max(start + 1.)),
                    bounds.bottom() - px(1.),
                  ),
                ),
                rgb(selection::MARK_COLOR),
              ));
            }
          },
        )
        .size_full(),
      )
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |view, event: &MouseDownEvent, window, cx| {
          if !interactive || view.scrub.is_some() || view.tape.dragging() {
            return;
          }
          if let Some(bounds) = down.get() {
            if scrub {
              view.begin_tape_drag(bounds, event.position, full, DragTarget::Tape, window, cx);
              return;
            }
            view.focus_player(window, cx);
            view.clear_skim(cx);
            let x = f32::from(event.position.x - bounds.left());
            let width = f32::from(bounds.size.width).max(1.);
            let current = view.tape.viewport;
            let (left, size) = current.thumb(width);
            if current.fitted() || !(left..=left + size).contains(&x) {
              view.tape.viewport =
                focus_window(current, view.tape_zoom_return(), f64::from(x / width));
            }
            // Preserve the point under the pointer, even at a clamped end or
            // when a very short interval has a minimum-width grab handle.
            view.tape.thumb_grab = Some(x - view.tape.viewport.thumb(width).0);
            view.tape.hover = None;
            cx.stop_propagation();
            cx.notify();
          }
        }),
      )
      .on_mouse_move(cx.listener(move |view, event: &MouseMoveEvent, _, cx| {
        if let Some(bounds) = drag.get() {
          if view.tape.drag.is_some() {
            view.move_tape_drag(bounds, event.position, event.modifiers.alt, false, cx);
          } else {
            view.move_navigator(bounds, event.position.x, cx);
          }
        }
      }))
      .on_mouse_up(MouseButton::Left, cx.listener(release.clone()))
      .on_mouse_up_out(MouseButton::Left, cx.listener(release));
    #[cfg(feature = "visual-tests")]
    let rail = rail.when(interactive && self.offscreen, |d| {
      d.child(self.measure_monitor("tape-navigator"))
    });
    let clock_width =
      px(format_time(viewport.duration()).len() as f32 * if compact { 7.5 } else { 6.2 });
    let clock = |ms| {
      timecode(format_time(ms))
        .flex_none()
        .w(clock_width)
        .text_size(px(if compact { 12. } else { 10. }))
        .text_color(rgb(MUTED))
    };
    div()
      .flex()
      .map(|bar| {
        if compact {
          bar.flex_1().min_w(px(0.)).h(px(24.))
        } else {
          bar.flex_none().h(px(HEIGHT))
        }
      })
      .items_center()
      .gap_2()
      .child(if compact {
        clock(position.unwrap_or_default()).text_color(rgb(ACCENT))
      } else {
        clock(viewport.start())
      })
      .children(hidden_button)
      .child(rail)
      .child(clock(viewport.end()).text_right())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn overview_preserves_uneven_cuts_and_limits_dense_marks_to_real_joins() {
    let full = Viewport::fit(10_000);
    assert_eq!(
      divisions([2500, 3750, 8750].into_iter(), full),
      [0.25, 0.375, 0.875]
    );
    let dense = divisions((0..2000_u32).map(|n| 3 + 5 * u64::from(n)), full);
    assert_eq!(dense.len(), 500);
    for (n, fraction) in dense.iter().enumerate() {
      assert_eq!(full.time(f64::from(*fraction)), 3 + 20 * n as u64);
    }
  }

  #[test]
  fn overview_focus_uses_the_last_scale_and_clamps_both_edges() {
    let full = Viewport::fit(60_000);
    let first = focus_window(full, None, 0.);
    assert_eq!(first.start()..first.end(), 0..7746);
    assert!((first.zoom_fraction() - 0.5).abs() < 0.001);
    let mut previous = full;
    previous.window_from(40_000, 7_200);
    let mid = focus_window(full, Some(previous), 0.25);
    assert_eq!(mid.start()..mid.end(), 11_400..18_600);
    let end = focus_window(mid, None, 1.);
    assert_eq!(end.start()..end.end(), 52_800..60_000);
  }
}
