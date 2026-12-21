//! A local preview movie contains one independently addressable video
//! frame per original sample. Its storage clock never enters the edit.
use crate::{
  Display, FrameTimes, MediaRoot, Video, file_identity, identity::Stamp, preview_size,
  writer::Writer,
};
use anyhow::{Context, Result, ensure};
use review_core::{Id, MediaKind, Object, Project, SampleWindow, Size, SourceIdentity, Time};
use review_render::Renderer;
use serde::{Deserialize, Serialize};
use std::{
  path::{Path, PathBuf},
  sync::Arc,
};

pub const PROXY_EDGE: u32 = 960;
pub(crate) const STORAGE_RATE: u32 = 30;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProxyIndex {
  pub media: Id,
  pub source: SourceIdentity,
  pub original: MediaKind,
  pub window: SampleWindow,
  pub movie: SourceIdentity,
  pub size: Size,
  pub pts: Arc<[Time]>,
  pub previous: Option<Time>,
  pub next: Option<Time>,
  pub cadence: Option<Time>,
}

#[derive(Clone, Debug)]
pub struct ProxyFile {
  pub path: PathBuf,
  pub index: Arc<ProxyIndex>,
}

impl ProxyIndex {
  pub fn matches(&self, media: &review_core::Media) -> bool {
    self.original == media.media
      && media.identity.as_ref().is_none_or(|v| {
        v.bytes == self.source.bytes && v.sample_sha256 == self.source.sample_sha256
      })
  }

  pub fn validate(&self) -> Result<()> {
    let MediaKind::Video { duration, size, .. } = self.original else {
      anyhow::bail!("expected a recording")
    };
    ensure!(
      self.source.valid() && self.movie.valid(),
      "invalid preview identity"
    );
    ensure!(
      self.size == preview_size(size, PROXY_EDGE),
      "preview dimensions changed"
    );
    let w = self.window;
    ensure!(
      w.contains(w.start) && w.end <= duration && !w.contains(duration),
      "invalid preview range"
    );
    let first = self.pts.first().context("empty preview movie")?;
    let last = self.pts.last().unwrap();
    ensure!(
      *first <= w.start
        && self.pts.windows(2).all(|p| p[0] < p[1])
        && self.pts.get(1).is_none_or(|p| *p > w.start)
        && (*last == *first || w.contains(*last))
        && self.previous.is_none_or(|t| t < *first)
        && self
          .next
          .is_none_or(|t| t > *last && t >= w.end && !w.contains(t))
        && self
          .cadence
          .is_none_or(|t| (1. / 240.0..=1.).contains(&t.as_seconds())),
      "invalid preview sample table"
    );
    Ok(())
  }

  pub fn sample(&self, at: Time) -> Option<(Time, FrameTimes)> {
    if !self.window.contains(at) {
      return None;
    }
    let i = self.pts.partition_point(|p| *p <= at).checked_sub(1)?;
    Some((
      Time::new(i as u64, STORAGE_RATE).ok()?,
      FrameTimes {
        current: self.pts[i],
        previous: i.checked_sub(1).map(|n| self.pts[n]).or(self.previous),
        next: self.pts.get(i + 1).copied().or(self.next),
        cadence: self.cadence,
      },
    ))
  }

  pub(crate) fn movie_media(&self) -> Result<review_core::Media> {
    Ok(review_core::Media {
      folder: None,
      path: self.movie.sample_sha256.clone(),
      identity: Some(self.movie.clone()),
      media: self.encoded_kind()?,
    })
  }

  pub(crate) fn encoded_kind(&self) -> Result<MediaKind> {
    Ok(MediaKind::Video {
      size: self.size,
      duration: Time::new(self.pts.len() as u64, STORAGE_RATE)?,
      has_audio: false,
    })
  }
}

/// One worker can prepare multiple windows with one device. Always
/// render the original input, never another proxy or a baked shot.
pub struct ProxyEncoder {
  renderer: Renderer,
  display: Display,
}

impl ProxyEncoder {
  pub fn new() -> Result<Self> {
    let renderer = Renderer::new()?;
    Ok(Self {
      display: Display::new(renderer.gpu())?,
      renderer,
    })
  }

