//! The drawn ramps, hit targets and mouse gestures all use the audible
//! region, independently of the current zoom or the length of the file.
use super::*;
use gpui::{MouseDownEvent, PathBuilder, point, rgba};
use std::{cell::Cell, ops::Range, rc::Rc};

pub(super) struct Envelope {
  pub region: Region,
  pub visible: Range<u64>,
  pub width: f32,
  pub height: f32,
  pub top: f32,
}

pub(super) fn draw(r: Region, visible: Range<u64>, top: f32, shade: bool) -> impl IntoElement {
  canvas(
    |_, _, _| (),
    move |bounds, _, window, _| {
      let x = |ms| {
        bounds.left()
          + bounds.size.width * ((ms - visible.start) as f32 / (visible.end - visible.start) as f32)
      };
      // With waveforms hidden the title occupies the entire lane. Keep
      // the line under the text and leave the title background intact.
      let rise = if shade {
        (bounds.size.height - px(5.)).max(px(1.))
      } else {
        px(3.)
      };
      let y = |gain| bounds.bottom() - px(1.) - rise * gain;
      for (a, b, head) in [
        (r.tape_in_ms, Handle::FadeIn.time(r), true),
        (Handle::FadeOut.time(r), r.tape_out_ms, false),
      ] {
        let start = visible.start.max(a);
        let end = visible.end.min(b);
        if end <= start {
          continue;
        }
        let level = |ms| {
          let fraction = (ms - a) as f32 / (b - a) as f32;
          if head { fraction } else { 1. - fraction }
        };
        let from = point(x(start), y(level(start)));
        let to = point(x(end), y(level(end)));
        if shade {
          let mut mask = PathBuilder::fill();
          mask.move_to(point(from.x, bounds.top()));
          mask.line_to(from);
          mask.line_to(to);
          mask.line_to(point(to.x, bounds.top()));
          mask.close();
          if let Ok(path) = mask.build() {
            window.paint_path(path, rgba(0x0a0814b0));
          }
        }
        let mut ramp = PathBuilder::stroke(px(1.5));
        ramp.move_to(from);
        ramp.line_to(to);
        if let Ok(path) = ramp.build() {
          window.paint_path(path, rgb(ACCENT));
        }
      }
    },
  )
  .absolute()
  .top(px(top))
  .left_0()
  .w_full()
  .bottom_0()
}

impl Envelope {
  pub fn controls(
    &self,
    view: &Review,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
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
    items
  }
}
