//! Edit navigation follows V1. Shot selection continues to follow the
//! displayed input, which can be on either side of a transition.
use super::*;
use crate::timing::{Boundaries, Boundary};
use serde_json::{Value, json};

impl Review {
  pub(in crate::review) fn edit_points(&self) -> Option<Boundaries> {
    (self.preview.is_some() && !self.comparison.active() && !self.tape.timing().is_empty())
      .then(|| self.tape.timing().boundaries(self.tape_position()))
  }

  pub(in crate::review) fn edit_points_state(&self) -> Value {
    let Some(points) = self.edit_points() else {
      return Value::Null;
    };
    let describe = |p: Boundary| {
      let from = p.incoming.checked_sub(1).and_then(|i| self.visible.get(i));
      let to = self.visible.get(p.incoming);
      let target = match (from, to) {
        (None, _) => "start",
        (_, None) => "end",
        _ => "cut",
      };
      json!({
        "target":target, "tape_ms":p.tape_ms,
        "from_shot_id":from.map(|&key| self.shot_id(key)),
        "to_shot_id":to.map(|&key| self.shot_id(key)),
      })
    };
    json!({
      "previous":points.previous.map(describe),
      "current":points.current.map(describe),
      "next":points.next.map(describe),
    })
  }

  pub(in crate::review) fn jump_edit(
    &mut self,
    forward: bool,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_sequence_seek()?;
    let point = self
      .edit_points()
      .and_then(|p| p.adjacent(forward))
      .ok_or(if forward {
        "No later edit on V1."
      } else {
        "No earlier edit on V1."
      })?;
    self.clear_skim(cx);
    self.tape.resume_follow();
    let prediction = self
      .tape
      .timing()
      .boundaries(point.tape_ms)
      .adjacent(forward)
      .map(|p| p.tape_ms)
      .filter(|&t| t < self.tape_duration());
    self.seek_with_prediction(point.tape_ms, 0., prediction, cx);
    Ok(())
  }
}
