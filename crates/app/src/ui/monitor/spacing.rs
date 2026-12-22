//! Temporary separation is an observer control. The percentage in the
//! monitor refers to the image currently shown, even during rapid input.
use super::*;

impl Review {
  pub(in crate::ui) fn can_spread(&self) -> bool {
    let m = &self.model;
    if !m.observing() {
      return false;
    }
    m.observer.spread > 0.
      || [false, true].into_iter().any(|reference| {
        (!reference || m.reference.is_some()) && self.preview.stack_slots(reference) > 1
      })
      || m
        .inspected_scene()
        .and_then(|id| m.project.get(id).ok())
        .is_some_and(
          |e| matches!(&e.object, review_core::Object::Scene2D(stage) if stage.layers.len()>1),
        )
  }

  pub(in crate::ui) fn toggle_stack(&self) -> Action {
    Action::SpreadLayers {
      amount: if self.model.observer.spread > 0. {
        0.
      } else {
        1.
      },
    }
  }

  pub(super) fn spacing_button(&self, width: f32, cx: &mut Context<Self>) -> impl IntoElement {
    let on = self.model.observer.spread > 0.;
    let slots = self
      .preview
      .stack_slots(false)
      .max(if self.model.reference.is_some() {
        self.preview.stack_slots(true)
      } else {
        0
      });
    let title = if on && slots < 2 {
      "Turn off spacing    X    No flat stack in this view".to_string()
    } else if on {
      format!(
        "Collapse layers    X    Scroll to adjust the gap between {slots} layers. Preview only."
      )
    } else {
      "Spread flat layers in Scene only    X    Scroll here to adjust spacing".to_string()
    };
    let shown = self.displayed_angle().spread;
    let command = self.toggle_stack();
    let active = slots > 1;
    let b = clickable("spread-layers", title)
      .flex_none()
      .h(px(29.))
      .min_w(px(29.))
      .justify_center()
      .rounded(px(5.))
      .gap(px(4.))
      .px(px(6.))
      .when(on, |b| b.bg(rgb(SELECTED)))
      .hover(|b| b.bg(rgb(HOVER)))
      .child(Icon::Layers.draw(if on { MINT } else { SOFT }, 17.))
      .when(shown > 0. && width > 550., |b| {
        let s = if active {
          format!("Gap {:.0}%", shown * 100.)
        } else {
          "Actual".into()
        };
        b.child(mono(s, if active { MINT } else { DIM }, 10.5))
      })
      .on_scroll(cx.listener(|v, e: &gpui::ScrollEvent, w, c| {
        let delta = f32::from(e.delta.pixel_delta(px(18.)).y);
        let amount = (v.model.observer.spread + delta / 220.).clamp(0., 2.);
        v.apply(Action::SpreadLayers { amount }, w, c);
        c.stop_propagation();
      }))
      .on_click(cx.listener(move |v, _, w, c| v.apply(command.clone(), w, c)));
    self.trace_control("spread-layers", div().flex_none().child(b))
  }
}
