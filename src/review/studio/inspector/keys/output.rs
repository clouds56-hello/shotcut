//! Resolve retained keys directly against an edit. A parked tab has a
//! timeline and a saved playhead but no player, Inspector or visible rows.
use super::*;

impl tape::SourceTape {
  // The Inspector, timeline and API all number the same retained keys.
  // Keep exclusive endpoints here so the original pose remains inspectable.
  fn output_key_times(&self, clips: &[Clip], row: usize, section: Section) -> Vec<u64> {
    let Some(source) = self.shot_range(row) else {
      return Vec::new();
    };
    let id = self.shot_name(clips, self.shot_key(row));
    let Some(shot) = self.recipe.shots.get(id) else {
      return Vec::new();
    };
    let timing = self.timing();
    match section {
      Section::Camera => shot
        .camera
        .as_ref()
        .map(|path| path.output_keys(timing, row, &source))
        .unwrap_or_default(),
      Section::Speed => shot
        .speed
        .keyframes
        .iter()
        .filter(|k| source.contains(&k.source_ms))
        .filter_map(|k| timing.position(row, k.source_ms))
        .collect(),
      Section::Color | Section::Filters => shot
        .grade_keys
        .iter()
        .filter_map(|k| {
          timing
            .start_ms(row)
            .checked_add(k.time_ms)
            .filter(|t| *t <= timing.end_ms(row))
        })
        .collect(),
      _ => Vec::new(),
    }
  }
}

impl Review {
  pub(in crate::review) fn shot_key_times(&self, row: usize, section: Section) -> Vec<u64> {
    self
      .tape
      .output_key_times(&self.library.clips, row, section)
  }

  pub(in crate::review::studio) fn query_keys(
    &self,
    parked: Option<&str>,
    shot_id: &str,
    section: Section,
  ) -> Result<Value, String> {
    if parked.is_none() && self.preview.is_none() {
      return Err("Choose an open sequence to read shot keys.".into());
    }
    if !section.shot_local() {
      return Err("Choose camera, speed, color or filters for shot keys.".into());
    }
    let target = self.edit_view(parked);
    let row = target.locate(None, Some(shot_id))?;
    let keys = target.tape.output_key_times(target.clips, row, section);
    let timing = target.tape.timing();
    let time = target.position.min(timing.duration_ms().saturating_sub(1));
    let navigation = (!keys.is_empty()).then(|| {
      KeyNavigation::from_times(
        section,
        &keys,
        time,
        timing.end_ms(row),
        timing.duration_ms(),
      )
    });
    Ok(json!({
      "sequence_id":target.tape.sequence_id, "timeline_id":target.timeline_id(),
      "shot_id":shot_id, "inspector_section":section, "time_ms":time,
      "output":timing.start_ms(row)..timing.end_ms(row),
      "keys_ms":keys, "key_navigation":navigation,
    }))
  }
}
