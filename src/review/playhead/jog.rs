//! Fine motion is relative to the picture where the pointer went down.
//! Calculate a single seek from that anchor even when mouse moves coalesce.
use super::*;
use gpui::{MouseDownEvent, MouseMoveEvent, MouseUpEvent};
use serde_json::{Value, json};

const POINTS_PER_FRAME: f32 = 4.;

#[derive(Clone, Copy)]
pub(in crate::review) struct Jog {
  pub(super) target: Target,
  origin: Position,
  x: Pixels,
  frames: i16,
  at: u64,
}

impl Target {
  fn control(self) -> &'static str {
    match self {
      Self::Primary => "jog",
      Self::SourceViewer => "source-jog",
    }
  }

  fn accent(self) -> u32 {
    match self {
      Self::Primary => ACCENT,
      Self::SourceViewer => source_viewer::SOURCE,
    }
  }
}

impl Jog {
  #[cfg(feature = "visual-tests")]
  pub(in crate::review) fn control(self) -> &'static str {
    self.target.control()
  }

  pub(in crate::review) fn state(self) -> Value {
    json!({
      "viewer": if self.target == Target::SourceViewer { "source" } else { "primary" },
      "clock": if self.origin.scale == Scale::Source { "source" } else { "timeline" },
      "origin_ms": self.origin.at, "target_ms": self.at, "requested_frames": self.frames
    })
  }

  pub(super) fn hint(self) -> Div {
    let delta = if self.at == self.origin.first && self.frames < 0 {
      "Start".to_owned()
    } else if self.at == self.origin.last && self.frames > 0 {
      "End".to_owned()
    } else {
      format!("{:+} fr", self.frames)
    };
    div()
      .absolute()
      .bottom(px(8.))
      .right(px(8.))
      .flex()
      .items_center()
      .gap_2()
      .bg(gpui::rgba(0x0c1119ee))
      .rounded(px(3.))
      .px_2()
      .py_1()
      .text_size(px(11.))
      .child(timecode(delta).text_color(rgb(self.target.accent())))
      .child(timecode(self.origin.scale.display(self.at)))
  }
}

fn output_offset(at: u64, frames: i16) -> u64 {
  let n = u64::from(frames.unsigned_abs());
  match frames {
    0 => at,
    1.. => frame_start(frame_at(at) + n),
    _ => frame_start(frame_at(at.saturating_sub(1)).saturating_sub(n - 1)),
  }
}

impl Review {
  fn jog_position(&self, target: Target) -> Option<Position> {
    if self.comparison.active() || self.loading {
      return None;
    }
    if target == Target::Primary {
      if !self.snapshot.ready || self.snapshot.error.is_some() || self.tape.handoff_pending() {
        return None;
      }
      // A rendered Source Tape uses the same output grid as its arrow
      // keys. A single reviewed clip stays inside its placement.
      if self.preview.is_none() && self.monitor_position().is_some() {
        let (first, last) = if self.tape.enabled {
          (0, self.tape_duration())
        } else {
          let row = self.current_row()?;
          let timing = self.tape.timing();
          (timing.start_ms(row), timing.end_ms(row).saturating_sub(1))
        };
        return Some(Position {
          scale: Scale::Output,
          at: self.tape_position(),
          first,
          last,
        });
      }
    }
    self.clock_position(target)
  }

  fn jog_destination(&self, id: Target, origin: Position, frames: i16) -> Option<u64> {
    if frames == 0 {
      return Some(origin.at);
    }
    let at = match (id, origin.scale) {
      (Target::SourceViewer, _) => self.source_viewer.as_ref()?.jog_target(origin.at, frames)?,
      (Target::Primary, Scale::Source) => {
        self.player.as_ref().ok()?.jog_target(origin.at, frames)?
      }
      (Target::Primary, Scale::Output) => output_offset(origin.at, frames),
    };
    Some(at.clamp(origin.first, origin.last))
  }

  pub(in crate::review) fn jog_by(
    &mut self,
    id: Target,
    frames: i16,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if frames == 0 {
      return Err("Jog by a nonzero number of frames.".into());
    }
    let origin = self
      .jog_position(id)
      .ok_or("Wait for a playable viewer before jogging.")?;
    let at = self
      .jog_destination(id, origin, frames)
      .ok_or("Wait for the requested frame.")?;
    self.clear_skim(cx);
    self.seek_clock(id, origin.scale, at, window, cx)
  }

