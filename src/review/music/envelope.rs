//! The drawn ramps, hit targets and mouse gestures all use the audible
//! region, independently of the current zoom or the length of the file.
use super::*;
use gpui::{MouseDownEvent, rgba};
use std::{cell::Cell, ops::Range, rc::Rc};

pub(super) struct Envelope {
  pub region: Region,
  pub visible: Range<u64>,
  pub width: f32,
  pub height: f32,
  pub top: f32,
}

impl FadeEdge {
  pub(in crate::review::music) fn music_curve_id(self) -> &'static str {
    match self {
      Self::In => "music-curve-in",
      Self::Out => "music-curve-out",
    }
  }
}

impl Envelope {
  pub fn controls(
    &self,
    view: &Review,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    graph: &volume::Graph,
    wave_visible: bool,
    cx: &Context<Review>,
  ) -> Vec<Stateful<Div>> {
    let r = self.region;
    let active = view.tape.music_drag.as_ref().and_then(|d| match d.kind {
      drag::Kind::Edge(handle) => Some(handle),
      _ => None,
    });
    let enabled = view.can_move_music();
    let mut items = Vec::new();
    if (!enabled && view.tape.music_drag.is_none())
      || self.width < 12.
      || self.height - self.top < 10.
    {
      return items;
    }
    let width = (self.width / 2.).min(11.);
    let x = |handle: Handle| {
      let t = handle.time(r).clamp(self.visible.start, self.visible.end);
      self.width * (t - self.visible.start) as f32 / (self.visible.end - self.visible.start) as f32
    };
    let split = ((x(Handle::FadeIn) + x(Handle::FadeOut)) / 2.).clamp(width, self.width - width);
    let fade_height = ((self.height - self.top) * 0.5).clamp(6., 11.);
    let trim_top = self.top + fade_height;
    for handle in [
      Handle::TrimIn,
      Handle::TrimOut,
      Handle::FadeIn,
      Handle::FadeOut,
    ] {
      let time = handle.time(r);
      if !(self.visible.start..=self.visible.end).contains(&time) {
        continue;
      }
      let fade = matches!(handle, Handle::FadeIn | Handle::FadeOut);
      let left = match handle {
        Handle::TrimIn => 0.,
        Handle::TrimOut => self.width - width,
        Handle::FadeIn => (x(handle) - width / 2.).clamp(0., split - width),
        Handle::FadeOut => (x(handle) - width / 2.).clamp(split, self.width - width),
      };
      let label = format!("A2  ·  {}", handle.display(r));
      let tip =
        format!("{label}\nDrag to adjust. Double-click to reset. Hold ⌥ for free movement.");
      let selected = active == Some(handle);
      let color = if selected {
        GOLD
      } else if fade {
        ACCENT
      } else {
        LILAC
      };
      let rect = bounds.clone();
      let item = div()
        .id(handle.id())
        .role(gpui::Role::Slider)
        .aria_label(label)
        .aria_description(tip.clone())
        .absolute()
        .left(px(left))
        .top(px(if fade { self.top } else { trim_top }))
        .h(px(if fade {
          fade_height
        } else {
          self.height - trim_top
        }))
        .w(px(width))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(2.))
        .child(div().rounded(px(2.)).bg(rgb(color)).when_else(
          fade,
          |square| square.size(px(7.)).border_1().border_color(rgb(BASE)),
          |edge| edge.w(px(3.)).h(relative(0.83)),
        ))
        .when(enabled, |item| {
          item
            .occlude()
            .cursor_col_resize()
            .tooltip(hint(tip))
            .hover(|s| s.bg(rgba(0xffffff38)))
            .on_mouse_down(
              MouseButton::Left,
              cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                cx.stop_propagation();
                if let Some(bounds) = rect.get() {
                  v.begin_music_drag(drag::Kind::Edge(handle), bounds, e, w, cx);
                }
              }),
            )
        });
      #[cfg(feature = "visual-tests")]
      let item = item.when(view.offscreen && enabled, |i| {
        i.child(view.measure_monitor(handle.id()))
      });
      items.push(item);
    }
    if wave_visible {
      for edge in [FadeEdge::In, FadeEdge::Out] {
        let Some(grip) = waveforms::CurveGrip::new(
          r.envelope(),
          edge,
          &self.visible,
          self.width,
          self.height,
          self.top,
        ) else {
          continue;
        };
        let selected = view
          .tape
          .music_drag
          .as_ref()
          .is_some_and(|d| matches!(d.kind,drag::Kind::Curve(edit,_) if edit.edge==edge));
        if !selected && graph.key_near_grip(&grip, self.width, self.height, self.top) {
          continue;
        }
        let rect = bounds.clone();
        let id = edge.music_curve_id();
        let item = grip
          .element(id, "A2", selected, enabled)
          .when(enabled, |item| {
            item.on_mouse_down(
              MouseButton::Left,
              cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                cx.stop_propagation();
                if let Some(bounds) = rect.get() {
                  v.begin_music_drag(drag::Kind::Curve(grip.drag, e.position.y), bounds, e, w, cx);
                }
              }),
            )
          });
        #[cfg(feature = "visual-tests")]
        let item = item.when(view.offscreen && enabled, |d| {
          d.child(view.measure_monitor(id))
        });
        items.push(item);
      }
    }
    items
  }
}
