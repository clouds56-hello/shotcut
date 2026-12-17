mod share;
mod trim;

use crate::{
  library::Clip,
  review::{
    music::MusicSettings,
    tape::{Placements, SourceTape},
  },
};
use serde::{Deserialize, Serialize};
use std::{
  collections::{HashMap, HashSet},
  ops::Range,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::review) struct Edit {
  schema_version: u32,
  pub parent_version: Option<u64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub sequence_id: Option<String>,
  pub(super) resume: Cursor,
  pub music: Option<MusicSettings>,
  #[serde(default, skip_serializing_if = "crate::effects::Recipe::is_empty")]
  pub effects: crate::effects::Recipe,
  shots: Vec<Shot>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Cursor {
  Playhead { tape_ms: u64 },
  Compare { incoming: usize },
}

// Store identity and both source edges. A re-used ID or a changed source
// interval must not silently attach a saved trim to different footage.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Shot {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  shot_id: Option<String>,
  segment_id: String,
  source_collection: String,
  source_file: String,
  source_start_ms: u64,
  source_end_ms: u64,
  start_ms: u64,
  end_ms: u64,
}

impl Shot {
  fn new(source: &Clip, kept: Range<u64>, shot_id: Option<String>) -> Self {
    Self {
      shot_id,
      segment_id: source.segment_id.clone(),
      source_file: source.source_file.clone(),
      source_collection: source.source_collection.clone(),
      source_start_ms: source.start_ms,
      source_end_ms: source.end_ms,
      start_ms: kept.start,
      end_ms: kept.end,
    }
  }

  fn matches(&self, clip: &Clip) -> bool {
    clip.source_collection == self.source_collection
      && clip.source_file == self.source_file
      && clip.start_ms == self.source_start_ms
      && clip.end_ms == self.source_end_ms
  }
}

pub(in crate::review) struct Sequence {
  pub effects: crate::effects::Recipe,
  pub placements: Placements,
  pub indices: Vec<usize>,
  pub trims: HashMap<usize, Range<u64>>,
}

/// A request carries source intervals. Identity, full bounds and placement
/// always come from the loaded clips and the same validation as saved edits.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::review) struct ShotInput {
  #[serde(alias = "clip_id")]
  segment_id: Option<String>,
  shot_id: Option<String>,
  start_ms: Option<u64>,
  end_ms: Option<u64>,
}

impl From<&crate::project::Shot> for ShotInput {
  fn from(value: &crate::project::Shot) -> Self {
    Self {
      shot_id: Some(value.shot_id.clone()),
      segment_id: Some(value.clip_id.clone()),
      start_ms: Some(value.start_ms),
      end_ms: Some(value.end_ms),
    }
  }
}

impl Sequence {
  pub(in crate::review) fn assemble(clips: &[Clip], shots: Vec<ShotInput>) -> Result<Self, String> {
    let by_id: HashMap<_, _> = clips
      .iter()
      .enumerate()
      .map(|(i, c)| (c.segment_id.as_str(), i))
      .collect();
    let mut resolved = Vec::with_capacity(shots.len());
    for (row, shot) in shots.into_iter().enumerate() {
      let &index = by_id
        .get(
          shot
            .segment_id
            .as_deref()
            .ok_or("Each shot needs a clip_id.")?,
        )
        .ok_or_else(|| format!("Unknown segment_id at shot {}.", row + 1))?;
      let clip = &clips[index];
      let start = shot.start_ms.unwrap_or(clip.start_ms);
      let end = shot.end_ms.unwrap_or(clip.end_ms);
      resolved.push(Shot::new(clip, start..end, shot.shot_id));
    }
    Edit {
      schema_version: 1,
      sequence_id: None,
      parent_version: None,
      resume: Cursor::Playhead { tape_ms: 0 },
      music: None,
      effects: Default::default(),
      shots: resolved,
    }
    .resolve(clips)
  }
}

impl Sequence {
  pub(in crate::review) fn validate_handles(&self, clips: &[Clip]) -> Result<(), String> {
    if self
      .effects
      .transitions
      .iter()
      .any(|j| !j.alignment.is_overlap())
    {
      self
        .effects
        .timeline_with_media(self.indices.iter().map(|&key| {
          let clip = &clips[self.placements.source(key)];
          let id = self.placements.shot_id(key).unwrap_or(&clip.segment_id);
          let source = self
            .trims
            .get(&key)
            .cloned()
            .unwrap_or(clip.start_ms..clip.end_ms);
          (id, source, clip.into())
        }))?;
    }
    Ok(())
  }
}

