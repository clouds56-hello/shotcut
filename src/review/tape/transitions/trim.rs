//! An uncommitted trim belongs only to the active Inspector. Both native
//! confirmation and agent confirmation use the same guarded transition write.
mod panel;
use super::*;
use crate::render::clock::{frame_at, frame_start};
use crate::timing::{Timeline, TrimPlan};
use gpui::KeyDownEvent;

pub(in crate::review) struct TransitionTrim {
  base: Timeline,
  original: EditPoint,
  pub(super) at: TransitionPosition,
  plan: TrimPlan,
  limits: crate::timing::Limits,
  number: number::Number,
  ms: bool,
  pub(super) valid: bool,
  pub(super) soundtrack: Option<projects::SoundtrackChange>,
}

impl TransitionTrim {
  fn new(
    base: &Timeline,
    original: EditPoint,
    alignment: Alignment,
    kind: Option<TransitionKind>,
    duration: Option<u64>,
    at: TransitionPosition,
  ) -> Result<Self, String> {
    if alignment.is_overlap() {
      return Err("Choose a fixed alignment to preview a trim.".into());
    }
    let limits = base.trim_limits(original.row);
    let max = limits.get(alignment);
    if max == 0 {
      return Err("No room between the adjacent edits, even after trimming.".into());
    }
    let cut = original.transition.kind == TransitionKind::Cut;
    let default = if cut {
      1000
    } else {
      original.transition.duration_ms
    };
    let min = if alignment == Alignment::Center { 2 } else { 1 };
    let duration_ms = duration.unwrap_or(default.clamp(min, max));
    let kind = kind.unwrap_or(if cut {
      TransitionKind::Dissolve
    } else {
      original.transition.kind
    });
    let plan = base.trim_plan(
      original.row,
      Transition {
        alignment,
        curve: original.transition.curve,
        kind,
        duration_ms,
      },
    )?;
    Ok(Self {
      base: base.clone(),
      original,
      at,
      plan,
      limits,
      number: Default::default(),
      ms: frame_start(frame_at(duration_ms)) != duration_ms,
      valid: true,
      soundtrack: None,
    })
  }

  fn max(&self) -> u64 {
    self.limits.get(self.plan.edit.transition.alignment)
  }

  fn value(&self, ms: bool) -> u64 {
    let d = self.plan.edit.transition.duration_ms;
    if ms { d } else { editor::frames(d) }
  }

  fn limit(&self, ms: bool) -> u64 {
    if ms { self.max() } else { frame_at(self.max()) }
  }

  fn field(&self, ms: bool) -> String {
    if self.ms == ms {
      if self.number.bad_paste {
        return "—".into();
      }
      if !self.number.text.is_empty() {
        return self.number.text.clone();
      }
    }
    self.value(ms).to_string()
  }

  fn update_duration(&mut self) {
    let n = self
      .field(self.ms)
      .parse::<u64>()
      .ok()
      .filter(|n| *n > 0 && *n <= self.limit(self.ms));
    self.valid = false;
    if let Some(n) = n {
      let duration_ms = if self.ms { n } else { frame_start(n) };
      let next = Transition {
        duration_ms,
        ..self.plan.edit.transition
      };
      if let Ok(plan) = self.base.trim_plan(self.original.row, next) {
        self.plan = plan;
        self.valid = true;
      }
    }
  }
}

impl Review {
  pub(in crate::review) fn transition_trim_plan(&self) -> Option<TrimPlan> {
    self
      .transition_trim
      .as_ref()
      .filter(|t| t.valid && self.tape.timing().same_instance(&t.base))
      .map(|t| t.plan)
  }

  pub(in crate::review) fn transition_trim_state(&self) -> Value {
    // A tab change can publish state before the next GPUI render.
    let Some(t) = self
      .transition_trim
      .as_ref()
      .filter(|t| self.tape.timing().same_instance(&t.base))
    else {
      return Value::Null;
    };
    let mut data = self.edit_view(None).trim_info(t.plan, t.soundtrack);
    data["valid"] = json!(t.valid);
    data["field"] = json!(if t.ms { "ms" } else { "frames" });
    data["text"] = json!(t.field(t.ms));
    data["trim_limit_ms"] = json!(t.max());
    data["at"] = json!(t.at);
    data["preview_ms"] = json!(t.valid.then(|| t.plan.edit.time_at(t.at)));
    data
  }

