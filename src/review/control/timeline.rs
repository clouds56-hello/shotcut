use super::*;
use std::ops::Range;

type Shot = (usize, Range<u64>);

// Deliberately exclude review state and in-memory library indices. An agent
// can seek, inspect notes and reopen a version between planning and writing.
fn timeline_id(clips: &[Clip], tape: &tape::SourceTape, shots: &[Shot]) -> String {
  timeline_with_recipe(
    clips,
    tape.sequence_id.as_deref(),
    &tape.placements,
    shots.iter().cloned(),
    &tape.recipe,
  )
}

fn timeline_with_recipe(
  clips: &[Clip],
  sequence: Option<&str>,
  placements: &tape::Placements,
  shots: impl IntoIterator<Item = Shot>,
  recipe: &crate::effects::Recipe,
) -> String {
  let mut digest = TimelineHash::new(sequence);
  for (index, range) in shots {
    let clip = &clips[placements.source(index)];
    digest.shot(
      [
        placements.shot_id(index).unwrap_or(&clip.segment_id),
        &clip.segment_id,
        &clip.source_collection,
        &clip.source_file,
      ],
      [clip.start_ms, clip.end_ms, range.start, range.end],
    );
  }
  digest.finish(recipe)
}

fn timeline(clips: &[Clip], tape: &tape::SourceTape, shots: &[Shot]) -> Result<Value, String> {
  let timing = tape
    .recipe
    .timeline_with_media(shots.iter().map(|(index, range)| {
      (
        tape
          .placements
          .shot_id(*index)
          .unwrap_or(&clips[tape.placements.source(*index)].segment_id),
        range.clone(),
        (&clips[tape.placements.source(*index)]).into(),
      )
    }))?;
  let rows: Vec<_> = shots
    .iter()
    .enumerate()
    .map(|(row, (index, range))| {
      let clip = &clips[tape.placements.source(*index)];
      let id=tape.shot_name(clips,*index);
      let start=timing.start_ms(row);
      let end=timing.end_ms(row);
      let mut item = json!({
        "shot":row+1, "shot_id":id, "clip_id":clip.segment_id, "segment_id":clip.segment_id, "source_file":clip.source_file,
        "video":tape.recipe.video(id),
        "video_fades":tape.recipe.video(id).fades(&timing,row),
        "audio":clip.image_sha256.is_none().then(||tape.recipe.audio(id)),
        "audio_fades":clip.image_sha256.is_none().then(||tape.recipe.audio(id).envelope(start,end)),
        "start_ms":range.start, "end_ms":range.end, "timeline_start_ms":start, "timeline_end_ms":end,
        "kind":if clip.image_sha256.is_some() {"image"}else{"video"}
      });
      let body = timing.body(row);
      if body != (start..end) {
        item["retained_output"] = json!(body);
      }
      item
    })
    .collect();
  Ok(
    json!({"sequence_id":tape.sequence_id,"shots":rows,"duration_ms":timing.duration_ms(),"timeline_id":timeline_id(clips,tape,shots),"effects_id":fingerprint(&tape.recipe),
      "scene":tape.recipe.scene.as_ref().map(|s| json!({"tracks":s.tracks.len(),"placements":s.entries().count(),"camera_keys":s.camera_keys.len()}))}),
  )
}

impl super::target::EditView<'_> {
  pub(in crate::review) fn timeline_id(&self) -> String {
    self.id_for_recipe(&self.tape.recipe, None)
  }

  pub(in crate::review) fn id_for_inputs(
    &self,
    placements: &tape::Placements,
    shots: impl IntoIterator<Item = Shot>,
    recipe: &crate::effects::Recipe,
  ) -> String {
    timeline_with_recipe(
      self.clips,
      self.tape.sequence_id.as_deref(),
      placements,
      shots,
      recipe,
    )
  }

  pub(in crate::review) fn id_for_recipe(
    &self,
    recipe: &crate::effects::Recipe,
    trim: Option<crate::timing::TrimPlan>,
  ) -> String {
    self.id_for_inputs(
      &self.tape.placements,
      self.tape.shots_after_trim(trim),
      recipe,
    )
  }

  // An audio-only patch can introduce a shot entry in an otherwise empty
  // recipe. Strip those entries too when comparing still frame renders.
  pub(in crate::review) fn picture_id(&self) -> String {
    let mut recipe = self.tape.recipe.clone();
    recipe.mixer = Default::default();
    recipe.shots.retain(|_, shot| {
      shot.audio = Default::default();
      *shot != Default::default()
    });
    self.id_for_recipe(&recipe, None)
  }

  pub(super) fn check_timeline(&self, expected: &Value) -> Result<(), String> {
    let expected = expected
      .as_str()
      .ok_or("if_timeline must be a timeline_id string.")?;
    if expected != self.timeline_id() {
      return Err("The timeline has changed. Read timeline again before retrying.".into());
    }
    Ok(())
  }

  pub(super) fn agent_timeline(&self) -> Value {
    timeline(
      self.clips,
      self.tape,
      &self.tape.shots().collect::<Vec<_>>(),
    )
    .expect("validated active timeline")
  }
}