impl Edit {
  pub(super) fn stored_timeline_id(&self) -> String {
    let mut digest = crate::review::control::TimelineHash::new(self.sequence_id.as_deref());
    for s in &self.shots {
      digest.shot(
        [
          s.shot_id.as_deref().unwrap_or(&s.segment_id),
          &s.segment_id,
          &s.source_collection,
          &s.source_file,
        ],
        [s.source_start_ms, s.source_end_ms, s.start_ms, s.end_ms],
      );
    }
    digest.finish(&self.effects)
  }

  pub(super) fn inputs(&self) -> impl Iterator<Item = &str> {
    self
      .shots
      .iter()
      .map(|s| s.segment_id.as_str())
      .chain(self.effects.scene.iter().flat_map(|stage| stage.inputs()))
  }

  pub(in crate::review) fn retained_shots(&self) -> impl Iterator<Item = (&str, &str, Range<u64>)> {
    self.shots.iter().map(|s| {
      (
        s.segment_id.as_str(),
        s.shot_id.as_deref().unwrap_or(&s.segment_id),
        s.start_ms..s.end_ms,
      )
    })
  }

  pub(in crate::review) fn project_shots(&self) -> Vec<crate::project::Shot> {
    self
      .shots
      .iter()
      .map(|s| crate::project::Shot {
        shot_id: s.shot_id.clone().unwrap_or_else(|| s.segment_id.clone()),
        clip_id: s.segment_id.clone(),
        start_ms: s.start_ms,
        end_ms: s.end_ms,
      })
      .collect()
  }

  pub(super) fn same_cut(&self, other: &Self) -> bool {
    self.sequence_id == other.sequence_id
      && self.shots == other.shots
      && self.effects == other.effects
      && self.music == other.music
  }

  pub fn summary(&self) -> (usize, u64) {
    (
      self.shots.len(),
      self.timing().map(|t| t.duration_ms()).unwrap_or_default(),
    )
  }

  pub(super) fn timing(&self) -> Result<crate::timing::Timeline, String> {
    self.effects.timeline(self.shots.iter().map(|s| {
      (
        s.shot_id.as_deref().unwrap_or(&s.segment_id),
        s.start_ms..s.end_ms,
      )
    }))
  }

  pub fn capture(
    originals: &[Clip],
    tape: &SourceTape,
    shots: impl Iterator<Item = (usize, Range<u64>)>,
    comparison: Option<(usize, [Range<u64>; 2])>,
    tape_ms: u64,
    music: Option<MusicSettings>,
    parent_version: Option<u64>,
  ) -> Result<Self, String> {
    let mut shots: Vec<_> = shots
      .map(|(index, range)| {
        Shot::new(
          &originals[tape.placements.source(index)],
          range,
          tape.placements.shot_id(index).map(str::to_owned),
        )
      })
      .collect();
    let resume = if let Some((incoming, [left, right])) = comparison {
      if incoming == 0 || incoming >= shots.len() {
        return Err("The proposed cut is no longer on this timeline.".into());
      }
      // Preserve the opposite edges, which can belong to other edits.
      shots[incoming - 1].end_ms = left.end;
      shots[incoming].start_ms = right.start;
      Cursor::Compare { incoming }
    } else {
      Cursor::Playhead { tape_ms }
    };
    let edit = Self {
      schema_version: 1,
      shots,
      effects: tape.recipe.clone(),
      sequence_id: tape.sequence_id.clone(),
      music,
      resume,
      parent_version,
    };
    edit.validate()?;
    if matches!(resume, Cursor::Compare { .. })
      && edit
        .effects
        .transitions
        .iter()
        .any(|j| !j.alignment.is_overlap())
    {
      edit.resolve(originals)?;
    }
    Ok(edit)
  }

  pub(super) fn validate(&self) -> Result<(), String> {
    if let Some(music) = &self.music {
      music.validate()?;
    }
    self.validate_picture()
  }

