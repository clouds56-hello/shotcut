use super::*;
use crate::{
  library::{Clip, storage::valid_digest},
  timing::Timeline,
};
use std::{collections::HashMap, ops::RangeInclusive};

fn in_range(values: &[f32], range: RangeInclusive<f32>) -> bool {
  values.iter().all(|v| range.contains(v))
}
fn rect(r: [f32; 4]) -> bool {
  in_range(&r, 0.0..=1.) && r[2] - r[0] >= 0.0001 && r[3] - r[1] >= 0.0001
}
fn ordered(times: impl Iterator<Item = u64>) -> bool {
  let mut prev = None;
  times
    .enumerate()
    .all(|(n, t)| n < 4096 && t <= 86_400_000 && prev.replace(t).is_none_or(|p| t > p))
}
fn id(s: &str) -> bool {
  !s.trim().is_empty() && s.len() <= 160 && !s.chars().any(char::is_control)
}

impl Pose {
  pub(crate) fn valid(&self) -> bool {
    in_range(&[self.x, self.y, self.z], -1000.0..=1000.)
      && in_range(&[self.width, self.height], 0.0001..=100.)
      && in_range(&self.rotation, -36000.0..=36000.)
      && (0.0..=1.).contains(&self.opacity)
      && (-8.0..=8.).contains(&self.exposure)
      && (0.0..=4.).contains(&self.saturation)
      && (0.0..=4.).contains(&self.glow)
      && (0.0..=64.).contains(&self.blur)
      && rect(self.crop)
  }
}
impl Surface {
  fn validate(&self) -> Result<(), &'static str> {
    if !self.pose.valid() {
      return Err("Invalid surface pose.");
    }
    if !ordered(self.keys.iter().map(|k| k.time_ms)) {
      return Err("Use up to 4096 surface keys in increasing time order within 24 hours.");
    }
    if !self.keys.iter().all(|k| k.pose.valid()) {
      return Err("Invalid surface key pose.");
    }
    if let Some(m) = self.mask
      && (!rect(m.rect) || !(0.0..=1.).contains(&m.feather))
    {
      return Err("Invalid surface mask rectangle or feather.");
    }
    Ok(())
  }
}
impl Camera {
  pub(crate) fn valid(&self) -> bool {
    in_range(&[self.x, self.y, self.z, self.focus_z], -1000.0..=1000.)
      && in_range(&self.rotation, -36000.0..=36000.)
      && (0.01..=100.).contains(&self.zoom)
      && (0.0..=64.).contains(&self.aperture)
  }
}
impl Playback {
  pub fn validate(&self, duration: u64) -> Result<(), String> {
    let end = self.out_ms.unwrap_or(duration);
    if self.in_ms >= end || end > duration {
      return Err(format!(
        "Invalid source trim {}..{end} ms for a source of {duration} ms.",
        self.in_ms
      ));
    }
    if !(0.01..=100.).contains(&self.rate) {
      return Err("Playback rate must be between 0.01 and 100.".into());
    }
    if !self.keys.is_empty() && self.rate != 1. {
      return Err("Set playback rate to 1 when using time keys.".into());
    }
    if !ordered(self.keys.iter().map(|k| k.time_ms)) {
      return Err("Use up to 4096 playback keys in increasing time order within 24 hours.".into());
    }
    if let Some(key) = self
      .keys
      .iter()
      .find(|k| !(self.in_ms..=end).contains(&k.source_ms))
    {
      return Err(format!(
        "Playback key at {} ms samples {} ms outside the source trim {}..{end} ms.",
        key.time_ms, key.source_ms, self.in_ms
      ));
    }
    Ok(())
  }
}

impl Snapshot {
  // Protect a pin against partial edits through a generic JSON patch. The
  // placement has its own independent transform, timing and blend controls.
  pub fn fingerprint(&self) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let body = serde_json::to_vec(&(&self.sequence_id, self.revision, &self.shots, &self.effects))
      .map_err(|e| e.to_string())?;
    Ok(crate::library::storage::hex(
      Sha256::new().chain_update(body),
    ))
  }

  pub fn timeline(&self, clips: &HashMap<&str, &Clip>) -> Result<Timeline, String> {
    let mut rows = vec![];
    for s in &self.shots {
      let c = *clips
        .get(s.clip_id.as_str())
        .ok_or_else(|| missing_clip("nested", &s.clip_id))?;
      if !id(&s.shot_id) || s.start_ms < c.start_ms || s.end_ms > c.end_ms || s.start_ms >= s.end_ms
      {
        return Err("A nested shot is outside its source clip.".into());
      }
      rows.push((s.shot_id.as_str(), s.start_ms..s.end_ms, c.into()));
    }
    self.effects.timeline_with_media(rows)
  }
}

