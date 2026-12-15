//! A wipe is a mask on the two already matched pictures. It has no clock
//! and does not change the active edit, its audio or the camera recipe.
mod view;
use super::*;
use gpui::{Bounds, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Point};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Axis {
  #[default]
  Vertical,
  Horizontal,
}

// Store one ten-thousandth of the visible picture. Quantize once, so a
// serialized divider and its watch cursor round-trip exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "f64", into = "f64")]
struct Position(u16);

impl Default for Position {
  fn default() -> Self {
    Self(5000)
  }
}

impl TryFrom<f64> for Position {
  type Error = &'static str;

  fn try_from(value: f64) -> Result<Self, Self::Error> {
    if !(0. ..=1.).contains(&value) {
      return Err("Use a wipe position between 0 and 1.");
    }
    Ok(Self((value * 10000.).round() as u16))
  }
}

impl From<Position> for f64 {
  fn from(value: Position) -> Self {
    f64::from(value.0) / 10000.
  }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub(super) struct Wipe {
  axis: Axis,
  position: Position,
  reversed: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Change {
  axis: Option<Axis>,
  position: Option<f64>,
  reversed: Option<bool>,
}

impl Wipe {
  pub(super) fn updated(self, change: Change) -> Result<Self, &'static str> {
    if change.axis.is_none() && change.position.is_none() && change.reversed.is_none() {
      return Err("Choose a wipe axis, position or side order.");
    }
    Ok(Self {
      axis: change.axis.unwrap_or(self.axis),
      position: change
        .position
        .map(Position::try_from)
        .transpose()?
        .unwrap_or(self.position),
      reversed: change.reversed.unwrap_or(self.reversed),
    })
  }

  fn fraction(self) -> f32 {
    f64::from(self.position) as f32
  }

  fn first(self) -> Side {
    if self.reversed { Side::B } else { Side::A }
  }

  pub(super) fn visible(self, side: Side) -> bool {
    if side == self.first() {
      self.position.0 > 0
    } else {
      self.position.0 < 10000
    }
  }

  // Always measure on the part of the image that can be seen, excluding
  // pillarboxes and any content outside a magnified viewer.
  fn masks(self, picture: Bounds<Pixels>) -> [Bounds<Pixels>; 2] {
    let mut first = picture;
    let mut second = picture;
    match self.axis {
      Axis::Vertical => {
        first.size.width *= self.fraction();
        second.origin.x = first.right();
        second.size.width -= first.size.width;
      }
      Axis::Horizontal => {
        first.size.height *= self.fraction();
        second.origin.y = first.bottom();
        second.size.height -= first.size.height;
      }
    }
    [first, second]
  }
}

#[derive(Clone, Copy)]
pub(super) struct Drag {
  start: Point<Pixels>,
  span: Pixels,
  original: Wipe,
}

impl Drag {
  fn moved(self, pointer: Point<Pixels>) -> Wipe {
    let delta = pointer - self.start;
    let distance = match self.original.axis {
      Axis::Vertical => delta.x,
      Axis::Horizontal => delta.y,
    };
    let fraction = self.original.fraction() + distance / self.span.max(px(1.));
    Wipe {
      position: Position::try_from(f64::from(fraction.clamp(0., 1.)))
        .unwrap_or(self.original.position),
      ..self.original
    }
  }
}

impl Review {
  fn begin_wipe(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
    let Some(bounds) = self.viewer.visible_picture() else {
      return;
    };
    self.focus_player(window, cx);
    let Some(session) = self.versions.as_mut().filter(|s| s.layout == Layout::Wipe) else {
      return;
    };
    if event.click_count >= 2 {
      session.wipe.position = Position::default();
    } else {
      session.wipe_drag = Some(Drag {
        original: session.wipe,
        start: event.position,
        span: match session.wipe.axis {
          Axis::Vertical => bounds.size.width,
          Axis::Horizontal => bounds.size.height,
        },
      });
    }
    cx.stop_propagation();
    cx.notify();
  }

  pub(in crate::review) fn dragging_wipe(&self) -> bool {
    self
      .versions
      .as_ref()
      .is_some_and(|s| s.wipe_drag.is_some())
  }

  pub(in crate::review) fn cancel_wipe(&mut self, cx: &mut Context<Self>) {
    if let Some(session) = &mut self.versions
      && let Some(drag) = session.wipe_drag.take()
    {
      session.wipe = drag.original;
      cx.notify();
    }
  }

  pub(in crate::review) fn finish_wipe(
    &mut self,
    event: &MouseUpEvent,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if event.button == MouseButton::Left
      && let Some(session) = &mut self.versions
      && let Some(drag) = session.wipe_drag.take()
    {
      session.wipe = drag.moved(event.position);
      cx.stop_propagation();
      cx.notify();
    }
  }

  pub(in crate::review) fn vertical_wipe(&self) -> bool {
    self
      .versions
      .as_ref()
      .is_some_and(|s| s.wipe.axis == Axis::Vertical)
  }

  pub(in crate::review) fn wipe_layer(&self, cx: &Context<Self>) -> Stateful<Div> {
    div()
      .id("wipe-drag")
      .absolute()
      .inset_0()
      .occlude()
      .when_else(
        self.vertical_wipe(),
        |d| d.cursor_col_resize(),
        |d| d.cursor_row_resize(),
      )
      .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| {
        if let Some(session) = &mut v.versions
          && let Some(drag) = session.wipe_drag
        {
          if e.pressed_button == Some(MouseButton::Left) {
            session.wipe = drag.moved(e.position);
          } else {
            session.wipe_drag = None;
          }
          cx.notify();
        }
        cx.stop_propagation();
      }))
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::{point, size};

  #[test]
  fn the_same_visible_rect_drives_clipping_and_drag_distance() {
    let frame = Bounds::new(point(px(50.), px(120.)), size(px(640.), px(360.)));
    for axis in [Axis::Vertical, Axis::Horizontal] {
      let vertical = axis == Axis::Vertical;
      let wipe = Wipe {
        axis,
        ..Default::default()
      };
      let drag = Drag {
        start: point(px(200.), px(150.)),
        span: if vertical {
          frame.size.width
        } else {
          frame.size.height
        },
        original: wipe,
      };
      let moved = drag.moved(point(px(360.), px(60.)));
      let [left, right] = moved.masks(frame);
      assert_eq!(left.origin, frame.origin);
      assert_eq!(right.bottom_right(), frame.bottom_right());
      if vertical {
        assert_eq!(left.right(), px(530.));
        assert_eq!(right.left(), left.right());
      } else {
        assert_eq!(left.bottom(), px(210.));
        assert_eq!(right.top(), left.bottom());
      }
      assert!(!drag.moved(point(px(-999.), px(-999.))).visible(Side::A));
      assert!(!drag.moved(point(px(999.), px(999.))).visible(Side::B));
    }
  }

  #[test]
  fn a_divider_round_trips_at_the_edges_and_rejects_invalid_session_values() {
    for value in [0., 0.0001, 0.3333, 0.5, 0.9999, 1.] {
      let p = Position::try_from(value).unwrap();
      assert_eq!(serde_json::to_value(p).unwrap(), serde_json::json!(value));
      assert_eq!(
        serde_json::from_value::<Position>(serde_json::json!(value)).unwrap(),
        p
      );
    }
    for bad in [-0.0001, 1.0001, f64::NAN, f64::INFINITY] {
      assert!(Position::try_from(bad).is_err());
    }
  }
}
