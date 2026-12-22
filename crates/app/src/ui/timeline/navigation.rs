//! Navigate the sequence without seeking the monitor. The pointer and
//! every lane use the same layout, including the fixed label column.
use super::*;
use gpui::{PinchEvent, ScrollEvent};

fn wheel(event: &ScrollEvent) -> gpui::Point<Pixels> {
  event.delta.pixel_delta(px(24.))
}

fn horizontal(event: &ScrollEvent) -> bool {
  let delta = wheel(event);
  delta.x.abs() > delta.y.abs()
}

/// A vertical list owns the wheel even when it has reached its last row.
/// Allow horizontal gestures to reach the timeline underneath it.
pub(super) fn list_scroll(event: &ScrollEvent, _: &mut Window, cx: &mut gpui::App) {
  if !horizontal(event) && !event.modifiers.alt {
    cx.stop_propagation();
  }
}

impl Review {
  fn navigate_timeline(&mut self, view: Viewport, w: &mut Window, cx: &mut Context<Self>) {
    if self.drag.is_some() || self.model.total() == Time::ZERO {
      return;
    }
    if view != self.model.viewport {
      self.apply(timeline(view), w, cx);
    }
    cx.stop_propagation();
  }

  pub(super) fn scroll_timeline(
    &mut self,
    event: &ScrollEvent,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let delta = wheel(event);
    let distance = f32::from(if horizontal(event) { delta.x } else { delta.y });
    let next = if event.modifiers.alt {
      self
        .layout
        .zoom_at(event.position.x.into(), (distance / 120.).exp2())
    } else {
      self.layout.pan(distance)
    };
    self.navigate_timeline(next, w, cx);
  }

  // A keyboard shortcut can suppress GPUI hover until the next mouse
  // move. A pinch after that shortcut still belongs to this scroll area.
  pub(super) fn timeline_pinch(cx: &Context<Self>) -> impl IntoElement {
    let listener = cx.listener(|v, event: &PinchEvent, w, c| {
      let view = v.layout.zoom_at(event.position.x.into(), 1. + event.delta);
      v.navigate_timeline(view, w, c);
    });
    canvas(
      |bounds, w, _| w.insert_hitbox(bounds, gpui::HitboxBehavior::Normal),
      move |_, hitbox, w, _| {
        w.on_mouse_event(move |event: &PinchEvent, phase, w, cx| {
          if phase == gpui::DispatchPhase::Bubble && hitbox.should_handle_scroll(w) {
            listener(event, w, cx);
          }
        });
      },
    )
    .absolute()
    .inset_0()
    .size_full()
  }

  pub(super) fn timeline_scale(&self, cx: &mut Context<Self>) -> Div {
    let at = fraction(&self.model);
    let view = self.layout.view;
    let controls = row().flex_none().gap(px(2.));
    let zoom = format!("{:.2}", view.zoom);
    let label = format!("{}×", zoom.trim_end_matches('0').trim_end_matches('.'));
    let help = "Scroll to pan · Pinch or Option-scroll to zoom at the pointer";
    let scale = if view.zoom == 1. {
      icons::hinted(row().w(px(48.)).justify_center(), "whole-timeline", help)
        .aria_label("Whole timeline")
        .child(mono(label, SOFT, 11.))
    } else {
      let offscreen = !(0.0..=1.0).contains(&((at - view.start) * view.zoom));
      let tint = if offscreen { AMBER } else { SOFT };
      clickable(
        "center-timeline",
        format!("Center the playhead · {label}    {help}"),
      )
      .h(px(25.))
      .rounded(px(5.))
      .hover(|s| s.bg(rgb(HOVER)))
      .child(
        self.trace_control(
          "center-timeline",
          row()
            .min_w(px(48.))
            .gap(px(3.))
            .justify_center()
            .child(Icon::Locate.draw(tint, 14.))
            .child(mono(label, tint, 11.).flex_none()),
        ),
      )
      .on_click(cx.listener(move |v, _, w, c| {
        let centered = v.layout.view.centered(fraction(&v.model), 1.);
        v.navigate_timeline(centered, w, c);
      }))
    };
    controls
      .child(button(
        cx,
        "zoom-out",
        Icon::ZoomOut,
        "Zoom out of timeline    −",
        false,
        timeline(view.centered(at, 0.5)),
      ))
      .child(scale)
      .child(button(
        cx,
        "zoom-in",
        Icon::ZoomIn,
        "Zoom into timeline    +",
        false,
        timeline(view.centered(at, 2.)),
      ))
      .when(self.model.repeat_candidate().is_some(), |row| {
        row.child(self.trace_control(
          "fit-shot",
          div().flex_none().child(button(
            cx,
            "fit-shot",
            Icon::FitShot,
            "Fit current shot in timeline    ⇧0",
            false,
            Action::FitShot {},
          )),
        ))
      })
      .child(button(
        cx,
        "fit",
        Icon::Fit,
        "Fit whole sequence    0",
        false,
        timeline(Viewport::default()),
      ))
  }
}
