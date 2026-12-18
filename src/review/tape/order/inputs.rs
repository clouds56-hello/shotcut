//! Stage new V1 inputs and their layer edits together. A shot keeps its
//! timeline identity even when both the recording and source clock change.
use super::*;
use history::Replacement;
use std::collections::{HashMap, HashSet};

struct Inputs {
  placements: Placements,
  shots: Vec<Shot>,
  changes: Vec<Replacement>,
}

impl Inputs {
  fn plan(
    tape: &SourceTape,
    clips: &[Clip],
    inputs: Vec<crate::project::Shot>,
    recipe: &crate::effects::Recipe,
  ) -> Result<Self, String> {
    let sources: HashMap<_, _> = clips
      .iter()
      .enumerate()
      .map(|(i, c)| (c.segment_id.as_str(), i))
      .collect();
    let mut placements = tape.placements.clone();
    let mut shots: Vec<_> = tape.shots().collect();
    let mut changes = Vec::with_capacity(inputs.len());
    let mut used = HashSet::new();
    for input in inputs {
      let id = &input.shot_id;
      let row = tape.placements.locate(clips, tape.keys(), None, Some(id))?;
      if !used.insert(row) {
        return Err(format!("Shot {id} has more than one replacement."));
      }
      let &index = sources
        .get(input.clip_id.as_str())
        .ok_or_else(|| format!("Unknown clip {}.", input.clip_id))?;
      let clip = &clips[index];
      let range = input.start_ms..input.end_ms;
      if range.is_empty() || range.start < clip.start_ms || range.end > clip.end_ms {
        return Err(format!(
          "Replacement for {id} falls outside {}.",
          input.clip_id
        ));
      }
      let before = &shots[row];
      let old = tape.placements.source(before.0);
      if before.1.end - before.1.start != range.end - range.start {
        return Err(format!(
          "Keep the retained source duration of {id} when replacing its input."
        ));
      }
      if old == index && range == before.1 {
        continue;
      }
      let key = placements.for_input(index, id, &input.clip_id);
      let after = (key, range);
      changes.push(Replacement {
        row,
        before: before.clone(),
        after: after.clone(),
        description: format!(
          "V1 · {id}   {} {} → {} {}",
          clips[old].segment_id,
          format_time(before.1.start),
          input.clip_id,
          format_time(after.1.start)
        ),
      });
      shots[row] = after;
    }
    // Check transitions against the new handles, including unchanged
    // neighbors. Neither the live placement map nor undo has been touched.
    recipe.timeline_with_media(shots.iter().map(|(key, range)| {
      let clip = &clips[placements.source(*key)];
      (
        placements.shot_id(*key).unwrap_or(&clip.segment_id),
        range.clone(),
        clip.into(),
      )
    }))?;
    Ok(Self {
      placements,
      shots,
      changes,
    })
  }
}

impl Review {
  pub(in crate::review) fn apply_scene_inputs(
    &mut self,
    parked: Option<&str>,
    inputs: Vec<crate::project::Shot>,
    recipe: crate::effects::Recipe,
    dry_run: bool,
    cx: &mut Context<Self>,
  ) -> Result<(usize, String), String> {
    let view = self.edit_view(parked);
    let plan = Inputs::plan(view.tape, view.clips, inputs, &recipe)?;
    let count = plan.changes.len();
    let timeline_id = view.id_for_inputs(&plan.placements, plan.shots.iter().cloned(), &recipe);
    if dry_run {
      return Ok((count, timeline_id));
    }
    if count == 0 {
      self.apply_recipe(parked, recipe, None, cx)?;
      return Ok((0, timeline_id));
    }
    if parked.is_none() && (!self.can_change_shots() || self.comparison.active()) {
      return Err("Open an editable sequence and end cut comparison first.".into());
    }
    let (_, tape) = self.edit_tape_mut(parked);
    let before: Vec<_> = tape.shots().collect();
    let history = &mut tape.order.history;
    history.initialize(&tape.recipe);
    if !history.replace_inputs(&before, plan.changes) {
      return Err("The shot list changed.".into());
    }
    history.store_effects(recipe);
    tape.placements = plan.placements;
    self.install_target(parked, plan.shots, Focus::Inputs, None, cx);
    Ok((count, timeline_id))
  }
}
