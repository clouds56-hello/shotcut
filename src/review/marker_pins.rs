//! Dense markers share one target but keep their individual source times.
use super::*;
use gpui::{PathBuilder, point};
use std::ops::Range;

pub(super) const SIZE: f32 = 14.;

#[derive(Debug)]
pub(super) struct Pin {
  pub(super) left: f32,
  pub(super) indices: Range<usize>,
}

impl Pin {
  // Positions arrive in time order with consecutive indices. Anchor each group on its first marker
  // so a dense run cannot swallow the entire ruler.
  pub(super) fn group(width: f32, positions: impl Iterator<Item = (usize, f32)>) -> Vec<Self> {
    let mut pins: Vec<Self> = Vec::new();
    for (index, x) in positions {
      let left = (x - SIZE / 2.).clamp(0., (width - SIZE).max(0.));
      if let Some(pin) = pins.last_mut()
        && left < pin.left + SIZE + 1.
      {
        pin.indices.end = index + 1;
      } else {
        pins.push(Self {
          left,
          indices: index..index + 1,
        });
      }
    }
    pins
  }

  pub(super) fn slot(&self) -> Range<f32> {
    self.left..self.left + SIZE
  }

  pub(super) fn button(
    &self,
    id: &'static str,
    top: f32,
    color: u32,
    tip: String,
    compact: bool,
  ) -> Stateful<Div> {
    div()
      .id((id, self.indices.start))
      .role(gpui::Role::Button)
      .aria_label(tip.clone())
      .absolute()
      .top(px(top))
      .left(px(self.left))
      .size(px(SIZE))
      .cursor_pointer()
      .rounded(px(2.))
      .hover(|s| s.bg(rgb(TEXT)))
      .group("marker-pin")
      .when(compact, |b| {
        // Keep the entire hit target. A short video strip needs to
        // show the picture even when adjacent pins touch.
        let mark = |x| {
          div()
            .absolute()
            .top_0()
            .left(px(x))
            .w(px(5.))
            .h(px(6.))
            .border_1()
            .border_color(rgb(BASE))
            .rounded(px(1.))
            .bg(rgb(color))
        };
        if self.indices.len() > 1 {
          b.child(mark(2.)).child(mark(7.))
        } else {
          b.child(mark(4.5))
        }
      })
      .child(
        div()
          .absolute()
          .inset_0()
          .when(compact, |d| {
            d.opacity(0.).group_hover("marker-pin", |s| s.opacity(1.))
          })
          .child(bookmark(color, self.indices.len() > 1)),
      )
      .tooltip(hint(tip))
  }

  pub(super) fn target(&self, current: Option<usize>) -> usize {
    match current {
      Some(i) if self.indices.contains(&i) && i + 1 < self.indices.end => i + 1,
      _ => self.indices.start,
    }
  }
}

fn bookmark(color: u32, grouped: bool) -> impl IntoElement {
  canvas(
    |_, _, _| {},
    move |bounds, (), window, _| {
      for (inset, fill) in [(0., BASE), (1.4, color)] {
        let mut path = PathBuilder::fill();
        let p = |x, y| bounds.origin + point(px(x), px(y));
        path.move_to(p(1. + inset, inset));
        path.line_to(p(13. - inset, inset));
        path.line_to(p(13. - inset, 14. - inset * 1.4));
        path.line_to(p(7., 11. - inset));
        path.line_to(p(1. + inset, 14. - inset * 1.4));
        path.close();
        if let Ok(path) = path.build() {
          window.paint_path(path, rgb(fill));
        }
      }
      if grouped {
        let mut plus = PathBuilder::stroke(px(1.4));
        let p = |x, y| bounds.origin + point(px(x), px(y));
        plus.move_to(p(4.5, 5.5));
        plus.line_to(p(9.5, 5.5));
        plus.move_to(p(7., 3.));
        plus.line_to(p(7., 8.));
        if let Ok(path) = plus.build() {
          window.paint_path(path, rgb(BASE));
        }
      }
    },
  )
  .absolute()
  .inset_0()
  .size_full()
}
