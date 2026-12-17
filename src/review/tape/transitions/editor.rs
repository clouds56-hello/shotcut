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
  pub(in crate::review) fn trim_info(
    &self,
    plan: crate::timing::TrimPlan,
    soundtrack: Option<projects::SoundtrackChange>,
  ) -> Value {
    let mut info = self.transition_info(plan.edit);
    info["timeline_delta_ms"] = json!(plan.timeline_delta_ms);
    info["trim"] = json!(plan);
    info["soundtrack_change"] = json!(soundtrack);
    info
  }

  pub(in crate::review) fn transition_info(&self, point: EditPoint) -> Value {
    let before = self.tape.timing().outgoing(point.row).ripple_ms();
    let duration = point.transition.duration_ms;
    let change = i128::from(before) - i128::from(point.transition.ripple_ms());
    json!({
      "from":self.shot_id(self.tape.shot_key(point.row)),
      "to":self.shot_id(self.tape.shot_key(point.row+1)),
      "incoming_shot":point.row+2,
      "kind":point.transition.kind,"duration_ms":duration,
      "alignment":point.transition.alignment, "curve":point.transition.curve, "limits_ms":point.limits,"handles_ms":point.handles,
      "cut_ms":point.anchor() - point.transition.ripple_ms()/2,
      "incoming_head_ms":point.transition.head_ms(),"outgoing_tail_ms":point.transition.tail_ms(),
      "duration_frames":frames(duration),"frame_aligned":frame_start(frames(duration))==duration,
      "start_ms":point.start(),"center_ms":point.center(),"end_ms":point.end_ms,
      "max_duration_ms":point.max_duration_ms(),"max_duration_frames":frame_at(point.max_duration_ms()),
      "standard_ms":point.standard().duration_ms,"timeline_delta_ms":change,
    })
  }
}

impl Review {
  pub(in crate::review) fn focus_transition(&mut self, point: EditPoint, cx: &mut Context<Self>) {
    self.focus_transition_at(point, TransitionPosition::Middle, cx);
  }

  pub(in crate::review) fn focus_transition_at(
    &mut self,
    point: EditPoint,
    at: TransitionPosition,
    cx: &mut Context<Self>,
  ) {
    self.clear_skim(cx);
    self.set_panels(None, Some(true));
    self.inspect_shot_section(studio::Section::Transition, cx);
    self.seek_tape(point.time_at(at), 0., cx);
    self.follow_tape_view();
    cx.notify();
  }

  pub(in crate::review) fn preview_curve_position(&self) -> Option<TransitionPosition> {
    self.tape.transition_drag.and_then(|d| d.curve_position())
  }

  pub(in crate::review) fn transition_preview_time(&self, point: EditPoint) -> u64 {
    if let Some(trim) = &self.transition_trim {
      return point.time_at(trim.at);
    }
    if let Some(at) = self.preview_curve_position() {
      return point.time_at(at);
    }
    let at = self
      .tape
      .timing()
      .edit_point(point.row)
      .map(|old| old.resize_position(self.tape_position()))
      .unwrap_or_default();
    point.time_at(at)
  }

  pub(in crate::review) fn inspected_transition(&self) -> Value {
    let preview = self.proposed_transition();
    let Some(edit) = preview.or_else(|| self.current_edit()) else {
      return Value::Null;
    };
    let mut data = if let Some(plan) = self.transition_trim_plan() {
      self.edit_view(None).trim_info(
        plan,
        self.transition_trim.as_ref().and_then(|t| t.soundtrack),
      )
    } else {
      self.edit_view(None).transition_info(edit)
    };
    data["show_curve"] = json!(self.show_transition_curve(edit));
    data["preview"] = json!(preview.is_some());
    if let Some(point) = preview {
      data["preview_ms"] = json!(self.transition_preview_time(point));
    }
    data["read_only"] = json!(!self.can_edit_transition() && self.tape.transition_drag.is_none());
    data
  }

  pub(in crate::review) fn proposed_transition(&self) -> Option<EditPoint> {
    if let Some(plan) = self.transition_trim_plan() {
      return Some(plan.edit);
    }
    if let Some(drag) = self.tape.transition_drag {
      return (drag.preview != drag.original || drag.curve_position().is_some())
        .then_some(drag.preview);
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
    let at =
      if original.transition.kind == next.kind && original.transition.alignment == next.alignment {
        original.resize_position(self.tape_position())
      } else {
        TransitionPosition::Middle
      };
    let request = json!({"op":"transition","action":"set","from":from,"to":to,
      "kind":next.kind,"alignment":next.alignment,"duration_ms":next.duration_ms,"inspect":true,"at":at});
    self.write_transition(request, cx);
  }

  pub(super) fn commit_transition_curve(
    &mut self,
    original: EditPoint,
    curve: TransitionCurve,
    at: Option<TransitionPosition>,
    cx: &mut Context<Self>,
  ) {
    if !self.can_edit_transition() || self.tape.timing().edit_point(original.row) != Some(original)
    {
      return;
    }
    self.write_transition(
      json!({"op":"transition","action":"set_curve",
      "from": self.shot_id(self.tape.shot_key(original.row)),
      "to": self.shot_id(self.tape.shot_key(original.row + 1)),
      "curve":curve,"inspect":at.is_some(),"at":at}),
      cx,
    );
  }

  fn write_transition(&mut self, request: Value, cx: &mut Context<Self>) {
    match self.agent_effects(None, request, cx) {
      Ok(_) => self.flush_history(cx),
      Err(error) => self.status = Some(error),
    }
    cx.notify();
  }
}