impl Source {
  pub fn duration(&self, clips: &HashMap<&str, &Clip>) -> Result<u64, String> {
    match self {
      Self::Clip { clip_id } => {
        let c = clips
          .get(clip_id.as_str())
          .ok_or_else(|| missing_clip("layer", clip_id))?;
        Ok(c.end_ms - c.start_ms)
      }
      Self::Frames { files, fps } => Ok(files.len() as u64 * 1000 / *fps as u64),
      Self::Animation { animation: a } => Ok(a.frames as u64 * 1000 / a.fps as u64),
      Self::Sequence { snapshot } => Ok(snapshot.timeline(clips)?.duration_ms()),
      _ => Ok(86_400_000),
    }
  }

  fn valid(&self) -> bool {
    match self {
      Self::Clip { clip_id } => id(clip_id),
      Self::Text {
        text,
        size,
        color,
        font,
      } => {
        !text.trim().is_empty()
          && !text.contains('\0')
          && text.len() <= 8192
          && (1.0..=1080.).contains(size)
          && font.as_deref().is_none_or(id)
          && in_range(color, 0.0..=1.)
      }
      Self::Solid { color } | Self::Light { color } => in_range(color, 0.0..=1.),
      Self::Frames { files, fps } => {
        (1..=120).contains(fps)
          && (1..=3600).contains(&files.len())
          && files.iter().all(|v| valid_digest(v))
      }
      Self::Animation { animation: a } => {
        id(&a.id)
          && valid_digest(&a.manifest)
          && (1..=96).contains(&a.images.len())
          && a.images.iter().all(|v| valid_digest(v))
          && (1..=120).contains(&a.fps)
          && (1..=600).contains(&a.frames)
          && a.strengths.len() <= 16
          && a.strengths.values().all(|v| (0.0..=2.).contains(v))
      }
      Self::Sequence { snapshot: s } => id(&s.sequence_id) && s.revision > 0 && !s.shots.is_empty(),
    }
  }
}

// Imported IDs can contain paths. Use positions when an identifier would
// display a path, control characters or other untrusted punctuation.
fn printable(value: &str) -> bool {
  id(value)
    && value
      .chars()
      .all(|c| c.is_alphanumeric() || " ._-".contains(c))
}

fn missing_clip(kind: &str, clip_id: &str) -> String {
  if printable(clip_id) {
    format!("Missing {kind} clip {clip_id}.")
  } else {
    format!("Missing {kind} clip.")
  }
}

fn label(value: &str, index: usize) -> String {
  if printable(value) {
    format!("'{value}'")
  } else {
    format!("#{}", index + 1)
  }
}

fn span(p: &Placement, index: usize) -> String {
  format!("{} ({}..{} ms)", label(&p.id, index), p.start_ms, p.end_ms)
}

impl Track {
  fn validate_placement(&self, ti: usize, i: usize) -> Result<(), String> {
    let p = &self.placements[i];
    let track = || label(&self.id, ti);
    let location = || format!("Placement {} on track {}", label(&p.id, i), track());
    if p.start_ms >= p.end_ms || p.end_ms > 86_400_000 {
      return Err(format!(
        "{}. Invalid range {}..{} ms. Start before the end and finish within 24 hours.",
        location(),
        p.start_ms,
        p.end_ms
      ));
    }
    if i > 0 {
      let previous = &self.placements[i - 1];
      if p.start_ms < previous.end_ms {
        let reason = if p.end_ms <= previous.start_ms {
          "Out of order"
        } else {
          "Overlap"
        };
        return Err(format!(
          "{reason} on track {} between placements {} and {}.",
          track(),
          span(previous, i - 1),
          span(p, i)
        ));
      }
    }
    p.surface
      .validate()
      .map_err(|e| format!("{}. {e}", location()))?;
    if !p.source.valid() {
      return Err(format!("{}. Invalid source.", location()));
    }
    p.time
      .validate(86_400_000)
      .map_err(|e| format!("{}. {e}", location()))?;
    Ok(())
  }
}

