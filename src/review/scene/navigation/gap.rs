//! On a sparse track, the visible interval can fall entirely between two
//! inputs. Use its edges for navigation without projecting either image
//! into the blank time or changing the playhead on hover.
use super::*;
use crate::review::viewport::Viewport;

impl Review {
  pub(in crate::review::scene) fn track_gap(
    &self,
    track: &Track,
    index: usize,
    view: Viewport,
    width: f32,
    cx: &Context<Self>,
  ) -> Option<Div> {
    if self.comparing_versions() || self.comparison.active() || width < 64. {
      return None;
    }
    let neighbors = self.track_at(track, view.start());
    let mut row = div()
      .absolute()
      .inset_0()
      .flex()
      .items_center()
      .px_1()
      .text_size(px(10.))
      .text_color(rgb(MUTED));
    if neighbors.previous.is_none() && neighbors.next.is_none() {
      return Some(row.child(if track.placements.is_empty() {
        "Empty track"
      } else {
        "Outside cut"
      }));
    }
    for forward in [false, true] {
      if forward {
        row = row.child(div().flex_1());
      }
      let Some(p) = neighbors.target(forward) else {
        continue;
      };
      let time = p.start_ms;
      let stamp = format_time(time);
      let icon = if forward { Icon::Next } else { Icon::Previous };
      let target = if forward { "next" } else { "previous" };
      let hidden = if self.layer_filter().hidden(track, p) {
        " · Hidden"
      } else {
        ""
      };
      let hint_text = format!(
        "Go to {target} input on V{} · {} · {stamp}{hidden}",
        index + 2,
        self.layer_title(track, p)
      );
      let id = p.id.clone();
      let which = track.id.clone();
      let button = div()
        .id(("track-gap-link", index * 2 + usize::from(forward)))
        .role(gpui::Role::Button)
        .aria_label(hint_text.clone())
        .tooltip(hint(hint_text))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(2.))
        .px_1()
        .cursor_pointer()
        .hover(|b| b.bg(rgb(RAISED)).text_color(rgb(TEXT)))
        .when(forward, |b| b.flex_row_reverse())
        .child(icon.glyph(MUTED).size(px(14.)))
        .when(width >= 216., |b| b.child(stamp))
        .on_click(
          cx.listener(move |v, _, w, cx| v.visit_placement(which.clone(), id.clone(), time, w, cx)),
        );
      #[cfg(feature = "visual-tests")]
      let button = if index == 0 {
        measured(
          self,
          if forward {
            "scene-gap-next"
          } else {
            "scene-gap-prev"
          },
          button,
        )
      } else {
        button
      };
      row = row.child(button);
    }
    Some(row)
  }
}