impl Review {
  pub(in crate::review) fn current_timeline_id(&self) -> String {
    self.edit_view(None).timeline_id()
  }

  pub(super) fn agent_index(
    &self,
    parked: Option<&str>,
    offset: usize,
    limit: usize,
    pool: bool,
    filter: Option<studio::IndexFilter>,
    cx: &App,
  ) -> Result<Value, String> {
    if parked.is_none() && self.preview.is_none() {
      return Err("Open a sequence to inspect its edit index.".into());
    }
    if !(1..=500).contains(&limit) {
      return Err("Use a page size of 1 to 500 events.".into());
    }
    let view = self.edit_view(parked);
    let tape = view.tape;
    let timing = tape.timing();
    let filter = filter.unwrap_or(if pool {
      self.studio.index_filter
    } else {
      studio::IndexFilter::All
    });
    let rows = self.index_rows(tape, filter, pool, cx);
    if filter == studio::IndexFilter::Reused {
      let reuse = tape.reuses(view.clips);
      let items = (offset..rows.len())
        .take(limit)
        .filter_map(|row| {
          let index = rows.get(row)?;
          let item = reuse.items[index];
          let key = tape.shot_key(item.row);
          let clip = view.clip_at(key);
          Some(json!({
            "index_reuse":index+1, "group":item.group+1,
            "shot":item.row+1, "shot_id":view.shot_id(key), "clip_id":clip.segment_id,
            "source_file":clip.source_file, "start_ms":item.source_ms, "end_ms":item.source_end_ms,
            "timeline_start_ms":item.tape_ms, "timeline_end_ms":item.tape_end_ms,
            "duration_ms":item.tape_end_ms-item.tape_ms, "seek_ms":item.tape_ms,
          }))
        })
        .collect::<Vec<_>>();
      let active = if parked.is_some() {
        reuse.at(view.position, timing.at(view.position).map(|p| p.0))
      } else {
        self.current_reuse()
      };
      let next = active
        .and_then(|i| reuse.next_match(timing, i, view.position))
        .map(|target| {
          let row = reuse.items[target.index].row;
          json!({
            "index_reuse":target.index+1,"shot_id":view.shot_id(tape.shot_key(row)),
            "source_ms":target.source_ms, "tape_ms":target.tape_ms
          })
        });
      return Ok(json!({
        "timeline_id":view.timeline_id(), "sequence_id":tape.sequence_id,
        "active_reuse":active.map(|n| n+1), "group_count":reuse.group_count(), "next_match":next,
        "reuse_count":reuse.items.len(), "total":rows.len(), "offset":offset, "reused":items,
      }));
    }
    if filter == studio::IndexFilter::Markers {
      let markers = (offset..rows.len())
        .take(limit)
        .filter_map(|row| {
          let index = rows.get(row)?;
          let m = tape.clip_markers()[index];
          let key = tape.shot_key(m.row);
          let clip = view.clip_at(key);
          let point = &clip.time_points[m.point];
          Some(json!({
            "index_marker":index+1, "marker":m.point+1, "description":point.description,
            "shot":m.row+1, "shot_id":view.shot_id(key), "clip_id":clip.segment_id,
            "source_file":clip.source_file, "start_ms":m.source_ms, "end_ms":m.source_end_ms,
            "timeline_start_ms":m.tape_ms, "timeline_end_ms":m.tape_end_ms,
            "duration_ms":m.tape_end_ms.map(|end| end-m.tape_ms), "seek_ms":m.tape_ms,
          }))
        })
        .collect::<Vec<_>>();
      let active = if parked.is_some() {
        tape.marker_at(view.position, timing.at(view.position).map(|p| p.0), None)
      } else {
        self.current_index_marker()
      };
      return Ok(json!({
        "timeline_id":view.timeline_id(), "sequence_id":tape.sequence_id,
        "active_marker":active.map(|n| n+1),
        "marker_count":tape.clip_markers().len(), "total":rows.len(), "offset":offset, "markers":markers,
      }));
    }
    let events = (offset..rows.len())
      .take(limit)
      .filter_map(|row| {
        let index = rows.get(row)?;
        let event = tape.events()[index];
        let range = event.record(timing);
        let key = tape.shot_key(event.row);
        let mut item = if let Some(kind) = event.transition {
          json!({
            "type":"transition", "kind":kind,
            "alignment":timing.outgoing(event.row).alignment,
            "cut_ms":timing.cut_ms(event.row+1),
            "from_shot_id":view.shot_id(key), "to_shot_id":view.shot_id(tape.shot_key(event.row+1))
          })
        } else {
          let source = tape.shot_range(event.row)?;
          let clip = view.clip_at(key);
          json!({
            "type":"shot", "shot":event.row+1, "shot_id":view.shot_id(key),
            "clip_id":clip.segment_id, "source_file":clip.source_file,
            "start_ms":source.start, "end_ms":source.end, "retimed":timing.retimed(event.row)
          })
        };
        if event.transition.is_some() {
          let curve = timing.outgoing(event.row).curve;
          if !curve.is_linear() {
            item["curve"] = json!(curve);
          }
        }
        item["event"] = json!(index + 1);
        item["timeline_start_ms"] = json!(range.start);
        item["timeline_end_ms"] = json!(range.end);
        item["duration_ms"] = json!(range.end - range.start);
        item["seek_ms"] = json!(event.seek_ms(timing));
        Some(item)
      })
      .collect::<Vec<_>>();
    Ok(json!({
      "timeline_id":view.timeline_id(), "sequence_id":tape.sequence_id,
      "active_event":tape.event_at(view.position).map(|n| n+1),
      "event_count":tape.events().len(), "marker_count":tape.clip_markers().len(),
      "total":rows.len(), "offset":offset, "events":events,
    }))
  }