impl Stage {
  pub fn validate(&self) -> Result<(), String> {
    if !self.camera.valid() {
      return Err("Invalid scene camera.".into());
    }
    if !ordered(self.camera_keys.iter().map(|k| k.time_ms)) {
      return Err("Use up to 4096 camera keys in increasing time order within 24 hours.".into());
    }
    if self.camera_keys.iter().any(|k| !k.camera.valid()) {
      return Err("Invalid camera key pose.".into());
    }
    self
      .primary
      .validate()
      .map_err(|e| format!("Primary track. {e}"))?;
    if self.tracks.len() > 48 {
      return Err(format!(
        "The scene has {} tracks. Use at most 48 additional tracks.",
        self.tracks.len()
      ));
    }
    let mut tracks = HashMap::new();
    let mut names = HashMap::new();
    for (ti, t) in self.tracks.iter().enumerate() {
      let track = || label(&t.id, ti);
      if !id(&t.id) {
        return Err(format!("Invalid ID for track #{}.", ti + 1));
      }
      if t.id == "primary" {
        return Err("The track ID 'primary' is reserved.".into());
      }
      if let Some(previous) = tracks.insert(t.id.as_str(), ti) {
        return Err(format!(
          "Duplicate track ID {} on tracks #{} and #{}.",
          track(),
          previous + 1,
          ti + 1
        ));
      }
      if t.name.len() > 240 {
        return Err(format!("The name of track {} exceeds 240 bytes.", track()));
      }
      for (i, p) in t.placements.iter().enumerate() {
        let location = || format!("Placement {} on track {}", label(&p.id, i), track());
        if names.len() >= 2048 {
          return Err(format!(
            "{} exceeds the scene limit of 2048 placements.",
            location()
          ));
        }
        if !id(&p.id) {
          return Err(format!(
            "Invalid ID for placement #{} on track {}.",
            i + 1,
            track()
          ));
        }
        if matches!(p.id.as_str(), "primary" | "camera") {
          return Err(format!("{} uses a reserved ID.", location()));
        }
        if let Some((first_track, first_index)) = names.insert(p.id.as_str(), (ti, i)) {
          let first = &self.tracks[first_track];
          let other = &first.placements[first_index];
          return Err(format!(
            "Duplicate placement ID {} on track {} ({}..{} ms). First used on track {} ({}..{} ms).",
            label(&p.id, i),
            track(),
            p.start_ms,
            p.end_ms,
            label(&first.id, first_track),
            other.start_ms,
            other.end_ms
          ));
        }
        t.validate_placement(ti, i)?;
      }
    }
    Ok(())
  }

  pub fn check_inputs(&self, owner: Option<&str>, clips: &[Clip]) -> Result<(), String> {
    let by_id = clips.iter().map(|c| (c.segment_id.as_str(), c)).collect();
    let mut path = owner.into_iter().collect::<Vec<_>>();
    self.check_path(&mut path, &by_id, &mut 0)
  }

  fn check_path<'a>(
    &'a self,
    path: &mut Vec<&'a str>,
    clips: &HashMap<&str, &Clip>,
    total: &mut usize,
  ) -> Result<(), String> {
    self.validate()?;
    *total += self.entries().count();
    if path.len() > 8 || *total > 4096 {
      return Err("Sequence nesting exceeds the render budget.".into());
    }
    for (ti, t) in self.tracks.iter().enumerate() {
      for (i, p) in t.placements.iter().enumerate() {
        if let Source::Sequence { snapshot: s } = &p.source {
          if path.contains(&s.sequence_id.as_str()) {
            return Err("A sequence cannot contain itself.".into());
          }
          if s.content_id != s.fingerprint()? {
            return Err(
              "The pinned edit changed. Pin a revision and replace the source as a whole.".into(),
            );
          }
          if let Some(child) = &s.effects.scene {
            path.push(&s.sequence_id);
            child.check_path(path, clips, total)?;
            path.pop();
          }
        }
        p.source
          .duration(clips)
          .and_then(|duration| p.time.validate(duration))
          .map_err(|e| {
            format!(
              "Placement {} on track {}. {e}",
              label(&p.id, i),
              label(&t.id, ti)
            )
          })?;
      }
    }
    Ok(())
  }

  pub fn walk<'a>(&'a self, visit: &mut impl FnMut(&'a Source)) {
    for p in self.entries() {
      visit(&p.source);
      if let Source::Sequence { snapshot: s } = &p.source
        && let Some(child) = &s.effects.scene
      {
        child.walk(visit);
      }
    }
  }
  pub fn inputs(&self) -> Vec<&str> {
    self
      .entries()
      .flat_map(|item| item.source.inputs())
      .collect()
  }
}

impl Source {
  pub fn inputs(&self) -> Vec<&str> {
    match self {
      Self::Clip { clip_id } => vec![clip_id],
      Self::Sequence { snapshot } => snapshot
        .shots
        .iter()
        .map(|s| s.clip_id.as_str())
        .chain(snapshot.effects.scene.iter().flat_map(|s| s.inputs()))
        .collect(),
      _ => Vec::new(),
    }
  }
}