  fn start_jog(&mut self, id: Target, x: Pixels, window: &mut Window, cx: &mut Context<Self>) {
    let Some(origin) = self.jog_position(id) else {
      return;
    };
    if !self.pause_clock(id, window, cx) {
      return;
    }
    self.focus_player(window, cx);
    self.clear_skim(cx);
    self.jog = Some(Jog {
      target: id,
      origin,
      x,
      frames: 0,
      at: origin.at,
    });
    cx.notify();
  }

  fn move_jog(&mut self, x: Pixels, window: &mut Window, cx: &mut Context<Self>) {
    let Some(mut jog) = self.jog else { return };
    let frames = (f32::from(x - jog.x) / POINTS_PER_FRAME) as i16;
    if frames == jog.frames {
      return;
    }
    let Some(at) = self.jog_destination(jog.target, jog.origin, frames) else {
      return;
    };
    if at != jog.at
      && self
        .seek_clock(jog.target, jog.origin.scale, at, window, cx)
        .is_err()
    {
      return;
    }
    jog.frames = frames;
    jog.at = at;
    self.jog = Some(jog);
    cx.notify();
  }

  pub(in crate::review) fn finish_jog(
    &mut self,
    e: &MouseUpEvent,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.jog.is_some() && e.button == MouseButton::Left {
      self.move_jog(e.position.x, window, cx);
      self.jog = None;
      cx.stop_propagation();
      cx.notify();
    }
  }

  pub(in crate::review) fn cancel_jog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(jog) = self.jog.take() {
      if jog.at != jog.origin.at {
        let _ = self.seek_clock(jog.target, jog.origin.scale, jog.origin.at, window, cx);
      }
      cx.notify();
    }
  }

  pub(in crate::review) fn jog_layer(&self, cx: &Context<Self>) -> Stateful<Div> {
    div()
      .id("jog-drag")
      .absolute()
      .inset_0()
      .occlude()
      .cursor_grabbing()
      .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, w, cx| {
        if e.pressed_button == Some(MouseButton::Left) {
          v.move_jog(e.position.x, w, cx);
        } else {
          v.jog = None;
          cx.notify();
        }
        cx.stop_propagation();
      }))
  }

  pub(in crate::review) fn jog_wheel(&self, id: Target, cx: &Context<Self>) -> Stateful<Div> {
    let name = if id == Target::SourceViewer {
      "Jog source"
    } else if self.preview.is_some() {
      "Jog timeline"
    } else {
      "Jog current source"
    };
    let active = self.jog.is_some_and(|j| j.target == id);
    let enabled = active || self.jog_position(id).is_some();
    let tip = format!("{name}    Drag left or right one frame at a time · ← / → · Esc to restore");
    let wheel = div()
      .id(id.control())
      .role(gpui::Role::Slider)
      .aria_label(name)
      .aria_description(tip.clone())
      .tooltip(hint(tip))
      .flex_none()
      .w(px(28.))
      .h(px(24.))
      .rounded(px(3.))
      .flex()
      .items_center()
      .justify_center()
      .when(active, |d| d.bg(rgb(SELECTED)))
      .child(
        Icon::Jog
          .glyph(if active { id.accent() } else { TEXT })
          .size(px(18.)),
      )
      .when_else(
        enabled,
        |d| {
          d.cursor_grab()
            .hover(|d| d.bg(rgb(0x353a40)))
            .on_mouse_down(
              MouseButton::Left,
              cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                v.start_jog(id, e.position.x, w, cx);
                cx.stop_propagation();
              }),
            )
        },
        |d| d.opacity(0.4),
      );
    #[cfg(feature = "visual-tests")]
    let wheel = wheel.child(self.measure_monitor(id.control()));
    wheel
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn jog_matches_individual_output_steps_from_exact_and_partial_frames() {
    for origin in [0, 1, 32, 33, 34, 66, 99, 100, 1023, 1_999_999] {
      for n in -20_i16..=20 {
        let expected = (0..n.unsigned_abs()).fold(origin, |at, _| frame_edge(at, n < 0));
        assert_eq!(output_offset(origin, n), expected, "{origin} {n}");
      }
    }
    assert_eq!(output_offset(1, i16::MIN), 0);
    assert_eq!(output_offset(u64::MAX, i16::MAX), u64::MAX);
  }
}