  /// The caller owns an unpublished destination in a private staging
  /// directory. The progress callback can interrupt between samples.
  pub fn encode(
    &mut self,
    root: &MediaRoot,
    project: &Project,
    id: &Id,
    window: SampleWindow,
    destination: &Path,
    mut progress: impl FnMut(Time, u64) -> Result<()>,
  ) -> Result<ProxyIndex> {
    let Object::Media(media) = &project.get(id)?.object else {
      anyhow::bail!("expected video media")
    };
    let MediaKind::Video { size, duration, .. } = media.media else {
      anyhow::bail!("expected a recording")
    };
    ensure!(
      window.contains(window.start) && window.end <= duration && !window.contains(duration),
      "invalid selection range"
    );
    progress(window.start, 0)?;
    let directory = root.select(media.folder.as_ref());
    let source_path = directory.resolve(&media.path)?;
    let stamp = Stamp::from(source_path.metadata()?);
    let source = file_identity(&source_path, false)?;
    if let Some(expected) = &media.identity {
      ensure!(
        expected.bytes == source.bytes && expected.sample_sha256 == source.sample_sha256,
        "recording changed"
      );
    }
    let mut reader = Video::open(&source_path)?;
    ensure!(reader.kind()? == media.media, "recording format changed");
    ensure!(
      reader.proxy_eligible(),
      "preview copies require opaque progressive 8-bit SDR H.264 or HEVC"
    );
    let size = preview_size(size, PROXY_EDGE);
    let mut writer = Writer::proxy(destination, size, Time::new(1, STORAGE_RATE)?)?;
    let mut at = window.start;
    let mut pts = vec![];
    let mut previous = None;
    let mut cadence = None;
    let next = loop {
      let count = pts.len() as u64;
      progress(at, count)?;
      writer.next(true, false, false)?;
      let picture = project.source_picture(id, at)?;
      let frame = self
        .renderer
        .render(&picture, size, &mut |gpu, _| reader.frame(gpu, at))?;
      let current = reader
        .selected_time()
        .context("missing selected presentation time")?;
      ensure!(
        pts.last().is_none_or(|last| *last < current) && current <= at,
        "non-increasing sample clock"
      );
      if count == 0
        && let Some(times) = reader.frame_times()
      {
        previous = times.previous;
        cadence = times.cadence;
      }
      let buffer = self.display.movie(self.renderer.gpu(), &frame)?;
      writer.frame(&buffer, Time::new(count, STORAGE_RATE)?)?;
      pts.push(current);
      let next = reader.next_sample_time()?;
      let Some(t) = next.filter(|t| window.contains(*t)) else {
        break next;
      };
      at = t;
    };
    let count = pts.len() as u64;
    progress(window.end, count)?;
    writer.finish_proxy(Time::new(count, STORAGE_RATE)?)?;
    ensure!(
      directory.resolve(&media.path)? == source_path
        && Stamp::from(source_path.metadata()?) == stamp,
      "recording changed while preparing a preview"
    );
    let index = ProxyIndex {
      media: id.clone(),
      source,
      original: media.media.clone(),
      window,
      movie: file_identity(destination, false)?,
      size,
      pts: pts.into(),
      previous,
      next,
      cadence,
    };
    index.validate()?;
    let mut check = Video::open(destination)?;
    ensure!(
      check.kind()? == index.encoded_kind()?,
      "preview movie timing or dimensions changed"
    );
    let last = Time::new(count - 1, STORAGE_RATE)?;
    check.prime(last)?;
    ensure!(
      check.selected_time() == Some(last),
      "missing final preview sample"
    );
    Ok(index)
  }
}

/// Only the interactive renderer receives a pool. A new engine, including
/// the delivery engine, always starts with originals.
#[derive(Clone, Default, Debug)]
pub struct ProxyFiles(Arc<std::collections::BTreeMap<Id, Vec<ProxyFile>>>);

impl ProxyFiles {
  pub fn new(files: impl IntoIterator<Item = ProxyFile>) -> Result<Self> {
    let mut all = std::collections::BTreeMap::<Id, Vec<ProxyFile>>::new();
    for file in files {
      file.index.validate()?;
      all.entry(file.index.media.clone()).or_default().push(file);
    }
    for group in all.values_mut() {
      group.sort_by_key(|file| file.index.window);
    }
    Ok(Self(Arc::new(all)))
  }
  pub fn is_empty(&self) -> bool {
    self.0.is_empty()
  }

  pub fn windows<'a>(
    &'a self,
    id: &Id,
    media: &'a review_core::Media,
  ) -> impl Iterator<Item = SampleWindow> + 'a {
    self
      .0
      .get(id)
      .into_iter()
      .flatten()
      .filter(|f| f.index.matches(media))
      .map(|f| f.index.window)
  }

  pub fn find(&self, id: &Id, media: &review_core::Media, at: Time) -> Option<&ProxyFile> {
    let candidates = self.0.get(id)?;
    let n = candidates.partition_point(|item| item.index.window.start <= at);
    candidates[..n].iter().rev().find(|item| {
      let index = &item.index;
      index.window.contains(at) && index.matches(media)
    })
  }
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct PreviewInputs {
  pub originals: u32,
  pub proxies: u32,
  pub fallbacks: u32,
}