  pub(in crate::review) fn check_transition_trim(&mut self, window: &Window) {
    if self.transition_trim.as_ref().is_some_and(|t| {
      !self.tape.timing().same_instance(&t.base)
        || self.studio.section != studio::Section::Transition
        || self.panel_layout(window.viewport_size().width).inspector == 0
        || self.current_edit() != Some(t.original)
        || self.comparison.active()
        || self.preview.is_none()
        || self.transport_rate() != 0.
    }) {
      self.transition_trim = None;
    }
  }

  pub(in crate::review) fn preview_transition_trim(
    &mut self,
    point: EditPoint,
    alignment: Alignment,
    kind: Option<TransitionKind>,
    duration: Option<u64>,
    at: TransitionPosition,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_sequence_seek()?;
    if !self.can_edit_transition() || self.tape.timing().edit_point(point.row) != Some(point) {
      return Err("Select an editable transition first.".into());
    }
    let mut t = TransitionTrim::new(self.tape.timing(), point, alignment, kind, duration, at)?;
    t.soundtrack = self.trim_soundtrack(None, t.plan);
    if self.current_edit() != Some(point) || self.studio.looped_join().is_some() {
      self.focus_transition(point, cx);
    } else {
      self.pause_for_input(cx);
      self.clear_skim(cx);
      self.set_panels(None, Some(true));
      self.inspect_shot_section(studio::Section::Transition, cx);
    }
    self.transition_trim = Some(t);
    cx.notify();
    Ok(())
  }

  pub(in crate::review) fn cancel_transition_trim(
    &mut self,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self
      .transition_trim
      .take()
      .ok_or("No pending transition trim.")?;
    cx.notify();
    Ok(())
  }

  pub(in crate::review) fn accept_transition_trim(
    &mut self,
    cx: &mut Context<Self>,
  ) -> Result<Value, String> {
    let t = self
      .transition_trim
      .as_ref()
      .ok_or("No pending transition trim.")?;
    let plan = self
      .transition_trim_plan()
      .ok_or("Check the duration or reopen the preview.")?;
    if self.current_edit() != Some(t.original) || !self.can_edit_transition() {
      return Err("The selected edit changed. Reopen the trim preview.".into());
    }
    if self.trim_soundtrack(None, plan) != t.soundtrack {
      return Err("The soundtrack changed. Reopen the trim preview.".into());
    }
    let point = plan.edit;
    let req = json!({"op":"transition","action":"set","trim":true,"inspect":true,"at":t.at,
      "from":self.shot_id(self.tape.shot_key(point.row)),
      "to":self.shot_id(self.tape.shot_key(point.row+1)),
      "kind":point.transition.kind,"alignment":point.transition.alignment,
      "duration_ms":point.transition.duration_ms});
    let result = self.agent_effects(None, req, cx)?;
    self.transition_trim = None;
    cx.notify();
    Ok(result)
  }

  fn confirm_trim(&mut self, cx: &mut Context<Self>) {
    match self.accept_transition_trim(cx) {
      Ok(_) => self.flush_history(cx),
      Err(error) => self.status = Some(error),
    }
    cx.notify();
  }

  pub(super) fn open_trim(
    &mut self,
    point: EditPoint,
    alignment: Alignment,
    cx: &mut Context<Self>,
  ) {
    if let Err(error) =
      self.preview_transition_trim(point, alignment, None, None, TransitionPosition::Middle, cx)
    {
      self.status = Some(error);
      cx.notify();
    }
  }

  pub(in crate::review) fn transition_trim_key(
    &mut self,
    event: &KeyDownEvent,
    cx: &mut Context<Self>,
  ) {
    let Some(t) = self.transition_trim.as_mut() else {
      return;
    };
    let value = t.value(t.ms);
    let limit = t.limit(t.ms);
    let step = |s: &str, up: bool, large: bool| {
      let now = s.parse::<u64>().unwrap_or(value);
      let d = if large { 10 } else { 1 };
      (if up {
        now.saturating_add(d)
      } else {
        now.saturating_sub(d)
      })
      .min(limit)
      .max(1)
      .to_string()
    };
    match t.number.edit(event, t.field(t.ms), step, cx) {
      number::Action::Edit => {
        let previous = t.plan;
        t.update_duration();
        if t.plan != previous {
          let next = t.plan;
          let soundtrack = self.trim_soundtrack(None, next);
          if let Some(t) = self.transition_trim.as_mut() {
            t.soundtrack = soundtrack;
          }
        }
      }
      number::Action::Cancel => {
        self.transition_trim = None;
      }
      number::Action::Commit if t.valid => self.confirm_trim(cx),
      number::Action::Commit => {}
    }
    cx.notify();
  }
}
