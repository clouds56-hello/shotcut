use crate::{
  Video,
  identity::{Stamp, check},
};
use anyhow::{Context, Result, bail, ensure};
use review_core::{Id, Media, MediaKind, Object, Project, Sample, Size, Title};
use review_render::{Gpu, Input};
use std::{
  collections::{BTreeMap, VecDeque},
  path::{Path, PathBuf},
};

mod images;
mod prepare;
mod proxies;
mod reads;
mod replay;
pub use prepare::{Preparation, PreparedVideo};

/// The requested time and selected PTS on the original recording clock.
/// A multi-input render has no single source timestamp.
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct VideoSample {
  pub requested: review_core::Time,
  pub selected: review_core::Time,
}

/// Timing fields cover synchronous work only. A speculative read is
/// reported separately. Device totals are wider in scope.
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct SourceCost {
  pub inputs: u32,
  pub video_inputs: u32,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub video_sample: Option<VideoSample>,
  pub proxy_inputs: u32,
  pub proxy_fallbacks: u32,
  pub planar_inputs: u32,
  pub reused_inputs: u32,
  pub projection_bytes: u64,
  pub cold_cursors: u32,
  pub opened: u32,
  /// New cursors that share an existing asset and track.
  pub shared_tracks: u32,
  pub source_us: u64,
  pub video_us: u64,
  pub reader: crate::ReaderCost,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub preparation: Option<Preparation>,
  pub cursors: usize,
  pub video_bytes: u64,
  pub image_bytes: u64,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub frames: Option<crate::FrameCost>,
  /// The native Metal estimate or live wgpu allocator usage on Windows.
  #[cfg_attr(target_os = "macos", serde(rename = "metal_bytes"))]
  pub gpu_bytes: Option<u64>,
}

mod labels;

/// A failed read can be surfaced in a different document from the live
/// edit. Carry the portable locator rather than recovering it from text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingOriginal {
  pub folder: Id,
  pub path: String,
}

impl std::fmt::Display for MissingOriginal {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    write!(f, "missing media '{}/{}'", self.folder, self.path)
  }
}

/// A local root is separate from the authored file. Resolve symlinks and
/// reject paths that escape that root before contacting a decoder.
#[derive(Clone)]
pub struct MediaRoot {
  primary: PathBuf,
  folders: std::sync::Arc<BTreeMap<Id, PathBuf>>,
  labels: std::sync::Arc<BTreeMap<Id, String>>,
  selected: Option<Id>,
}

impl MediaRoot {
  pub fn new(root: impl AsRef<Path>) -> Result<Self> {
    let root = crate::location::folder(root.as_ref())?.canonicalize()?;
    Self::resolved(root)
  }

  fn resolved(root: PathBuf) -> Result<Self> {
    ensure!(root.is_dir(), "media root must be a directory");
    Ok(Self {
      primary: root,
      folders: Default::default(),
      labels: Default::default(),
      selected: None,
    })
  }

  /// A saved location can be temporarily unmounted. Preserve its identity
  /// and let the other attached cards continue to supply their sources.
  pub fn configured(root: impl AsRef<Path>) -> Result<Self> {
    let path = crate::location::folder(root.as_ref())?;
    match path.canonicalize() {
      Ok(dir) => Self::resolved(dir),
      Err(e) if crate::location::missing(&e) => Ok(Self {
        primary: std::path::absolute(path)?,
        folders: Default::default(),
        labels: Default::default(),
        selected: None,
      }),
      Err(e) => Err(e.into()),
    }
  }

  pub fn primary(&self) -> &Path {
    &self.primary
  }

  pub fn folder_label(&self, folder: &Id) -> Option<&str> {
    self.labels.get(folder).map(String::as_str)
  }

