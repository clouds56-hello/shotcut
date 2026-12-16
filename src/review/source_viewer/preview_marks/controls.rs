use super::*;
use gpui::{MouseDownEvent, MouseMoveEvent, MouseUpEvent};

use tape::snap;
use viewport::Viewport;

pub(in crate::review) struct PreviewDrag {
  pub(super) original: PreviewMark,
  pub(super) preview: PreviewMark,
  x: Pixels,
  ms_per_pixel: f64,
  moved: bool,
  grid: snap::Grid,
  pub(in crate::review) snapped: Option<snap::Point>,
  #[cfg(feature = "visual-tests")]
  pub(in crate::review) control: &'static str,
}

impl PreviewDrag {
  fn update(&mut self, x: Pixels, free: bool) {
    self.snapped = None;
    let delta = f64::from(f32::from(x - self.x));
    let mark = self.original;
    if delta.abs() < 1. {
      self.preview = mark;
      return;
    }
    self.moved = true;
    let offset = (delta * self.ms_per_pixel).round() as i64;
    let length = match mark.edge {
      Mark::In => mark
        .duration()
        .saturating_add_signed(offset.saturating_neg()),
      Mark::Out => mark.duration().saturating_add_signed(offset),
    }
    .clamp(1, mark.limit);
    // Pushing beyond a media boundary must not silently accept a shorter edit.
    if length == mark.duration() {
      self.preview = mark;
      return;
    }
    let (at, limits) = match mark.edge {
      Mark::In => (
        mark.anchor - length,
        mark.anchor - mark.limit..=mark.anchor - 1,
      ),
      Mark::Out => (
        mark.anchor + length,
        mark.anchor + 1..=mark.anchor + mark.limit,
      ),
    };
    if !free {
      self.snapped = self.grid.nearest(at, limits);
    }
    let length = self
      .snapped
      .map_or(length, |p| p.tape_ms.abs_diff(mark.anchor));
    self.preview = PreviewMark {
      required: length,
      ..mark
    };
  }
}

impl PreviewMark {
  fn label(self) -> &'static str {
    match self.edge {
      Mark::In => "In",
      Mark::Out => "Out",
    }
  }

  fn color(self) -> u32 {
    if self.shortfall() > 0 {
      0xffa371
    } else if self.viewer == Pane::Source {
      SOURCE
    } else {
      ACCENT
    }
  }
}

impl Review {
  fn preview_click(&mut self, action: PreviewAction, window: &mut Window, cx: &mut Context<Self>) {
    if let Err(message) = self.apply_preview_mark(action, window, cx) {
      self.status = Some(message);
    }
    cx.notify();
  }

  pub(in crate::review) fn finish_preview_drag(
    &mut self,
    event: &MouseUpEvent,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if event.button != MouseButton::Left {
      return;
    }
    let Some(mut drag) = self.preview_drag.take() else {
      return;
    };
    drag.update(event.position.x, event.modifiers.alt);
    if self.three_points() == Some(drag.original) {
      if !drag.moved {
        self.preview_click(PreviewAction::Go {}, window, cx);
      } else if drag.preview != drag.original {
        self.preview_click(
          PreviewAction::Adjust {
            duration_ms: drag.preview.duration(),
          },
          window,
          cx,
        );
      }
    }
    cx.notify();
    cx.stop_propagation();
  }

