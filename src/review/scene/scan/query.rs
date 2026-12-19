//! A requested check has its own slot and never changes the monitor. An
//! entry is valid only for the immutable picture snapshot it sampled.
use super::*;

impl Target {
  fn state(
    &self,
    result: Option<&Result<Readings, String>>,
    at: Option<u64>,
    playing: bool,
  ) -> Value {
    let span = &self.span;
    let mut state = json!({
      "start_ms":span.time(0),
      "end_ms":span.end_ms,
      "frame_count":span.frames.end-span.frames.start,
      "partial":span.clipped
    });
    match &self.subject {
      Subject::Primary(id) => state["shot_id"] = json!(id),
      Subject::Placement(id) => state["placement_id"] = json!(id),
    }
    if self.mode == Mode::Continuity {
      state["next_ms"] = json!(span.next_ms);
    }
    match result {
      None => state["status"] = json!(if playing { "deferred" } else { "scanning" }),
      Some(Err(_)) => state["status"] = json!("unavailable"),
      Some(Ok(data)) => {
        let index = at.and_then(|t| span.index(t));
        state["status"] = json!("ready");
        if at.is_some() {
          state["sample_ms"] = json!(index.map(|i| span.time(i)));
        }
        if let Some(report) = &data.report {
          if at.is_some() {
            state["delta"] = json!(
              index
                .filter(|i| span.visible().start + i > 0)
                .map(|i| data.values[i])
            );
          } else {
            state["deltas"] = json!(
              data
                .values
                .iter()
                .enumerate()
                .map(|(i, value)| (span.visible().start + i > 0).then_some(value))
                .collect::<Vec<_>>()
            );
          }
          state["changes"] = json!(
            report
              .changes
              .iter()
              .map(|change| json!({
                  "start_ms":span.sample_time(change.frames.start),
                  "end_ms":span.sample_time(change.frames.end),
                  "before_ms":span.sample_time(change.frames.start-1),
                  "after_ms":span.sample_time(change.frames.end),
                  "frame_count":change.frames.len(),
                  "region":change.region,
              "kind": if change.transparent {"transparent"} else {"return"},
                  "peak":change.peak,
                }))
              .collect::<Vec<_>>()
          );
        } else {
          state["coverage"] = json!(index.map(|i| data.values[i]));
          state["fully_transparent"] = json!(data.values.iter().all(|&v| v == 0.));
          state["gaps"] = json!(
            data
              .markers
              .iter()
              .map(|r| json!({
                "start_ms":span.time(r.start),"end_ms":span.time(r.end)
              }))
              .collect::<Vec<_>>()
          );
        }
      }
    }
    state
  }
}

impl Review {
  pub(in crate::review) fn input_scan_state(&self, state: &mut Value) {
    state["layer_alpha"] = Value::Null;
    state["layer_continuity"] = Value::Null;
    let Some(target) = self.input_target() else {
      return;
    };
    let result = self.scan_for(&target).and_then(|scan| scan.result.as_ref());
    let key = match target.mode {
      Mode::Alpha => "layer_alpha",
      Mode::Continuity => "layer_continuity",
    };
    state[key] = target.state(result, Some(self.scene_time()), self.snapshot.playing);
  }

  pub(in crate::review::scene) fn inspect_continuity(
    &mut self,
    parked: Option<&str>,
    placement: Option<String>,
    shot: Option<String>,
    at: Option<u64>,
    refresh: bool,
    cx: &mut Context<Self>,
  ) -> Result<Value, String> {
    let view = self.edit_view(parked);
    let tape = view.tape;
    let (subject, range) = match (placement, shot) {
      (Some(id), None) => {
        let p = tape
          .recipe
          .scene
          .as_ref()
          .and_then(|s| s.entries().find(|p| p.id == id))
          .ok_or("Unknown placement.")?;
        if !self.moving_input(p, Mode::Continuity) {
          return Err("Choose an input with moving pictures.".into());
        }
        (
          Subject::Placement(id),
          p.start_ms..p.end_ms.min(tape.duration()),
        )
      }
      (None, Some(id)) => {
        let row = tape
          .keys()
          .position(|key| view.shot_id(key) == id)
          .ok_or("Unknown primary shot.")?;
        (Subject::Primary(id), tape.timing().dominant_range(row))
      }
      _ => return Err("Specify exactly one placement_id or shot_id.".into()),
    };
    let at = at.unwrap_or(range.start);
    let target = Target::new(tape, subject, range, at, Mode::Continuity)
      .ok_or("Choose a time inside an input with at least one output frame.")?;
    let cached = self
      .inspections
      .agent
      .as_ref()
      .filter(|s| !refresh && s.target.same(&target));
    let mut state = target.state(cached.and_then(|s| s.result.as_ref()), None, false);
    state["sequence_id"] = json!(tape.sequence_id);
    state["timeline_id"] = json!(view.timeline_id());
    state["fps"] = json!(crate::render::FPS);
    state["sample_size"] = json!([continuity::WIDTH, continuity::HEIGHT]);
    if cached.is_none() {
      self.launch_scan(target, parked, true, cx);
    }
    Ok(state)
  }
}
