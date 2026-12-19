//! Keep dense motion legible without covering the next key. A count can
//! zoom the ruler alone. The diamond still seeks its exact visible key.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub(in crate::review::tape) struct Group {
  pub count: usize,
  pub start_ms: u64,
  pub end_ms: u64,
}

impl Group {
  pub(super) fn merge(key: Key, added: Key) -> Self {
    let mut group = key.group.unwrap_or(Self {
      count: 1,
      start_ms: key.ms,
      end_ms: key.ms,
    });
    group.count += 1;
    group.start_ms = group.start_ms.min(added.ms);
    group.end_ms = group.end_ms.max(added.ms);
    group
  }

  fn can_zoom(self, view: Viewport, width: f32) -> bool {
    let mut close = view;
    close.focus(self.start_ms, self.end_ms);
    close.span() < view.span()
      && (close.fraction(self.end_ms) - close.fraction(self.start_ms)) * f64::from(width) >= 6.
  }
}

impl Markers {
  pub(in crate::review::tape) fn group_buttons(
    &self,
    review: &Review,
    lanes: Lanes,
    width: f32,
    top: f32,
    cx: &Context<Review>,
  ) -> Vec<Stateful<Div>> {
    let mut buttons = Vec::new();
    let viewport = review.tape.viewport;
    if viewport.span() <= Viewport::MIN_SPAN || review.comparing_versions() {
      return buttons;
    }
    // Guard the complete height of each lane even if the speed curve jumps.
    for (id, points) in [
      ("shot-camera-group", &self.camera),
      ("scene-camera-group", &self.scene),
      ("speed-group", &self.speed),
    ] {
      let mut reserved = 0_f32;
      for (index, marker) in points.iter().enumerate() {
        let Some(g) = marker.key.group else { continue };
        if !g.can_zoom(viewport, width) {
          continue;
        }
        let size = 17. + g.count.ilog10() as f32 * 6. + 6.;
        let left_edge = if index == 0 {
          0.
        } else {
          points[index - 1].x + 9.
        };
        let right_edge = points.get(index + 1).map_or(width, |m| m.x - 9.);
        let left = if marker.x + 9. + size <= right_edge && marker.x + 9. >= reserved {
          marker.x + 9.
        } else if marker.x - 9. - size >= reserved.max(left_edge) {
          marker.x - 9. - size
        } else {
          continue;
        };
        reserved = left + size + 2.;
        let hint_text = format!(
          "Zoom to {} keys    {} – {}",
          g.count,
          format_time(g.start_ms),
          format_time(g.end_ms)
        );
        let y = if marker.key.lane == MotionLane::Speed {
          marker
            .y
            .clamp(lanes.camera + lanes.scene + 8., lanes.height() - 8.)
        } else {
          marker.y
        };
        let button = div()
          .id((id, index))
          .role(gpui::Role::Button)
          .absolute()
          .left(px(left))
          .top(px(top + y - 8.))
          .w(px(size))
          .h(px(16.))
          .rounded(px(3.))
          .flex()
          .items_center()
          .justify_center()
          .bg(rgb(BASE))
          .text_color(rgb(marker.color))
          .text_size(px(10.))
          .aria_label(hint_text.clone())
          .tooltip(hint(hint_text))
          .cursor_pointer()
          .hover(|d| d.bg(rgb(BORDER)))
          .child(format!("×{}", g.count))
          .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
          .on_click(cx.listener(move |v, _, w, cx| {
            if v.require_sequence_seek().is_ok() && !v.comparing_versions() {
              v.clear_skim(cx);
              v.zoom_to_marks(g.start_ms..g.end_ms, cx);
              v.focus_player(w, cx);
            }
          }));
        #[cfg(feature = "visual-tests")]
        let button = button.child(review.measure_monitor(id));
        buttons.push(button);
      }
    }
    buttons
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_offer_group_zoom_when_it_would_separate_markers() {
    let mut view = Viewport::fit(200_000);
    let group = Group {
      count: 25,
      start_ms: 21_000,
      end_ms: 21_800,
    };
    assert!(group.can_zoom(view, 690.));
    let pair = Group {
      count: 2,
      start_ms: 21_000,
      end_ms: 21_001,
    };
    assert!(!pair.can_zoom(view, 690.));
    view.focus(group.start_ms, group.end_ms);
    assert!(!group.can_zoom(view, 690.));
  }
}