  pub(in crate::review) fn preview_drag_layer(&self, cx: &Context<Self>) -> Stateful<Div> {
    div()
      .id("preview-mark-drag")
      .absolute()
      .inset_0()
      .occlude()
      .cursor_col_resize()
      .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| {
        if let Some(drag) = &mut v.preview_drag {
          if e.pressed_button == Some(MouseButton::Left) {
            drag.update(e.position.x, e.modifiers.alt);
          } else {
            v.preview_drag = None;
          }
          cx.notify();
        }
        cx.stop_propagation();
      }))
  }

  pub(in crate::review) fn preview_grip(
    &self,
    mark: PreviewMark,
    id: &'static str,
    view: Viewport,
    width: f32,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let color = mark.color();
    let label = mark.label();
    let key = if mark.edge == Mark::In {
      "⇧I"
    } else {
      "⇧O"
    };
    let other = if mark.viewer == Pane::Source {
      "Timeline"
    } else {
      "Source"
    };
    let free = if mark.viewer == Pane::Timeline {
      " Hold ⌥ to bypass snapping."
    } else {
      ""
    };
    let title = format!(
      "Preview {label}    {}    Go to {label}    {key}\nDrag to adjust {other} {label}. Esc cancels.{free}",
      format_time(mark.at())
    );
    let grip = div()
      .id(id)
      .role(gpui::Role::Slider)
      .aria_label(format!("Preview {label}"))
      .aria_description(title.clone())
      .tooltip(hint(title))
      .absolute()
      .occlude()
      .cursor_col_resize()
      .w(px(12.))
      .top(px(1.))
      .bottom(px(1.))
      .rounded(px(2.))
      .bg(rgb(BASE))
      .border_1()
      .border_color(rgb(color))
      .hover(|d| d.bg(rgb(SELECTED)).border_color(rgb(TEXT)))
      .flex()
      .items_center()
      .justify_center()
      .child(div().w(px(2.)).h(px(6.)).bg(rgb(color)))
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, e: &MouseDownEvent, w, cx| {
          cx.stop_propagation();
          if v.require_sequence_seek().is_ok() && v.three_points() == Some(mark) {
            v.select_pane(mark.viewer, cx);
            v.focus_player(w, cx);
            v.preview_drag = Some(PreviewDrag {
              original: mark,
              preview: mark,
              x: e.position.x,
              ms_per_pixel: view.span() as f64 / f64::from(width.max(1.)),
              grid: if mark.viewer == Pane::Timeline {
                v.snap_grid(view, width, snap::Operation::Mark)
              } else {
                snap::Grid::default()
              },
              snapped: None,
              moved: false,
              #[cfg(feature = "visual-tests")]
              control: id,
            });
            cx.notify();
          }
        }),
      );
    #[cfg(feature = "visual-tests")]
    let grip = grip.child(self.measure_monitor(id));
    grip
  }

  pub(in crate::review) fn preview_toggle(&self, cx: &Context<Self>) -> Stateful<Div> {
    let shown = !self.studio.hide_preview_marks;
    let action = if shown {
      "Hide preview marks and duration matches"
    } else {
      "Show preview marks and duration matches"
    };
    let button = icon_button(
      "toggle-preview-marks",
      Icon::PreviewMarks,
      shown,
      format!("{action}    Preview a missing mark or match the lengths of two marked ranges."),
    )
    .w(px(22.))
    .on_click(cx.listener(|v, _, _, cx| {
      v.studio.hide_preview_marks = !v.studio.hide_preview_marks;
      cx.notify();
    }));
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor("toggle-preview-marks"));
    button
  }

  pub(in crate::review) fn preview_badge(
    &self,
    side: Pane,
    window: &Window,
    cx: &Context<Self>,
  ) -> Option<Stateful<Div>> {
    let playing = match side {
      Pane::Timeline => self.transport_rate() != 0.,
      Pane::Source => self.source_viewer.as_ref()?.snapshot.playing,
    };
    if playing || self.jog.is_some() || self.clock.editing(window) {
      return None;
    }
    let Some(mark) = self.visible_mark(side) else {
      return self.duration_badge(side, cx);
    };
    let label = mark.label();
    let time = format_time(mark.at());
    let length = format_time(mark.duration());
    let (icon, text, tip, action) = if mark.shortfall() > 0 {
      let missing = format_time(mark.shortfall());
      let other = if side == Pane::Source {
        "timeline"
      } else {
        "source"
      };
      (
        Icon::Fit,
        format!("Short by {missing}"),
        format!(
          "Shorten the {other} selection to {length}    Preview {label} {time}    Missing {missing}"
        ),
        PreviewAction::Fit {},
      )
    } else {
      (
        Icon::Check,
        format!("Set {label}  {time}"),
        format!("Set {label} at {time}    Preview duration {length}"),
        PreviewAction::Adopt {},
      )
    };
    let button = icon_button("preview-mark-action", icon, false, tip)
      .absolute()
      .occlude()
      .bottom(px(8.))
      .right(px(8.))
      .bg(gpui::rgba(0x0c1119ee))
      .h(px(23.))
      .w_auto()
      .px_1()
      .gap_1()
      .child(
        timecode(text)
          .text_size(px(11.))
          .text_color(rgb(mark.color())),
      )
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(|_, _, _, cx| cx.stop_propagation()),
      )
      .on_click(cx.listener(move |v, _, w, cx| {
        if v.three_points() == Some(mark) {
          v.select_pane(side, cx);
          v.focus_player(w, cx);
          v.preview_click(action, w, cx);
        }
      }));
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor("preview-mark-action"));
    Some(button)
  }
}
