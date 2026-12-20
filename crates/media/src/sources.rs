use crate::Video;
use anyhow::{Context, Result, bail, ensure};
use review_core::{Id, MediaKind, Object, Project, Sample, Size};
use review_render::{Gpu, Input};
use std::{
  collections::BTreeMap,
  os::unix::fs::MetadataExt,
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
      !path.contains([':', '\\']) && path.split('/').all(|s| !matches!(s, "" | "." | "..")),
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

  pub(crate) fn asset(&self, project: &Project, id: &Id) -> Result<(PathBuf, MediaKind)> {
    let Object::Media(m) = &project.get(id)?.object else {
      bail!("'{id}' is not media")
    };
    Ok((self.resolve(&m.path)?, m.media))
  }
}

enum Source {
  Still(Input),
  Video(Video),
}

struct Cached {
  path: PathBuf,
  stamp: (u64, u64, i64, i64, u64),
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
    let (path, kind) = self.root.asset(project, &sample.media)?;
    let metadata = path.metadata()?;
    let stamp = (
      metadata.dev(),
      metadata.ino(),
      metadata.mtime(),
      metadata.mtime_nsec(),
      metadata.len(),
    );
    self.clock += 1;
    if self
      .items
      .get(&sample.media)
      .is_none_or(|c| c.path != path || c.stamp != stamp)
    {
      self.items.remove(&sample.media);
      let source = match kind {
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
