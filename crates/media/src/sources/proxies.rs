//! Choose a verified input for this exact camera-original sample.
//! A proxy failure may only fall back to normal original resolution.
use super::*;
use crate::{FrameTimes, PreviewInputs, ProxyFile, ProxyFiles, ReaderCost};
use review_core::Time;

#[derive(Default)]
pub(crate) struct LocalPreviews {
  pub files: ProxyFiles,
  pub counts: PreviewInputs,
  pub timing: Option<FrameTimes>,
  pub(super) verified: BTreeMap<PathBuf, (Stamp, review_core::SourceIdentity)>,
  pub(super) broken: BTreeMap<PathBuf, Stamp>,
}

impl Sources {
  pub(crate) fn use_proxies(&mut self, files: ProxyFiles) {
    self.proxies = LocalPreviews {
      files,
      ..Default::default()
    };
    self.videos.clear();
    self.prepared.clear();
    self.last_video = None;
  }

  fn preview_input(
    &mut self,
    gpu: &Gpu,
    file: &ProxyFile,
    path: &Path,
    stamp: Stamp,
    at: Time,
    stats: &mut Option<ReaderCost>,
  ) -> Result<Input> {
    let index = &file.index;
    ensure!(
      self.proxies.broken.get(&file.path) != Some(&stamp),
      "unavailable preview"
    );
    if !self
      .proxies
      .verified
      .get(path)
      .is_some_and(|(saved, identity)| *saved == stamp && *identity == index.source)
    {
      check(path, stamp, &index.source, false)?;
      self
        .proxies
        .verified
        .insert(path.to_path_buf(), (stamp, index.source.clone()));
    }
    let (slot, timing) = index.sample(at).context("no preview sample")?;
    let metadata = file.path.symlink_metadata()?;
    ensure!(metadata.is_file(), "expected ordinary preview movie");
    let media = index.movie_media()?;
    let cursor = crate::reader::timed(stats.as_mut().map(|s| &mut s.cursor_us), || {
      self.video(&file.path, Stamp::from(metadata), &media, slot)
    })?;
    ensure!(
      cursor.kind()? == media.media,
      "inconsistent preview duration"
    );
    let result = cursor.measured_frame(gpu, slot, stats)?;
    ensure!(
      cursor.selected_time() == Some(slot),
      "preview sample missing"
    );
    self.proxies.timing = Some(timing);
    Ok(result)
  }

  pub(super) fn recorded_input(
    &mut self,
    gpu: &Gpu,
    sample: &Sample,
    path: &Path,
    stamp: Stamp,
    media: &Media,
    stats: &mut Option<ReaderCost>,
  ) -> Result<Input> {
    if let Some(file) = self
      .proxies
      .files
      .find(&sample.media, media, sample.at)
      .cloned()
    {
      match self.preview_input(gpu, &file, path, stamp, sample.at, stats) {
        Ok(input) => {
          self.proxies.counts.proxies += 1;
          return Ok(input);
        }
        Err(_) => {
          // Retry on a new cache generation or directory map. Never
          // repeatedly open a damaged movie on every frame of a layer.
          self.proxies.broken.insert(file.path, stamp);
          self.proxies.counts.fallbacks += 1;
        }
      }
    }
    self.proxies.counts.originals += 1;
    crate::reader::timed(stats.as_mut().map(|s| &mut s.cursor_us), || {
      self.video(path, stamp, media, sample.at)
    })
    .and_then(|v| v.measured_frame(gpu, sample.at, stats))
  }
}