  pub(super) fn agent_trim(
    &mut self,
    parked: Option<&str>,
    requests: Vec<drafts::ShotInput>,
    dry_run: bool,
    cx: &mut Context<Self>,
  ) -> Result<Value, String> {
    if parked.is_none() && !self.can_trim() {
      return Err(
        "Open an editable sequence and finish any pending cut or interaction first.".into(),
      );
    }
    let view = self.edit_view(parked);
    let clips = view.clips;
    let before: Vec<_> = view.tape.shots().collect();
    let after = drafts::Sequence::trimmed(clips, &view.tape.placements, before.clone(), requests)?;
    let mut result = timeline(clips, view.tape, &after)?;
    let changes = before
      .iter()
      .zip(&after)
      .enumerate()
      .filter(|(_, (a, b))| a != b)
      .map(|(row, ((index, previous), (_, next)))| {
        json!({
          "shot":row+1, "shot_id":view.shot_id(*index), "clip_id":view.clip_at(*index).segment_id, "segment_id":view.clip_at(*index).segment_id,
          "before":{"start_ms":previous.start, "end_ms":previous.end},
          "after":{"start_ms":next.start, "end_ms":next.end}
        })
      })
      .collect();
    result["changes"] = Value::Array(changes);
    result["prior_timeline_id"] = json!(timeline_id(clips, view.tape, &before));
    result["prior_duration_ms"] = json!(view.tape.duration());
    result["applied"] = json!(!dry_run && self.trim_target(parked, after, cx)?);
    Ok(result)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn clip(id: &str) -> Clip {
    serde_json::from_value(json!({
      "schema_version": 1, "segment_id": id, "source_collection": "test",
      "source_file": "test.mp4", "start_ms": 500, "end_ms": 1800,
      "description": "unused", "image_quality": { "score": 4, "reason": "unused" }
    }))
    .unwrap()
  }

  #[test]
  fn identity_tracks_order_and_intervals_but_survives_library_sorting() {
    let mut clips = [clip("one"), clip("two")];
    let shots = [(0, 600..1100), (1, 500..1000)];
    let id = timeline_id(&clips, &tape::SourceTape::default(), &shots);
    assert_ne!(
      id,
      timeline_id(
        &clips,
        &tape::SourceTape::default(),
        &[(0, 601..1101), (1, 500..1000)]
      )
    );
    assert_ne!(
      id,
      timeline_id(
        &clips,
        &tape::SourceTape::default(),
        &[(1, 500..1000), (0, 600..1100)]
      )
    );
    clips.swap(0, 1);
    clips[0].description = "revised".into();
    let reordered = [(1, 600..1100), (0, 500..1000)];
    assert_eq!(
      id,
      timeline_id(&clips, &tape::SourceTape::default(), &reordered)
    );
    clips[0].end_ms += 1;
    assert_ne!(
      id,
      timeline_id(&clips, &tape::SourceTape::default(), &reordered)
    );
    clips[0].end_ms -= 1;
    clips[0].source_file = "different.mp4".into();
    assert_ne!(
      id,
      timeline_id(&clips, &tape::SourceTape::default(), &reordered)
    );
  }
}
