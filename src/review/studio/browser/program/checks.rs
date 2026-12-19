//! One check queue per cut. It follows the tape across tab switches and
//! belongs to the same picture as the thumbnails, never to edit history.
mod controls;
use super::*;
use crate::review::scene::Totals;

impl Review {
  pub(super) fn queue_shots<'a>(
    &mut self,
    parked: Option<&str>,
    shots: impl IntoIterator<Item = &'a Shot>,
    refresh: bool,
    cx: &mut Context<Self>,
  ) {
    let (_, tape) = self.edit_tape_mut(parked);
    let duration = tape.duration();
    let checks = tape.checks_mut();
    for shot in shots {
      let row = shot.number - 1;
      if refresh {
        checks.refresh(row);
      }
      for (slot, input) in shot.inputs.iter().enumerate() {
        let range = input.start_ms..input.end_ms;
        if input.can_check(row) {
          let source = input.source_interval.start..input.source_interval.end.min(duration);
          checks.include(
            row,
            slot,
            &shot.shot_id,
            input.placement_id.as_deref(),
            source,
            range,
          );
        } else if input.kind == Kind::Missing {
          checks.mark_unavailable(row, slot, range);
        }
      }
    }
    self.pump_checks(cx);
    cx.notify();
  }

  pub(super) fn describe_checks(&self, parked: Option<&str>, shot: Option<&Shot>) -> Value {
    let view = self.edit_view(parked);
    let tape = view.tape;
    let checks = tape.checks();
    let mut state = json!({"sequence_id":tape.sequence_id,"timeline_id":view.timeline_id(),"status":self.checks_status(tape),"totals":checks.totals()});
    if let Some(shot) = shot {
      let row = shot.number - 1;
      let inputs = shot
        .inputs
        .iter()
        .enumerate()
        .filter_map(|(slot, input)| {
          let item = checks.input(row, slot)?;
          Some(
            json!({"track":input.track,"placement_id":input.placement_id,"shot_id":input.shot_id,
                  "input_id":input.input_id,"start_ms":input.start_ms,"end_ms":input.end_ms,
                  "status":item.status(),"changes":item.cues}),
          )
        })
        .collect::<Vec<_>>();
      state["shot_id"] = json!(shot.shot_id);
      state["shot"] = json!(checks.row(row));
      state["inputs"] = json!(inputs);
    }
    state
  }

  fn queue_visible_shots(&mut self, refresh: bool, cx: &mut Context<Self>) {
    let outline = self.program_outline();
    let rows = self.pool_rows(cx);
    let visible = (0..rows.len()).filter_map(|i| outline.shots.get(rows.get(i)?));
    self.queue_shots(None, visible, refresh, cx);
  }
}

pub(super) fn summary(t: Totals) -> String {
  let mut message = format!("{} of {} inputs checked", t.ready, t.inputs);
  if t.unavailable > 0 {
    message.push_str(&format!("  ·  {} unavailable", t.unavailable));
  }
  if t.pending > 0 {
    message.push_str(&format!("  ·  {} pending", t.pending));
  }
  if t.changes > 0 {
    message.push_str(&format!(
      "\n{} brief changes  ·  {} transparent\nCheck against Program before changing the cut.",
      t.changes, t.transparent
    ));
  } else if t.ready > 0 {
    message.push_str("\nNo brief changes found in the completed checks.");
  }
  message
}

type Point = (u64, usize, usize);

fn next_point(
  points: &mut [Point],
  at: u64,
  selected: Option<(usize, usize)>,
  back: bool,
) -> Option<Point> {
  points.sort_unstable();
  let included = |&(time, row, slot): &Point| {
    if time == at {
      selected.is_none_or(|key| {
        if back {
          (row, slot) < key
        } else {
          (row, slot) > key
        }
      })
    } else if back {
      time < at
    } else {
      time > at
    }
  };
  if back {
    points
      .iter()
      .rev()
      .find(|p| included(p))
      .or_else(|| points.last())
      .copied()
  } else {
    points
      .iter()
      .find(|p| included(p))
      .or_else(|| points.first())
      .copied()
  }
}

impl Review {
  fn visible_checks(&self, rows: &PoolRows) -> (usize, Totals) {
    let mut counts = Totals::default();
    let mut finished = 0;
    for (row, stats) in self.tape.checks().rows() {
      if rows.position(row).is_some() {
        counts.merge(&stats);
        finished += usize::from(stats.pending == 0);
      }
    }
    (finished, counts)
  }

  fn visit_change(
    &mut self,
    only: Option<usize>,
    back: bool,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_sequence_seek()?;
    let rows = self.pool_rows(cx);
    let outline = self.program_outline();
    let mut points = Vec::new();
    let mut selected = None;
    let current = self.current_row();
    for (row, slot, item) in self.tape.checks().entries() {
      if only.map_or_else(|| rows.position(row).is_none(), |r| r != row) {
        continue;
      }
      let Some(input) = outline.shots.get(row).and_then(|s| s.inputs.get(slot)) else {
        continue;
      };
      if current == Some(row) && self.checking_input(input.placement_id.as_deref()) {
        selected = Some((row, slot));
      }
      points.extend(item.cues.iter().map(|cue| (cue.start_ms, row, slot)));
    }
    let (at, row, slot) = next_point(&mut points, self.scene_time(), selected, back)
      .ok_or("No frame changes to review here.")?;
    let input = &outline.shots[row].inputs[slot];
    self.check_shot_input(input.placement_id.as_deref(), at, cx)?;
    self.set_panels(Some(true), None);
    self.focus_player(w, cx);
    Ok(())
  }
}
#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn at_shared_times_cycle_the_input_before_skipping_to_another_frame() {
    let mut marks = [(500, 1, 0), (133, 0, 2), (133, 0, 0), (300, 0, 1)];
    for (at, selected, previous, next) in [
      (100, None, (500, 1, 0), (133, 0, 0)),
      (133, None, (133, 0, 2), (133, 0, 0)),
      (133, Some((0, 0)), (500, 1, 0), (133, 0, 2)),
      (133, Some((0, 2)), (133, 0, 0), (300, 0, 1)),
      (500, Some((1, 0)), (300, 0, 1), (133, 0, 0)),
    ] {
      assert_eq!(next_point(&mut marks, at, selected, true), Some(previous));
      assert_eq!(next_point(&mut marks, at, selected, false), Some(next));
    }
    assert_eq!(next_point(&mut [], 0, None, false), None);
  }
}
