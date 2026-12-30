//! A separate media worker may prime incoming readers for the next cut.
//! No texture or device crosses that boundary. The normal path rechecks
//! the input before permitting the prepared cursor to serve a frame.
use super::{Cached, MediaRoot, Sources, Stamp, verify};
use crate::Video;
use anyhow::{Result, ensure};
use review_core::{Media, MediaKind, Time};
use review_storage::Member;
use std::time::Instant;

/// Cost outside the render worker. Excludes AVFoundation's private buffers.
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct Preparation {
  pub offered: u32,
  pub adopted: u32,
  pub advanced: u32,
  pub elapsed_us: u64,
  pub ready_us: u64,
  pub video_bytes: u64,
}

pub struct PreparedVideo {
  path: Member,
  item: Cached<Video>,
  at: Time,
  may_advance: bool,
  original: Option<(Member, Stamp, review_core::SourceIdentity)>,
  measured: Option<(Instant, u64)>,
}

// SAFETY: This is a one-owner transfer of the retained RVSource after its
// synchronous reader calls have returned. It contains no thread-bound UI
// or GPU objects. All native calls, including release, have their own
// autorelease pool. No other thread retains an access path to the reader.
// Only immutable retained pixel buffers accompany it. The wrapper exposes
// no shared reader access and the general native handle remains non-Send.
unsafe impl Send for PreparedVideo {}

impl PreparedVideo {
  /// Keep prospective readers separate from the active decoder cache.
  pub const LIMIT: usize = 2;
  pub const SAMPLE_BUDGET: u64 = 80 * 1024 * 1024;

  fn supported(size: review_core::Size) -> bool {
    u64::from(size.width) * u64::from(size.height) <= 4096 * 2160
  }

  /// Reserve two padded BGRA buffers before starting a read. Check
  /// the actual plane sizes again when the reader changes hands.
  pub fn fits(size: review_core::Size, remaining: u64) -> bool {
    let row = (u64::from(size.width) * 4).next_multiple_of(128);
    let height = u64::from(size.height).next_multiple_of(32);
    Self::supported(size) && row.saturating_mul(height).saturating_mul(2) <= remaining
  }

  /// The playhead skipped the entry sample. Offer the reader for a
  /// bounded forward decode only. The caller still requests the precise
  /// input time and the ordinary selector owns the returned image.
  pub fn after_skipped_entry(mut self) -> Self {
    self.may_advance = true;
    self
  }

  pub fn retained_bytes(&self) -> u64 {
    self.item.source.retained_bytes()
  }
}

impl MediaRoot {
  /// Speculative reads are optional. Failures here leave the normal
  /// synchronous error path in charge when the input actually appears.
  pub fn prepare_video(&self, media: &Media, at: Time, measure: bool) -> Result<PreparedVideo> {
    self.prepare_video_while(media, at, measure, || true)
  }

  pub fn prepare_video_while(
    &self,
    media: &Media,
    at: Time,
    measure: bool,
    current: impl Fn() -> bool,
  ) -> Result<PreparedVideo> {
    ensure!(current(), "cut superseded");
    let start = measure.then(Instant::now);
    let (path, stamp) = self
      .select(media.folder.as_ref())
      .resolve_stamped(&media.path)?;
    Self::prepare_path(path, stamp, media, at, start, current)
  }

  /// A local movie reader is primed at a private ordinal. The viewer
  /// checks the original stat and movie identity before adoption, just
  /// as it does when opening both on demand.
  pub fn prepare_proxy(
    &self,
    media: &Media,
    file: &crate::ProxyFile,
    at: Time,
    measure: bool,
  ) -> Result<PreparedVideo> {
    self.prepare_proxy_while(media, file, at, measure, || true)
  }