  /// Local paths are host configuration. An unresolved folder ID must never
  /// fall back to another card containing a file with the same name.
  pub fn with_folders(mut self, folders: BTreeMap<Id, PathBuf>) -> Self {
    self.labels = std::sync::Arc::new(labels::labels(&self.primary, &folders));
    self.folders = std::sync::Arc::new(folders);
    self
  }

  pub fn folder_id(&self) -> Option<&Id> {
    self.selected.as_ref()
  }

  pub fn select(&self, folder: Option<&Id>) -> Self {
    Self {
      selected: folder.cloned(),
      ..self.clone()
    }
  }

  fn directory(&self) -> Result<&Path> {
    match &self.selected {
      Some(id) => self.folders.get(id).map(PathBuf::as_path).ok_or_else(|| {
        std::io::Error::new(
          std::io::ErrorKind::NotFound,
          format!("folder '{id}' is disconnected"),
        )
        .into()
      }),
      None => Ok(&self.primary),
    }
  }

  pub fn resolve(&self, path: &str) -> Result<PathBuf> {
    self.resolve_stamped(path).map(|(file, _)| file)
  }

  pub(crate) fn resolve_stamped(&self, path: &str) -> Result<(PathBuf, Stamp)> {
    self.resolve_path(path).map_err(|err| {
      if let Some(folder) = &self.selected
        && err
          .downcast_ref::<std::io::Error>()
          .is_some_and(crate::location::missing)
      {
        err.context(MissingOriginal {
          folder: folder.clone(),
          path: path.to_owned(),
        })
      } else {
        err
      }
    })
  }

  fn resolve_path(&self, path: &str) -> Result<(PathBuf, Stamp)> {
    ensure!(
      !path.chars().any(char::is_control)
        && !path.contains([':', '\\'])
        && path.split('/').all(|s| !matches!(s, "" | "." | "..")),
      "expected a relative media path"
    );
    let dir = self.directory()?;
    let (file, stamp) =
      Stamp::resolve(&dir.join(path)).with_context(|| format!("missing media '{path}'"))?;
    ensure!(
      file.starts_with(dir),
      "expected a file inside the media root"
    );
    Ok((file, stamp))
  }

  pub fn inspect(&self, path: &str) -> Result<MediaKind> {
    let (file, stamp) = self.resolve_stamped(path)?;
    if crate::is_cube_path(Path::new(path)) {
      let table = crate::cube::Cube::open(&file, stamp)?;
      return Ok(MediaKind::Lut3d { cube: table.info });
    }
    if let Ok((width, height)) = image::image_dimensions(&file) {
      return Ok(MediaKind::Image {
        size: Size { width, height },
      });
    }
    Video::open(&file)?.kind()
  }

  pub fn scan(&self) -> Result<Vec<String>> {
    self.scan_while(|| true)
  }

  pub(crate) fn scan_while(&self, current: impl Fn() -> bool) -> Result<Vec<String>> {
    let root = self.directory()?;
    ensure!(
      root.canonicalize()? == root,
      "folder location changed. Reconnect it first"
    );
    let mut pending = vec![root.to_path_buf()];
    let mut paths = vec![];
    while let Some(dir) = pending.pop() {
      for entry in std::fs::read_dir(dir)? {
        ensure!(current(), "media scan cancelled");
        let entry = entry?;
        if entry.file_name().as_encoded_bytes().first() == Some(&b'.') {
          continue;
        }
        let kind = entry.file_type()?;
        #[cfg(windows)]
        {
          use std::os::windows::fs::MetadataExt;
          use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
          // Directory junctions can be ordinary directories to FileType.
          if entry.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            continue;
          }
        }
        if kind.is_dir() {
          pending.push(entry.path());
          continue;
        }
        if !kind.is_file() {
          continue;
        }
        let path = entry.path();
        let Some(s) = path.strip_prefix(root)?.to_str() else {
          continue;
        };
        if supported_file(&path) {
          paths.push(s.replace(std::path::MAIN_SEPARATOR, "/"));
          ensure!(paths.len() <= 100_000, "select a smaller media root");
        }
      }
    }
    paths.sort();
    Ok(paths)
  }
}