  pub(super) fn validate_picture(&self) -> Result<(), String> {
    if self.schema_version != 1 || self.shots.is_empty() || self.parent_version == Some(0) {
      return Err("Unsupported or empty edit.".into());
    }
    let mut total = 0u64;
    let mut seen = HashSet::new();
    for shot in &self.shots {
      let id = shot.shot_id.as_deref().unwrap_or(&shot.segment_id);
      if id.trim().is_empty()
        || !seen.insert(id)
        || shot.start_ms < shot.source_start_ms
        || shot.end_ms > shot.source_end_ms
        || shot.start_ms >= shot.end_ms
      {
        return Err("Each shot needs a unique shot_id and valid source interval.".into());
      }
      total = total
        .checked_add(shot.end_ms - shot.start_ms)
        .ok_or("The edit is too long.")?;
    }
    let total = self.timing()?.duration_ms();
    match self.resume {
      Cursor::Playhead { tape_ms } if tape_ms <= total => Ok(()),
      Cursor::Compare { incoming } if (1..self.shots.len()).contains(&incoming) => Ok(()),
      _ => Err("The saved position is outside this edit.".into()),
    }
  }

  // An in-place edit must keep the current occurrence keys even after a
  // move or removal has changed the first occurrence of a repeated clip.
  pub fn retained_on(
    &self,
    clips: &[Clip],
    tape: &SourceTape,
    keys: &[usize],
  ) -> Result<Vec<(usize, Range<u64>)>, String> {
    if keys.len() != self.shots.len() {
      return Err("The shot list changed.".into());
    }
    self
      .shots
      .iter()
      .zip(keys)
      .map(|(shot, &key)| {
        let clip = &clips[tape.placements.source(key)];
        if !shot.matches(clip)
          || shot.segment_id != clip.segment_id
          || tape.placements.shot_id(key) != shot.shot_id.as_deref()
        {
          return Err("The shot list changed.".into());
        }
        Ok((key, shot.start_ms..shot.end_ms))
      })
      .collect()
  }

