//! Numbered PNG renders stay at their original locations. Discovery uses
//! names only. A write checks every selected member before the transaction.
use crate::{
  MediaRoot,
  identity::{self, Stamp},
};
use anyhow::{Context, Result, ensure};
use review_core::{FrameSequence, Media, MediaKind, NumberedPng, Size, SourceIdentity, Time};
use review_storage::Member;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, io::Cursor};

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FrameRange {
  pub count: usize,
  pub frame_duration: Time,
}

/// A suggestion is restricted to contiguous files. Two cards, different
/// prefixes and gaps never merge just because their numbers overlap.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FrameRun {
  pub path: String,
  pub last: String,
  pub count: usize,
}

impl FrameRun {
  pub fn selected<'a>(paths: impl IntoIterator<Item = &'a str>) -> Option<Self> {
    let files: BTreeSet<_> = paths.into_iter().collect();
    if files.len() < 2 {
      return None;
    }
    let path = *files
      .iter()
      .min_by_key(|p| NumberedPng::parse(p).and_then(|f| f.number(0)))?;
    let first = NumberedPng::parse(path)?;
    let count = files.len();
    for i in 1..count {
      if !files.contains(first.member(i)?.as_str()) {
        return None;
      }
    }
    Some(Self {
      path: path.to_string(),
      last: first.member(count - 1)?,
      count,
    })
  }

  pub(crate) fn find<'a>(paths: impl IntoIterator<Item = &'a str>) -> Vec<Self> {
    Self::ranges(paths, 2)
  }

  pub(crate) fn ranges<'a>(paths: impl IntoIterator<Item = &'a str>, minimum: usize) -> Vec<Self> {
    let mut names = paths
      .into_iter()
      .filter_map(|s| Some((NumberedPng::parse(s)?.number(0)?, s)))
      .collect::<Vec<_>>();
    names.sort_unstable();
    let mut remaining = names.iter().map(|(_, name)| *name).collect::<BTreeSet<_>>();
    let mut groups = Vec::new();
    for (_, name) in names {
      if !remaining.remove(name) {
        continue;
      }
      let first = NumberedPng::parse(name).expect("filtered PNG");
      let mut count = 1;
      while let Some(member) = first.member(count)
        && remaining.remove(member.as_str())
      {
        count += 1;
      }
      if count >= minimum {
        groups.push(Self {
          path: name.to_owned(),
          last: first.member(count - 1).expect("checked member"),
          count,
        });
      }
    }
    groups.sort_by(|a, b| a.path.cmp(&b.path));
    groups
  }
}

// Limit one encoded frame to the equivalent of the renderer's largest
// allowed RGBA8 still. Decoding for validation visits one row at a time.
const MAX_FRAME_BYTES: u64 = 256 * 1024 * 1024;
const MAX_PIXELS: u64 = 64 * 1024 * 1024;

fn read_bytes(file: &Member, stamp: Stamp, mut current: impl FnMut() -> bool) -> Result<Vec<u8>> {
  ensure!(
    (1..=MAX_FRAME_BYTES).contains(&stamp.len),
    "expected a PNG of at most 256 MiB"
  );
  let input = file.open_blocking(stamp)?;
  let mut bytes = vec![0; stamp.len as usize];
  for (index, part) in bytes.chunks_mut(review_storage::MAX_READ).enumerate() {
    ensure!(current(), "render import cancelled");
    input.read_exact_at(part, (index * review_storage::MAX_READ) as u64)?;
  }
  input.check_blocking()?;
  ensure!(
    file.stat_blocking()? == stamp,
    "frame changed while reading"
  );
  Ok(bytes)
}

/// Numbered PNG work performed inside the source worker. Texture
/// storage is included in the shared image total.
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct FrameCost {
  pub inputs: u32,
  pub hits: u32,
  pub parallel: u32,
  pub wait_us: u64,
  pub reserved_bytes: u64,
  pub bytes_read: u64,
  pub read_us: u64,
  pub verify_us: u64,
  pub decode_us: u64,
  pub upload_us: u64,
  pub textures: u32,
  pub texture_bytes: u64,
}

impl FrameCost {
  pub(crate) fn measured<R>(
    cost: &mut Option<&mut Self>,
    work: impl FnOnce() -> R,
    record: impl FnOnce(&mut Self, u64),
  ) -> R {
    let Some(cost) = cost.as_deref_mut() else {
      return work();
    };
    let start = std::time::Instant::now();
    let result = work();
    record(cost, start.elapsed().as_micros() as u64);
    result
  }
}