  pub fn prepare_proxy_while(
    &self,
    media: &Media,
    file: &crate::ProxyFile,
    at: Time,
    measure: bool,
    current: impl Fn() -> bool,
  ) -> Result<PreparedVideo> {
    ensure!(current(), "cut superseded");
    let start = measure.then(Instant::now);
    let (original, stamp) = self
      .select(media.folder.as_ref())
      .resolve_stamped(&media.path)?;
    crate::identity::check_while(&original, stamp, &file.index.source, false, &current)?;
    let (slot, _) = file
      .index
      .sample(at)
      .ok_or_else(|| anyhow::anyhow!("uncovered preview time"))?;
    ensure!(
      file.path.symlink_metadata()?.is_file(),
      "invalid preview file"
    );
    let (proxy, version) = Member::resolve(&file.path)?;
    let mut prepared = Self::prepare_path(
      proxy,
      version,
      &file.index.movie_media()?,
      slot,
      start,
      current,
    )?;
    prepared.original = Some((original, stamp, file.index.source.clone()));
    Ok(prepared)
  }

  fn prepare_path(
    path: Member,
    stamp: Stamp,
    media: &Media,
    at: Time,
    start: Option<Instant>,
    current: impl Fn() -> bool,
  ) -> Result<PreparedVideo> {
    verify(&path, stamp, media, &current)?;
    ensure!(current(), "cut superseded");
    let mut source = Video::open_member(&path, stamp)?;
    ensure!(source.kind()? == media.media, "video description changed");
    let MediaKind::Video { size, .. } = media.media else {
      anyhow::bail!("expected video")
    };
    ensure!(
      PreparedVideo::supported(size),
      "skip speculative decoding above 4K"
    );
    ensure!(current(), "cut superseded");
    source.prime(at)?;
    ensure!(current(), "cut superseded");
    ensure!(
      path.stat_blocking()? == stamp,
      "video changed while preparing it"
    );
    let measured = start.map(|t| {
      let finished = Instant::now();
      (finished, finished.duration_since(t).as_micros() as u64)
    });
    Ok(PreparedVideo {
      path,
      at,
      may_advance: false,
      original: None,
      measured,
      item: Cached {
        source,
        stamp,
        media: media.clone(),
        inserted: 0,
        used: 0,
      },
    })
  }
}

impl Sources {
  pub(crate) fn prepare_frame(&mut self, readers: impl IntoIterator<Item = PreparedVideo>) {
    self.prepared.clear();
    let mut remaining = PreparedVideo::SAMPLE_BUDGET;
    for mut reader in readers.into_iter().take(PreparedVideo::LIMIT) {
      let bytes = reader.retained_bytes();
      if bytes > remaining {
        continue;
      }
      remaining -= bytes;
      if let Some(cost) = &mut self.cost
        && let Some((when, measured)) = reader.measured
      {
        let total = cost.preparation.get_or_insert_with(Preparation::default);
        total.offered += 1;
        total.video_bytes += bytes;
        total.elapsed_us += measured;
        // Results come from one worker in completion order.
        total.ready_us = when.elapsed().as_micros() as u64;
      }
      if let Some((path, stamp, expected)) = reader.original.take() {
        self.proxies.verified.insert(path, (stamp, expected));
      }
      self.prepared.push(reader);
    }
  }

  pub(super) fn prepared_reader(
    &mut self,
    path: &Member,
    stamp: Stamp,
    media: &Media,
    at: Time,
  ) -> Option<Cached<Video>> {
    // Prefer an exact match even if another occurrence of the same
    // recording was offered first. Never rewind or search within a
    // prepared reader here. A distant jump uses normal resolution.
    let index = self
      .prepared
      .iter()
      .enumerate()
      .filter(|(_, p)| &p.path == path && p.item.matches(media, stamp))
      .filter(|(_, p)| {
        p.at == at
          || (p.may_advance
            && p.at < at
            && at
              .sample_since(p.at)
              .is_ok_and(|dt| dt <= Time::millis(125))
            && p.item.source.can_continue(at))
      })
      .max_by_key(|(_, p)| p.at)?
      .0;
    let reader = self.prepared.swap_remove(index);
    if reader.measured.is_some()
      && let Some(metrics) = self.cost.as_mut().and_then(|c| c.preparation.as_mut())
    {
      metrics.adopted += 1;
      metrics.advanced += u32::from(at != reader.at);
    }
    Some(reader.item)
  }
}
