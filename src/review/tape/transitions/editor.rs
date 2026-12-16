//! Selection and timing are shared by the timeline, Inspector and agent.
use super::*;
use crate::render::{
  FPS,
  clock::{frame_at, frame_start},
};

pub(in crate::review) fn duration_from_frames(frames: u64) -> Result<u64, String> {
  if u128::from(frames) * 1000 / u128::from(FPS) > u128::from(u64::MAX) {
    return Err("Transition duration is too large.".into());
  }
  Ok(frame_start(frames))
}

pub(super) fn frames(ms: u64) -> u64 {
  ((u128::from(ms) * u128::from(FPS) + 500) / 1000) as u64
}

impl Review {
  pub(in crate::review) fn resolve_transition(
    &self,
    parked: Option<&str>,
    from: Option<&str>,
    to: Option<&str>,
  ) -> Result<EditPoint, String> {
    let target = self.edit_view(parked);
    let t = target.tape.timing();
    let edit = match (from, to) {
      (None, None) if parked.is_none() => self.current_edit(),
      (None, None) => t.nearest_edit(target.position),
      (Some(left), Some(right)) => {
        let row = target.locate(None, Some(left))?;
        if target.locate(None, Some(right))? != row + 1 {
          return Err("Use adjacent shots in order.".into());
        }
        t.edit_point(row)
      }
      _ => return Err("Supply both from and to, or omit both to use the nearest edit.".into()),
    };
    edit.ok_or_else(|| "Choose a timeline with at least two shots.".into())
  }
}

impl control::EditView<'_> {
  pub(in crate::review) fn transition_info(&self, point: EditPoint) -> Value {
    let before = self.tape.timing().outgoing(point.row).duration_ms;
    let duration = point.transition.duration_ms;
    let change = i128::from(before) - i128::from(duration);
    json!({
      "from":self.shot_id(self.tape.shot_key(point.row)),
      "to":self.shot_id(self.tape.shot_key(point.row+1)),
      "incoming_shot":point.row+2,
      "kind":point.transition.kind,"duration_ms":duration,
      "duration_frames":frames(duration),"frame_aligned":frame_start(frames(duration))==duration,
      "start_ms":point.start(),"center_ms":point.center(),"end_ms":point.end_ms,
      "max_duration_ms":point.max_duration_ms,"max_duration_frames":frame_at(point.max_duration_ms),
      "standard_ms":point.standard().duration_ms,"timeline_delta_ms":change,
    })
  }
}

impl Review {
  pub(in crate::review) fn focus_transition(&mut self, point: EditPoint, cx: &mut Context<Self>) {
    self.clear_skim(cx);
    self.set_panels(None, Some(true));
    self.studio.section = studio::Section::Transition;
    self.seek_tape(point.center(), 0., cx);
    self.follow_tape_view();
    cx.notify();
  }

  pub(in crate::review) fn inspected_transition(&self) -> Value {
    let preview = self.proposed_transition();
    let Some(edit) = preview.or_else(|| self.current_edit()) else {
      return Value::Null;
    };
    let mut data = self.edit_view(None).transition_info(edit);
    data["preview"] = json!(preview.is_some());
    data["read_only"] = json!(!self.can_edit_transition() && self.tape.transition_drag.is_none());
    data
  }

  pub(in crate::review) fn proposed_transition(&self) -> Option<EditPoint> {
    if let Some(drag) = self.tape.transition_drag {
      return (drag.preview != drag.original).then_some(drag.preview);
    }
    let input = self.transition_entry.as_ref()?;
    input.preview().filter(|p| self.current_edit() != Some(*p))
  }

  pub(super) fn can_edit_transition(&self) -> bool {
    self.can_trim() && !self.comparison.active() && !self.assets.pending()
  }

  pub(in crate::review) fn current_edit(&self) -> Option<EditPoint> {
    self.preview.as_ref()?;
    let timing = self.tape.timing();
    self
      .studio
      .looped_join()
      .and_then(|row| timing.edit_point(row))
      .or_else(|| timing.nearest_edit(self.tape_position()))
  }

  pub(in crate::review) fn standard_transition(&mut self, cx: &mut Context<Self>) {
    if let Some(point) = self.current_edit() {
      self.commit_transition(point, point.standard(), cx);
    }
  }

  pub(super) fn commit_transition(
    &mut self,
    original: EditPoint,
    next: Transition,
    cx: &mut Context<Self>,
  ) {
    if !self.can_edit_transition() || self.tape.timing().edit_point(original.row) != Some(original)
    {
      return;
    }
    let from = self.shot_id(self.tape.shot_key(original.row));
    let to = self.shot_id(self.tape.shot_key(original.row + 1));
    let request = json!({"op":"transition","action":"set","from":from,"to":to,
      "kind":next.kind,"duration_ms":next.duration_ms,"inspect":true});
    match self.agent_effects(None, request, cx) {
      Ok(_) => self.flush_history(cx),
      Err(error) => self.status = Some(error),
    }
    cx.notify();
  }
}
