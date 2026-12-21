//! A render pass has one portable locator and one exact clock. Keep
//! member identities in the graph so a single frame can be checked
//! without opening any earlier member or trusting a poster image.
use crate::{
  Error, Id, Media, MediaKind, Object, Project, Size, SourceIdentity, Time, TimeError, invalid,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::Arc;

/// The final decimal field before .png is the frame number. Its width
/// is a minimum, so a run can cross from 9999 to 10000.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NumberedPng<'a> {
  prefix: &'a str,
  extension: &'a str,
  first: u64,
  width: usize,
}

impl<'a> NumberedPng<'a> {
  pub fn parse(path: &'a str) -> Option<Self> {
    let (stem, extension) = path.rsplit_once('.')?;
    if !extension.eq_ignore_ascii_case("png") {
      return None;
    }
    let prefix = stem.trim_end_matches(|c: char| c.is_ascii_digit());
    let digits = &stem[prefix.len()..];
    let first = digits.parse::<u64>().ok()?;
    Some(Self {
      prefix,
      extension,
      first,
      width: digits.len(),
    })
  }

  pub fn number(self, index: usize) -> Option<u64> {
    self.first.checked_add(index.try_into().ok()?)
  }

  pub fn member(self, index: usize) -> Option<String> {
    let n = self.number(index)?;
    Some(format!(
      "{}{:0width$}.{}",
      self.prefix,
      n,
      self.extension,
      width = self.width
    ))
  }

  pub(crate) fn prefix(self) -> &'a str {
    self.prefix
  }

  pub fn label(self) -> &'a str {
    self
      .prefix
      .rsplit('/')
      .next()
      .unwrap_or_default()
      .trim_end_matches([' ', '.', '-', '_'])
  }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameSequence {
  pub size: Size,
  pub frame_duration: Time,
  pub members: Arc<[SourceIdentity]>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FrameMember {
  /// The zero-based index inside the asset and the number on disk.
  pub index: usize,
  pub number: u64,
  pub path: String,
  pub at: Time,
}

impl FrameSequence {
  pub fn duration(&self) -> Result<Time, TimeError> {
    self.frame_duration.times(self.members.len() as u64)
  }

  pub fn locate(&self, first: &str, at: Time) -> Option<FrameMember> {
    let index = usize::try_from(at.index_of(self.frame_duration).ok()?).ok()?;
    self.members.get(index)?;
    let name = NumberedPng::parse(first)?;
    Some(FrameMember {
      index,
      number: name.number(index)?,
      path: name.member(index)?,
      at: self.frame_duration.times(index as u64).ok()?,
    })
  }

  /// Two passes that start with the same transparent frame may diverge
  /// later. Include all ordered content, independent of naming and rate.
  pub fn identity(&self) -> Option<SourceIdentity> {
    if self.members.is_empty() {
      return None;
    }
    let mut bytes = 0u64;
    let start = Sha256::new()
      .chain_update(b"clip-review/frames/v1")
      .chain_update((self.members.len() as u64).to_le_bytes());
    let mut sample = start.clone();
    let mut full = start;
    for file in self.members.iter() {
      if !file.valid() {
        return None;
      }
      bytes = bytes.checked_add(file.bytes)?;
      sample.update(file.bytes.to_le_bytes());
      sample.update(&file.sample_sha256);
      full.update(file.bytes.to_le_bytes());
      full.update(file.sha256.as_ref()?);
    }
    Some(SourceIdentity {
      bytes,
      sample_sha256: hex::encode(sample.finalize()),
      sha256: Some(hex::encode(full.finalize())),
    })
  }

  pub(crate) fn validate(&self, id: &Id, media: &Media) -> Result<(), Error> {
    let valid = NumberedPng::parse(&media.path)
      .and_then(|pattern| pattern.number(self.members.len().checked_sub(1)?));
    if valid.is_none() {
      return Err(invalid(id, "expected a nonempty numbered PNG range"));
    }
    if self.frame_duration == Time::ZERO {
      return Err(invalid(id, "render frame duration must be positive"));
    }
    if self
      .identity()
      .as_ref()
      .is_none_or(|saved| media.identity.as_ref() != Some(saved))
    {
      return Err(invalid(
        id,
        "render requires the ordered identities of every PNG frame",
      ));
    }
    self.duration()?;
    Ok(())
  }
}

impl Media {
  /// Resolve a set member to an ordinary checked still. Its cache key
  /// contains only the selected path and the selected file's identity.
  pub fn frame_member(&self, at: Time) -> Option<(FrameMember, Self)> {
    let MediaKind::Frames(frames) = &self.media else {
      return None;
    };
    let member = frames.locate(&self.path, at)?;
    let image = Self {
      folder: self.folder.clone(),
      path: member.path.clone(),
      media: MediaKind::Image { size: frames.size },
      identity: Some(frames.members[member.index].clone()),
    };
    Some((member, image))
  }
}

impl Project {
  /// The original render shared by a selection and its source.
  pub fn frame_sequence(&self, id: &Id) -> Option<(&str, &FrameSequence)> {
    let source = match &self.get(id).ok()?.object {
      Object::Clip(clip) => &clip.source,
      _ => id,
    };
    let Object::Media(Media {
      path,
      media: MediaKind::Frames(frames),
      ..
    }) = &self.get(source).ok()?.object
    else {
      return None;
    };
    Some((path, frames))
  }

  /// Resolve a render or one of its saved selections using local input time.
  pub fn render_member(&self, id: &Id, at: Time) -> Result<FrameMember, Error> {
    let clock = match &self.get(id)?.object {
      Object::Clip(c) => {
        if at >= c.span.duration {
          return Err(invalid(id, "time outside the selection"));
        }
        c.span.start.sample_plus(at)?
      }
      _ => at,
    };
    let (path, frames) = self
      .frame_sequence(id)
      .ok_or_else(|| invalid(id, "expected a numbered render or a clip of one"))?;
    frames
      .locate(path, clock)
      .ok_or_else(|| invalid(id, "time outside the render"))
  }
}