/// Shared by the native picker and recursive discovery.
pub fn supported_file(path: &Path) -> bool {
  let ext = path
    .extension()
    .and_then(|e| e.to_str())
    .unwrap_or_default()
    .to_ascii_lowercase();
  matches!(
    ext.as_str(),
    "cube"
      | "mov"
      | "mp4"
      | "m4v"
      | "osv"
      | "mp3"
      | "aac"
      | "wav"
      | "aif"
      | "aiff"
      | "m4a"
      | "flac"
      | "png"
      | "jpg"
      | "jpeg"
  )
}

struct Cached<T> {
  stamp: Stamp,
  media: Media,
  // Each lookup has a unique clock tick. An insertion tick identifies
  // a live reader even when several cursors point into one file.
  inserted: u64,
  used: u64,
  source: T,
}

impl<T> Cached<T> {
  fn matches(&self, media: &Media, stamp: Stamp) -> bool {
    self.stamp == stamp && &self.media == media
  }
}

fn verify(path: &Path, stamp: Stamp, media: &Media) -> Result<()> {
  if let Some(reference) = &media.identity {
    check(
      path,
      stamp,
      reference,
      matches!(media.media, MediaKind::Lut3d { .. })
        || (matches!(media.media, MediaKind::Image { .. }) && reference.sha256.is_some()),
    )
    .with_context(|| format!("mismatched media '{}'", media.path))?;
  }
  Ok(())
}

const VIDEO_LIMIT: usize = 4;

/// Per-worker caches. Revisions can resolve the same ID to different files.
/// Different times in the same file can also need independent video cursors.
pub struct Sources {
  root: MediaRoot,
  readers: reads::Workers,
  images: BTreeMap<PathBuf, Cached<images::Texture>>,
  /// A/B can show two wordings under one ID. Index the small cache by
  /// recency and compare complete text and style before reusing a texture.
  titles: BTreeMap<u64, (Title, Input)>,
  videos: VecDeque<Cached<Video>>,
  window: replay::Window,
  /// Use counters for the last complete monitor sample. Between
  /// monitor draws, only thumbnails and file previews use this pool.
  monitor: Option<(u64, u64)>,
  prepared: Vec<PreparedVideo>,
  pub(crate) cost: Option<SourceCost>,
  last_video: Option<(Id, review_core::Time)>,
  render_timing: Option<(Id, crate::FrameTimes)>,
  pub(crate) proxies: proxies::LocalPreviews,
  clock: u64,
}

impl Sources {
  pub fn new(root: MediaRoot) -> Self {
    Self {
      root,
      readers: Default::default(),
      images: BTreeMap::new(),
      titles: BTreeMap::new(),
      videos: VecDeque::new(),
      window: Default::default(),
      monitor: None,
      prepared: Vec::new(),
      cost: None,
      last_video: None,
      render_timing: None,
      proxies: Default::default(),
      clock: 0,
    }
  }

  pub(crate) fn update_root(&mut self, root: MediaRoot) {
    let same = |m: &Media| {
      let old = self.root.select(m.folder.as_ref());
      let new = root.select(m.folder.as_ref());
      old.directory().ok() == new.directory().ok()
    };
    self.images.retain(|_, entry| same(&entry.media));
    self.videos.retain(|entry| same(&entry.media));
    self.window = Default::default();
    self.last_video = None;
    self.render_timing = None;
    self.prepared.clear();
    self.proxies = proxies::LocalPreviews {
      files: self.proxies.files.clone(),
      ..Default::default()
    };
    self.root = root;
  }