/// Decode the exact bytes that matched the chosen member. Reopening the
/// original between verification and upload can mix two renders in A/B.
pub(crate) fn read_member(
  file: &Member,
  stamp: Stamp,
  media: &Media,
  mut cost: Option<&mut FrameCost>,
) -> Result<image::RgbaImage> {
  let expected = media.identity.as_ref().context("frame without identity")?;
  ensure!(
    stamp.len == expected.bytes,
    "PNG frame changed before reading"
  );
  let bytes = FrameCost::measured(
    &mut cost,
    || read_bytes(file, stamp, || true),
    |c, us| c.read_us += us,
  )?;
  let verified = FrameCost::measured(
    &mut cost,
    || identity::from_bytes(&bytes),
    |c, us| {
      c.bytes_read += bytes.len() as u64;
      c.verify_us += us;
    },
  )?;
  ensure!(*expected == verified, "PNG frame content changed");
  FrameCost::measured(
    &mut cost,
    || {
      use image::ImageDecoder;
      let MediaKind::Image { size } = media.media else {
        anyhow::bail!("expected a PNG member")
      };
      let decoder = image::codecs::png::PngDecoder::new(Cursor::new(&bytes))?;
      ensure!(
        decoder.dimensions() == (size.width, size.height) && !decoder.is_apng()?,
        "PNG frame description changed"
      );
      Ok(image::DynamicImage::from_decoder(decoder)?.into_rgba8())
    },
    |c, us| c.decode_us += us,
  )
}

fn read_image(
  file: &Member,
  stamp: Stamp,
  current: impl FnMut() -> bool,
) -> Result<(Size, SourceIdentity)> {
  let bytes = read_bytes(file, stamp, current)?;
  let mut png = png::Decoder::new(Cursor::new(bytes.as_slice())).read_info()?;
  let (width, height) = png.info().size();
  ensure!(
    u64::from(width) * u64::from(height) <= MAX_PIXELS,
    "image exceeds the still texture budget"
  );
  ensure!(
    png.info().animation_control.is_none(),
    "animated PNG is not one render frame"
  );
  while png.next_row()?.is_some() {}
  png.finish()?;
  Ok((Size { width, height }, identity::from_bytes(&bytes)?))
}

/// Only the portable failing member is exposed to a folder proposal.
#[derive(Debug)]
pub struct FrameFailure {
  pub path: String,
}

impl std::fmt::Display for FrameFailure {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    write!(f, "check PNG frame '{}'", self.path)
  }
}

impl MediaRoot {
  pub fn import_frames(&self, path: &str, range: FrameRange) -> Result<Media> {
    self.import_frames_while(path, range, |_| true)
  }

  pub fn import_frames_while(
    &self,
    path: &str,
    range: FrameRange,
    mut current: impl FnMut(usize) -> bool,
  ) -> Result<Media> {
    self
      .prepare_frames_while(path, range, &mut current)?
      .finish_while(|| current(range.count))
  }

  pub fn prepare_frames_while(
    &self,
    path: &str,
    range: FrameRange,
    mut current: impl FnMut(usize) -> bool,
  ) -> Result<crate::PendingMedia> {
    let name = NumberedPng::parse(path).context("choose a numbered PNG as the first frame")?;
    ensure!(
      range.count > 0 && name.number(range.count - 1).is_some(),
      "invalid render range"
    );
    ensure!(
      range.frame_duration > Time::ZERO,
      "frame duration must be positive"
    );
    range.frame_duration.times(range.count as u64)?;
    let mut members = vec![];
    let mut checked: Vec<(Member, Stamp)> = vec![];
    let mut size = None;
    for i in 0..range.count {
      ensure!(current(i), "render import cancelled");
      let locator = name.member(i).context("frame number overflow")?;
      let (file, stamp) = self.resolve_stamped(&locator)?;
      let (dimensions, identity) = read_image(&file, stamp, || current(i))
        .with_context(|| format!("check PNG frame '{locator}'"))?;
      ensure!(
        size.replace(dimensions).is_none_or(|s| s == dimensions),
        "PNG frame '{locator}' has different dimensions"
      );
      members.push(identity);
      checked.push((file, stamp));
    }
    let frames = FrameSequence {
      size: size.context("empty render")?,
      frame_duration: range.frame_duration,
      members: members.into(),
    };
    let identity = frames.identity().context("invalid frame identities")?;
    let source = Media {
      folder: self.folder_id().cloned(),
      path: path.into(),
      media: MediaKind::Frames(frames),
      identity: Some(identity),
    };
    Ok(crate::PendingMedia::new(self, source, checked))
  }

  pub(crate) fn verify_frames(
    &self,
    frames: &FrameSequence,
    path: &str,
    full: bool,
    current: impl Fn() -> bool,
  ) -> Result<()> {
    let name = NumberedPng::parse(path).context("expected a numbered PNG")?;
    for (i, saved) in frames.members.iter().enumerate() {
      ensure!(current(), "media scan cancelled");
      let locator = name.member(i).context("frame number overflow")?;
      let check = || -> Result<()> {
        let (file, stamp) = self.resolve_stamped(&locator)?;
        identity::check_while(&file, stamp, saved, full, &current)?;
        ensure!(
          self.resolve_stamped(&locator)? == (file, stamp),
          "frame moved while checking"
        );
        Ok(())
      };
      check().with_context(|| FrameFailure { path: locator })?;
    }
    Ok(())
  }
}