  pub fn resolve(&self, clips: &[Clip]) -> Result<Sequence, String> {
    self.validate()?;
    if let Some(scene) = &self.effects.scene {
      scene.check_inputs(self.sequence_id.as_deref(), clips)?;
    }
    let by_id: HashMap<_, _> = clips
      .iter()
      .enumerate()
      .map(|(index, clip)| (clip.segment_id.as_str(), index))
      .collect();
    let mut placements = Placements::default();
    let mut indices = Vec::with_capacity(self.shots.len());
    let mut trims = HashMap::new();
    for (row, shot) in self.shots.iter().enumerate() {
      let index = by_id
        .get(shot.segment_id.as_str())
        .copied()
        .filter(|&index| shot.matches(&clips[index]))
        .ok_or_else(|| {
          format!(
            "Shot {} is missing or changed. Restore its original clip and refresh.",
            row + 1
          )
        })?;
      let index = placements.push(index, shot.shot_id.clone());
      indices.push(index);
      if shot.start_ms != shot.source_start_ms || shot.end_ms != shot.source_end_ms {
        trims.insert(index, shot.start_ms..shot.end_ms);
      }
    }
    let resolved = Sequence {
      effects: self.effects.clone(),
      placements,
      indices,
      trims,
    };
    resolved.validate_handles(clips)?;
    Ok(resolved)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  pub(super) fn source(id: &str) -> Clip {
    serde_json::from_value(json!({
      "schema_version": 1, "segment_id": id, "source_collection": "test",
      "source_file": "test.mp4", "start_ms": 500, "end_ms": 1800,
      "description": "unused", "image_quality": { "score": 4, "reason": "unused" }
    }))
    .unwrap()
  }

  #[test]
  fn assemble_validates_the_entire_sequence_before_exposing_it() {
    let clips = [source("one"), source("two")];
    let build = |shots| Sequence::assemble(&clips, serde_json::from_value(shots).unwrap());
    let result = build(json!([{"segment_id":"two","start_ms":600},{"segment_id":"one"}])).unwrap();
    assert_eq!(result.indices, [1, 0]);
    assert_eq!(result.trims[&1], 600..1800);
    assert!(!result.trims.contains_key(&0));
    for invalid in [
      json!([]),
      json!([{"segment_id":"one"},{"segment_id":"one"}]),
      json!([{"segment_id":"one"},{"segment_id":"missing"}]),
      json!([{"segment_id":"one","start_ms":499}]),
      json!([{"segment_id":"one","end_ms":1801}]),
      json!([{"segment_id":"one","start_ms":1200,"end_ms":1200}]),
    ] {
      assert!(build(invalid).is_err());
    }
  }

  #[test]
  fn saving_a_second_join_preserves_the_first_and_resolves_by_id_in_saved_order() {
    let clips = [source("a"), source("b"), source("c")];
    let first = Edit::capture(
      &clips,
      &SourceTape::default(),
      (0..3).map(|index| (index, 500..1800)),
      Some((1, [500..1700, 600..1800])),
      0,
      None,
      None,
    )
    .unwrap();
    let retained = first.resolve(&clips).unwrap();
    let second = Edit::capture(
      &clips,
      &SourceTape::default(),
      retained
        .indices
        .iter()
        .copied()
        .map(|i| (i, retained.trims.get(&i).cloned().unwrap_or(500..1800))),
      Some((2, [500..1300, 710..1800])),
      0,
      None,
      Some(1),
    )
    .unwrap();
    let bytes = serde_json::to_string(&second).unwrap();
    assert!(!bytes.contains("unused"));
    let saved: Edit = serde_json::from_str(&bytes).unwrap();
    assert_eq!(saved, second);
    assert_eq!(saved.resume, Cursor::Compare { incoming: 2 });
    let reopened = saved
      .resolve(&[source("c"), source("a"), source("b")])
      .unwrap();
    assert_eq!(reopened.indices, [1, 2, 0]);
    assert_eq!(reopened.trims[&2], 600..1300);
    assert_eq!(reopened.trims[&1], 500..1700);
    assert_eq!(reopened.trims[&0], 710..1800);
    assert_eq!(first.shots[1].end_ms, 1800);
  }

  #[test]
  fn clipboard_contains_the_proposed_sequence_and_mix_without_private_details() {
    let clips = [source("a"), source("b")];
    let music = MusicSettings {
      path: std::path::absolute("private/reference.wav").unwrap(),
      start_ms: -125,
      clip: Default::default(),
      volume_keys: Default::default(),
      level: 35,
      enabled: true,
      solo: false,
    };
    let mut edit = Edit::capture(
      &clips,
      &SourceTape::default(),
      [(1, 700..1600), (0, 600..1200)].into_iter(),
      Some((1, [700..1540, 635..1200])),
      0,
      Some(music),
      Some(4),
    )
    .unwrap();
    let value: serde_json::Value = serde_json::from_str(&edit.clipboard_json().unwrap()).unwrap();
    assert_eq!(
      value,
      json!({
        "schema_version": 1, "base_version": 4, "total_duration_ms": 1405,
        "shots": [
          {"segment_id":"b", "source_file":"test.mp4", "start_ms":700, "end_ms":1540, "timeline_start_ms":0, "timeline_end_ms":840},
          {"segment_id":"a", "source_file":"test.mp4", "start_ms":635, "end_ms":1200, "timeline_start_ms":840, "timeline_end_ms":1405}
        ],
        "music": {"file_name":"reference.wav", "start_ms":-125, "level_percent":35, "enabled":true, "solo":false}
      })
    );
    edit.music = None;
    assert!(edit.clipboard_json().unwrap().contains("\"music\": null"));
  }

  #[test]
  fn invalid_edits_never_fall_back_to_a_subset_or_to_new_source_edges() {
    let mut clips = [source("a"), source("b")];
    let capture = |a, b| {
      Edit::capture(
        &clips,
        &SourceTape::default(),
        [(0, a), (1, b)].into_iter(),
        None,
        0,
        None,
        None,
      )
    };
    assert!(capture(490..1000, 500..1800).is_err());
    assert!(capture(500..1000, 900..900).is_err());
    let mut edit = capture(500..1000, 600..1700).unwrap();
    assert!(edit.resolve(&clips[..1]).is_err());
    clips[1].start_ms += 1;
    assert!(edit.resolve(&clips).is_err());
    edit.resume = Cursor::Compare { incoming: 0 };
    assert!(edit.validate().is_err());
    edit.resume = Cursor::Playhead { tape_ms: 1601 };
    assert!(edit.validate().is_err());
    edit.resume = Cursor::Playhead { tape_ms: 1600 };
    assert!(edit.validate().is_ok());
    edit.shots.push(edit.shots[0].clone());
    assert!(edit.validate().is_err());
  }
}
