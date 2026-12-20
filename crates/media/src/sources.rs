use crate::{
  Video,
  identity::{Stamp, check},
};
use anyhow::{Context, Result, bail, ensure};
use review_core::{Id, Media, MediaKind, Object, Project, Sample, Size};
use review_render::{Gpu, Input};
use std::{
  collections::BTreeMap,
  path::{Path, PathBuf},
};

/// A local root is separate from the authored file. Resolve symlinks and
/// reject paths that escape that root before contacting a decoder.
#[derive(Clone)]
pub struct MediaRoot(PathBuf);

impl MediaRoot {
  pub fn new(root: impl AsRef<Path>) -> Result<Self> {
    let root = root.as_ref().canonicalize()?;
    ensure!(root.is_dir(), "media root must be a directory");
    Ok(Self(root))
  }

  pub fn resolve(&self, path: &str) -> Result<PathBuf> {
    ensure!(
      !path.chars().any(char::is_control)
        && !path.contains([':', '\\'])
        && path.split('/').all(|s| !matches!(s, "" | "." | "..")),
      "expected a relative media path"
    );
    let file = self
      .0
      .join(path)
      .canonicalize()
      .with_context(|| format!("missing media '{path}'"))?;
    ensure!(
      file.starts_with(&self.0) && file.is_file(),
      "expected a file inside the media root"
    );
    Ok(file)
  }

  pub fn inspect(&self, path: &str) -> Result<MediaKind> {
    let file = self.resolve(path)?;
    if let Ok((width, height)) = image::image_dimensions(&file) {
      return Ok(MediaKind::Image {
        size: Size { width, height },
      });
    }
    Video::open(&file)?.kind()
  }

  pub fn scan(&self) -> Result<Vec<String>> {
    let mut pending = vec![self.0.clone()];
    let mut paths = vec![];
    while let Some(dir) = pending.pop() {
      for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_name().as_encoded_bytes().first() == Some(&b'.') {
          continue;
        }
        let kind = entry.file_type()?;
        if kind.is_dir() {
          pending.push(entry.path());
          continue;
        }
        if !kind.is_file() {
          continue;
        }
        let path = entry.path();
        let Some(s) = path.strip_prefix(&self.0)?.to_str() else {
          continue;
        };
        let ext = path
          .extension()
          .and_then(|e| e.to_str())
          .unwrap_or_default()
          .to_ascii_lowercase();
        if matches!(
          ext.as_str(),
          "mov"
            | "mp4"
            | "m4v"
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
        ) {
          paths.push(s.to_string());
          ensure!(paths.len() <= 100_000, "select a smaller media root");
        }
      }
    }
    paths.sort();
    Ok(paths)
  }
}

enum Source {
  Still(Input),
  Video(Video),
}

struct Cached {
  path: PathBuf,
  stamp: Stamp,
  media: Media,
  used: u64,
  source: Source,
}

/// Source ownership is per render worker. Reopening a changed asset never
/// reuses a stale frame. Limit active decoders separately from still textures.
pub struct Sources {
  root: MediaRoot,
  items: BTreeMap<Id, Cached>,
  clock: u64,
}

impl Sources {
  pub fn new(root: MediaRoot) -> Self {
    Self {
      root,
      items: BTreeMap::new(),
      clock: 0,
    }
  }

  pub fn input(&mut self, project: &Project, gpu: &Gpu, sample: &Sample) -> Result<Input> {
    let Object::Media(media) = &project.get(&sample.media)?.object else {
      bail!("expected a media source")
    };
    let path = self.root.resolve(&media.path)?;
    let stamp = Stamp::from(path.metadata()?);
    self.clock += 1;
    if self
      .items
      .get(&sample.media)
      .is_none_or(|c| c.path != path || c.stamp != stamp || &c.media != media)
    {
      self.items.remove(&sample.media);
      if let Some(reference) = &media.identity {
        check(&path, stamp, reference, false)
          .with_context(|| format!("mismatched media '{}'", media.path))?;
      }
      let source = match media.media {
        MediaKind::Image { size } => {
          let pixels = u64::from(size.width) * u64::from(size.height);
          ensure!(
            pixels <= 64 * 1024 * 1024,
            "image exceeds the still texture budget"
          );
          ensure!(
            image::image_dimensions(&path)? == (size.width, size.height),
            "image size differs from project"
          );
          self.trim(false, 512 * 1024 * 1024 - pixels * 4);
          let rgba = image::open(&path)?.into_rgba8();
          Source::Still(gpu.upload(size, &rgba)?)
        }
        MediaKind::Video { .. } => {
          self.trim(true, 3);
          Source::Video(Video::open(&path)?)
        }
        MediaKind::Audio { .. } => bail!("an audio asset has no picture"),
      };
      self.items.insert(
        sample.media.clone(),
        Cached {
          path,
          stamp,
          media: media.clone(),
          used: self.clock,
          source,
        },
      );
    }
    let item = self.items.get_mut(&sample.media).expect("resolved media");
    item.used = self.clock;
    match &mut item.source {
      Source::Still(input) => Ok(input.clone()),
      Source::Video(video) => video.frame(gpu, sample.at),
    }
  }

  pub(crate) fn frame_times(&self, id: &Id) -> Option<crate::FrameTimes> {
    match &self.items.get(id)?.source {
      Source::Still(_) => None,
      Source::Video(video) => video.frame_times(),
    }
  }

  fn trim(&mut self, video: bool, limit: u64) {
    let mut total = 0;
    let mut items = vec![];
    for (id, item) in &self.items {
      let cost = match &item.source {
        Source::Video(_) if video => 1,
        Source::Still(image) if !video => image.bytes(),
        _ => continue,
      };
      total += cost;
      items.push((item.used, id.clone(), cost));
    }
    items.sort_unstable();
    for (_, id, cost) in items {
      if total <= limit {
        break;
      }
      self.items.remove(&id);
      total -= cost;
    }
  }
}