  // Check on both sides of synchronous decoder work. A blocked call must
  // return on this worker, but an expired draw can release its textures
  // without submitting the rest of a composite.
  pub(crate) fn inputs<'a>(
    &'a mut self,
    project: &'a Project,
    samples: &[&Sample],
    current: &'a dyn Fn() -> bool,
  ) -> impl FnMut(&Gpu, &Sample) -> Result<Input> + 'a {
    let mut reads = self.start_reads(project, samples, current);
    move |gpu, sample| {
      ensure!(current(), "render superseded");
      let input = self.measured_input(project, gpu, sample, &mut reads)?;
      ensure!(current(), "render superseded");
      Ok(input)
    }
  }

  pub fn input(&mut self, project: &Project, gpu: &Gpu, sample: &Sample) -> Result<Input> {
    self.measured_input(project, gpu, sample, &mut reads::Reads::new(&|| true))
  }

  fn measured_input(
    &mut self,
    project: &Project,
    gpu: &Gpu,
    sample: &Sample,
    reads: &mut reads::Reads<'_>,
  ) -> Result<Input> {
    if self.cost.is_none() {
      return self.resolve_input(project, gpu, sample, reads);
    }
    let start = std::time::Instant::now();
    let result = self.resolve_input(project, gpu, sample, reads);
    if let Some(cost) = &mut self.cost {
      cost.inputs += 1;
      cost.source_us += start.elapsed().as_micros() as u64;
    }
    result
  }

  pub(crate) fn begin_monitor(&mut self) -> u64 {
    // While drawing, protect the first use from other offsets in the
    // same composite. At the end, freeze the range for auxiliary work.
    self.monitor = Some((self.clock, u64::MAX));
    self.clock
  }

  pub(crate) fn end_monitor(&mut self, marker: u64) {
    self.prepared.clear();
    self.monitor = Some((marker, self.clock));
    self.window.finish(marker);
  }

  pub(crate) fn marker(&self) -> u64 {
    self.clock
  }
  pub(crate) fn retire_unused(&mut self, marker: u64) {
    self
      .videos
      .retain(|reader| reader.used > marker || self.window.needs(reader.inserted));
    self.finish_slot();
    if self.videos.is_empty() {
      self.last_video = None;
    }
  }

  pub(crate) fn finish_cost(&mut self, gpu: &Gpu) -> Option<SourceCost> {
    let mut cost = self.cost.take()?;
    cost.cursors = self.videos.len();
    cost.projection_bytes = self.window.bytes;
    cost.video_bytes = self.videos.iter().map(|v| v.source.retained_bytes()).sum();
    cost.image_bytes = self.image_bytes();
    self.frame_storage(&mut cost.frames);
    cost.gpu_bytes = crate::surface::device_bytes(gpu);
    Some(cost)
  }

  fn resolve_input(
    &mut self,
    project: &Project,
    gpu: &Gpu,
    sample: &Sample,
    reads: &mut reads::Reads<'_>,
  ) -> Result<Input> {
    self.clock += 1;
    self.last_video = None;
    self.proxies.timing = None;
    self.render_timing = None;
    let media = match &project.get(&sample.media)?.object {
      Object::Title(title) => return self.title(gpu, &sample.media, title),
      Object::Media(media) => media,
      _ => bail!("expected a media source or title"),
    };
    let frame;
    let media = if let MediaKind::Frames(frames) = &media.media {
      let (member, still) = media
        .frame_member(sample.at)
        .context("time outside the PNG render")?;
      let step = frames.frame_duration;
      self.render_timing = Some((
        sample.media.clone(),
        crate::FrameTimes {
          current: member.at,
          previous: member
            .index
            .checked_sub(1)
            .and_then(|n| step.times(n as u64).ok()),
          next: (member.index + 1 < frames.members.len())
            .then(|| step.times((member.index + 1) as u64))
            .transpose()?,
          cadence: Some(step),
        },
      ));
      frame = still;
      &frame
    } else {
      media
    };
    let (path, stamp) = self
      .root
      .select(media.folder.as_ref())
      .resolve_stamped(&media.path)?;
    match media.media {
      MediaKind::Image { .. } | MediaKind::Lut3d { .. } => {
        self.texture(gpu, media, path, stamp, reads)
      }
      MediaKind::Video { .. } | MediaKind::Panorama { .. } => {
        let start = self.cost.as_ref().map(|_| std::time::Instant::now());
        let mut stats = self.cost.map(|c| c.reader);
        let before = self.proxies.counts;
        let result = self.recorded_input(gpu, sample, &path, stamp, media, &mut stats);
        if let (Some(start), Some(cost), Some(reader)) = (start, &mut self.cost, stats) {
          cost.reader = reader;
          cost.video_inputs += 1;
          cost.video_sample = if cost.video_inputs == 1 {
            result.as_ref().ok().map(|(_, selected)| VideoSample {
              requested: sample.at,
              selected: *selected,
            })
          } else {
            None
          };
          cost.proxy_inputs += self.proxies.counts.proxies - before.proxies;
          cost.proxy_fallbacks += self.proxies.counts.fallbacks - before.fallbacks;
          cost.planar_inputs +=
            u32::from(result.as_ref().is_ok_and(|(input, _)| input.is_planar()));
          cost.video_us += start.elapsed().as_micros() as u64;
        }
        let (input, selected) = result?;
        self.last_video = Some((sample.media.clone(), selected));
        Ok(input)
      }
      MediaKind::Audio { .. } => bail!("an audio asset has no picture"),
      MediaKind::Frames(_) => unreachable!("numbered render resolved as a still"),
    }
  }

  // Keep the nearest usable cursor for each advancing stream. If all are
  // far away, recycle the coldest slot. The limit applies across the entire
  // worker, including thumbnails, comparisons and repeated uses in a shot.
  pub(crate) fn can_continue_video(&self, media: &Media, at: review_core::Time) -> bool {
    self
      .videos
      .iter()
      .any(|c| &c.media == media && c.source.can_continue(at))
  }

  fn video(
    &mut self,
    path: &Path,
    stamp: Stamp,
    media: &Media,
    at: review_core::Time,
  ) -> Result<&mut Cached<Video>> {
    let monitor = self.monitor;
    let protected = |item: &Cached<Video>| {
      monitor.is_some_and(|(before, after)| item.used > before && item.used <= after)
    };
    // A repeated layer or thumbnail can borrow a known sample without
    // moving the cursor. Other times need another slot until the shared
    // pool fills, then recycle the oldest unreserved reader first.
    let nearest = self
      .videos
      .iter()
      .enumerate()
      .filter(|(_, item)| {
        item.matches(media, stamp)
          && item.source.can_continue(at)
          && (!protected(item) || item.source.selected_contains(at))
      })
      .max_by_key(|(_, item)| item.source.selected_time())
      .map(|(i, _)| i);
    let retire = (nearest.is_none() && self.videos.len() == VIDEO_LIMIT)
      .then(|| self.videos.iter().position(|v| !protected(v)).unwrap_or(0));
    let borrowed = nearest.is_some_and(|i| protected(&self.videos[i]));
    let old = if let Some(i) = nearest {
      self.videos.remove(i)
    } else if let Some(mut ready) = self.prepared_reader(path, stamp, media, at) {
      ready.inserted = self.clock;
      if let Some(i) = retire {
        self.videos.remove(i);
      }
      Some(ready)
    } else {
      if let Some(cost) = &mut self.cost {
        cost.cold_cursors += 1;
      }
      retire
        .and_then(|i| self.videos.remove(i))
        .filter(|c| c.matches(media, stamp))
    };
    let mut item = match old {
      Some(item) => item,
      None => {
        if let Some(cost) = &mut self.cost {
          cost.opened += 1;
        }
        // Keep the same replacement order, including two independent
        // trims of one original. Only share a validated track on this
        // worker, never an active reader or its decoded buffers.
        let matching = self.videos.iter().rev().find(|c| c.matches(media, stamp));
        let source = if let Some(sibling) = matching.and_then(|v| v.source.sibling()) {
          if let Some(cost) = &mut self.cost {
            cost.shared_tracks += 1;
          }
          sibling
        } else {
          if matching.is_none() {
            verify(path, stamp, media)?;
          }
          let video = Video::open(path)?;
          let detected = video.kind()?;
          if matches!(media.media, MediaKind::Panorama { .. })
            || matches!(detected, MediaKind::Panorama { .. })
          {
            ensure!(
              detected.same_panorama_format(&media.media),
              "panorama description changed, inspect the source again"
            );
          }
          video
        };
        Cached {
          stamp,
          media: media.clone(),
          inserted: self.clock,
          used: self.clock,
          source,
        }
      }
    };
    if !borrowed {
      item.used = self.clock;
    }
    self.videos.push_back(item);
    Ok(self.videos.back_mut().expect("selected cursor"))
  }

  pub(crate) fn frame_times(&self, id: &Id) -> Option<crate::FrameTimes> {
    if let Some((media, timing)) = &self.render_timing
      && id == media
    {
      return Some(*timing);
    }
    let (media, selected) = self.last_video.as_ref()?;
    if media != id {
      return None;
    }
    self
      .proxies
      .timing
      .or_else(|| self.videos.back()?.source.frame_times_at(*selected))
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use review_core::{Camera, Edit, Picture, Time};
  use review_render::Renderer;

  #[test]
  fn interleaved_trims_keep_distinct_cursors_and_shared_budget() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("pair.mp4");
    let status = std::process::Command::new("ffmpeg")
      .args([
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "color=red:s=128x72:r=10:d=3[a];color=blue:s=128x72:r=10:d=3[b];[a][b]concat=n=2:v=1:a=0",
        "-c:v",
        "libx264",
        "-threads",
        "2",
        "-pix_fmt",
        "yuv420p",
      ])
      .arg(&file)
      .status()?;
    ensure!(status.success(), "could not create the comparison input");
    let root = MediaRoot::new(dir.path())?;
    let id: Id = "recording".parse().unwrap();
    let p = Project::default().edit(&[Edit::Create {
      id: id.clone(),
      name: "Recording".into(),
      object: Object::Media(root.import("pair.mp4", false)?),
    }])?;
    let mut sources = Sources::new(root);
    let mut renderer = Renderer::new()?;
    for i in 0..6 {
      for offset in [3200, 0] {
        let at = Time::millis(offset + i * 100);
        let content = p.source_at(&id, at)?;
        let picture = Picture {
          shot: id.clone(),
          target: None,
          at,
          size: content.size(),
          content,
          camera: Camera::default(),
          post: vec![],
        };
        let rendered = renderer.render(&picture, picture.size, &mut |gpu, sample| {
          sources.input(&p, gpu, sample)
        })?;
        let image = renderer.capture(&rendered)?;
        let pixel = image.pixel(50, 30);
        assert!(if offset == 0 {
          pixel[0] > 220 && pixel[2] < 35
        } else {
          pixel[0] < 35 && pixel[2] > 220
        });
        assert_eq!(sources.frame_times(&id).unwrap().current, at);
      }
      assert_eq!(sources.videos.len(), 2);
      assert_eq!(
        sources.videos[0].source.selected_time(),
        Some(Time::millis(3200 + i * 100))
      );
    }
    for step in [1, 2, 4, 5, 0, 2] {
      let sample = Sample {
        media: id.clone(),
        clip: None,
        at: Time::seconds(step),
      };
      sources.input(&p, renderer.gpu(), &sample)?;
      assert!(sources.videos.len() <= VIDEO_LIMIT);
      assert_eq!(sources.frame_times(&id).unwrap().current, sample.at);
    }
    assert_eq!(sources.videos.len(), VIDEO_LIMIT);
    Ok(())
  }
}
