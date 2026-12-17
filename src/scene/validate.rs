use super::*;
use crate::{
  library::{Clip, storage::valid_digest},
  timing::Timeline,
};
use std::{
  collections::{HashMap, HashSet},
  ops::RangeInclusive,
};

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
  fn valid(&self) -> bool {
    self.pose.valid()
      && ordered(self.keys.iter().map(|k| k.time_ms))
      && self.keys.iter().all(|k| k.pose.valid())
      && self
        .mask
        .is_none_or(|m| rect(m.rect) && (0.0..=1.).contains(&m.feather))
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
    if self.in_ms >= end
      || end > duration
      || !(0.01..=100.).contains(&self.rate)
      || (!self.keys.is_empty() && self.rate != 1.)
      || !ordered(self.keys.iter().map(|k| k.time_ms))
      || self
        .keys
        .iter()
        .any(|k| !(self.in_ms..=end).contains(&k.source_ms))
    {
      return Err("Invalid placement trim, rate or time keys.".into());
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
        .ok_or_else(|| format!("Missing nested clip {}.", s.clip_id))?;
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
          .ok_or_else(|| format!("Missing layer clip {clip_id}."))?;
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

impl Stage {
  pub fn validate(&self) -> Result<(), String> {
    if !self.camera.valid()
      || !ordered(self.camera_keys.iter().map(|k| k.time_ms))
      || self.camera_keys.iter().any(|k| !k.camera.valid())
      || !self.primary.valid()
      || self.tracks.len() > 48
    {
      return Err("Invalid scene camera, primary surface or track count.".into());
    }
    let mut tracks = HashSet::from(["primary"]);
    let mut names = HashSet::from(["primary", "camera"]);
    let mut count = 0;
    for t in &self.tracks {
      if !id(&t.id) || !tracks.insert(&t.id) || t.name.len() > 240 {
        return Err("Invalid or duplicate track ID.".into());
      }
      let mut end = 0;
      for p in &t.placements {
        count += 1;
        if count > 2048
          || !id(&p.id)
          || !names.insert(&p.id)
          || p.start_ms < end
          || p.start_ms >= p.end_ms
          || p.end_ms > 86_400_000
          || !p.surface.valid()
          || !p.source.valid()
        {
          return Err(format!(
            "Invalid, duplicate or overlapping placement on {}.",
            t.id
          ));
        }
        p.time.validate(86_400_000)?;
        end = p.end_ms;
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
    for p in self.entries() {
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
      p.time.validate(p.source.duration(clips)?)?;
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
