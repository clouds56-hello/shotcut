use crate::{
  library::Clip,
  media::{self, PreparedMedia},
};
use gpui::{App, AppContext, RenderImage, Window};
use std::{
  cell::RefCell,
  collections::{HashMap, VecDeque},
  path::{Path, PathBuf},
  rc::Rc,
  sync::Arc,
};

pub(crate) const TAPE_THUMBNAILS: usize = 56;
pub(crate) const CLIP_THUMBNAILS: usize = 32;
pub(crate) const POOL_THUMBNAILS: usize = 56;
// Allow a full set of posters to survive the timeline and pool strips filling with detail.
const CACHE_CAPACITY: usize = TAPE_THUMBNAILS * 2 + CLIP_THUMBNAILS + POOL_THUMBNAILS;

fn poster_time(clip: &Clip) -> u64 {
  clip.start_ms + (clip.end_ms - clip.start_ms) / 2
}

// Spread the first decoded frames across the row, then fill the gaps.
fn decode_order(count: usize) -> Vec<usize> {
  let mut indices: Vec<_> = (0..count).collect();
  indices.sort_unstable_by_key(|index| index.reverse_bits());
  indices
}

#[derive(Default)]
pub struct Thumbnails(Rc<RefCell<Cache>>);

// Read track metadata once as visible thumbnails are generated. The
// directory scan never needs to open a decoder.
#[derive(Clone, Copy)]
pub(crate) struct FileInfo {
  pub start_ms: u64,
  pub end_ms: u64,
  pub dimensions: [u32; 2],
  pub created_ms: Option<i64>,
}

impl From<&PreparedMedia> for FileInfo {
  fn from(media: &PreparedMedia) -> Self {
    Self {
      start_ms: media.start_ms,
      end_ms: media.end_ms,
      dimensions: media.dimensions,
      created_ms: media.created_ms,
    }
  }
}

#[derive(Default)]
struct Cache {
  files: HashMap<PathBuf, FileInfo>,
  generation: u64,
  frames: VecDeque<Thumbnail>,
  pool: Option<FrameKey>,
  strip: Option<FrameKey>,
  strip_asset: Option<(AssetKey, PreparedMedia)>,
}

struct Thumbnail {
  key: FrameKey,
  poster: bool,
  image: Option<Arc<RenderImage>>,
}

impl Cache {
  fn insert(&mut self, frame: Thumbnail) -> Option<Arc<RenderImage>> {
    self.frames.push_front(frame);
    if self.frames.len() <= CACHE_CAPACITY {
      return None;
    }
    // Fall back to the least recently used detail frame only if evicting a
    // poster would eat into the overview. Either kind can use spare slots.
    if self.frames.back()?.poster
      && self.frames.iter().filter(|item| item.poster).count() <= TAPE_THUMBNAILS
    {
      let index = self.frames.iter().rposition(|item| !item.poster)?;
      self.frames.remove(index)?.image
    } else {
      self.frames.pop_back()?.image
    }
  }
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum AssetKey {
  Clip(String),
  File(std::path::PathBuf),
}

#[derive(Clone, Copy)]
enum Source<'a> {
  Clip(&'a Path, &'a Clip),
  File(&'a Path),
}

#[derive(Clone)]
struct FrameKey {
  asset: AssetKey,
  source_ms: u64,
}

#[derive(Clone, Copy)]
enum Target {
  Pool,
  Strip,
}

impl Thumbnails {
  #[cfg(feature = "visual-tests")]
  pub fn pending(&self) -> bool {
    let cache = self.0.borrow();
    cache.pool.is_some() || cache.strip.is_some()
  }

  pub fn poster(
    &self,
    source_dir: Option<&Path>,
    clip: &Clip,
    kept: std::ops::Range<u64>,
    window: &Window,
    cx: &App,
  ) -> Option<Arc<RenderImage>> {
    self.request(
      Source::Clip(source_dir?, clip),
      kept.start + (kept.end - kept.start) / 2,
      Target::Pool,
      window,
      cx,
    )
  }

  pub fn clear(&self, cx: &mut App) {
    let mut cache = self.0.borrow_mut();
    cache.generation += 1;
    cache.strip_asset = None;
    cache.files.clear();
    for frame in cache.frames.drain(..) {
      if let Some(image) = frame.image {
        cx.drop_image(image, None);
      }
    }
  }

  pub fn get(
    &self,
    source_dir: Option<&Path>,
    clip: &Clip,
    window: &Window,
    cx: &App,
  ) -> Option<Arc<RenderImage>> {
    self.poster(source_dir, clip, clip.start_ms..clip.end_ms, window, cx)
  }

  pub fn strip(
    &self,
    source_dir: Option<&Path>,
    clip: &Clip,
    count: usize,
    source_ms: impl Fn(usize) -> u64,
    window: &Window,
    cx: &App,
  ) -> Vec<Option<Arc<RenderImage>>> {
    self.strip_frames(
      source_dir.map(|dir| Source::Clip(dir, clip)),
      count,
      source_ms,
      window,
      cx,
    )
  }

  fn strip_frames(
    &self,
    source: Option<Source<'_>>,
    count: usize,
    source_ms: impl Fn(usize) -> u64,
    window: &Window,
    cx: &App,
  ) -> Vec<Option<Arc<RenderImage>>> {
    let mut images = vec![None; count];
    if let Some(source) = source {
      for index in decode_order(count) {
        images[index] = self.request(source, source_ms(index), Target::Strip, window, cx);
      }
    }
    images
  }

  pub fn file_info(&self, path: &Path) -> Option<FileInfo> {
    self.0.borrow().files.get(path).copied()
  }

  pub fn remember_file(&self, path: &Path, media: &PreparedMedia) {
    self.remember_file_info(path, media.into());
  }

  pub fn remember_file_info(&self, path: &Path, info: FileInfo) {
    self.0.borrow_mut().files.insert(path.to_owned(), info);
  }

  pub fn file_poster(
    &self,
    path: &Path,
    range: Option<&std::ops::Range<u64>>,
    window: &Window,
    cx: &App,
  ) -> Option<Arc<RenderImage>> {
    let at_ms = range.map_or(1000, |r| r.start + (r.end - r.start) / 2);
    self.request(Source::File(path), at_ms, Target::Pool, window, cx)
  }

  pub fn file_frame(
    &self,
    path: &Path,
    at_ms: u64,
    window: &Window,
    cx: &App,
  ) -> Option<Arc<RenderImage>> {
    self.request(Source::File(path), at_ms, Target::Strip, window, cx)
  }

  pub fn file_strip(
    &self,
    path: &Path,
    count: usize,
    source_ms: impl Fn(usize) -> u64,
    window: &Window,
    cx: &App,
  ) -> Vec<Option<Arc<RenderImage>>> {
    self.strip_frames(Some(Source::File(path)), count, source_ms, window, cx)
  }

  fn request(
    &self,
    source: Source<'_>,
    at_ms: u64,
    target: Target,
    window: &Window,
    cx: &App,
  ) -> Option<Arc<RenderImage>> {
    let (at_ms, poster) = match source {
      Source::Clip(_, clip) => {
        let at = at_ms.clamp(clip.start_ms, clip.end_ms - 1);
        (at, at == poster_time(clip))
      }
      Source::File(_) => (at_ms, matches!(target, Target::Pool)),
    };
    let requested = |key: &FrameKey| {
      key.source_ms == at_ms
        && match (&key.asset, source) {
          (AssetKey::Clip(id), Source::Clip(_, clip)) => *id == clip.segment_id,
          (AssetKey::File(stored), Source::File(path)) => stored == path,
          _ => false,
        }
    };
    let mut cache = self.0.borrow_mut();
    if let Some(index) = cache.frames.iter().position(|frame| requested(&frame.key)) {
      let frame = cache.frames.remove(index)?;
      let image = frame.image.clone();
      cache.frames.push_front(frame);
      return image;
    }

    // One decoder per visible surface. Each completion redraws the current
    // viewport, so scrolling never builds a backlog of offscreen requests.
    if cache.pool.as_ref().is_some_and(requested) || cache.strip.as_ref().is_some_and(requested) {
      return None;
    }
    let pending = match target {
      Target::Pool => &mut cache.pool,
      Target::Strip => &mut cache.strip,
    };
    if pending.is_some() {
      return None;
    }
    let key = FrameKey {
      asset: match source {
        Source::Clip(_, clip) => AssetKey::Clip(clip.segment_id.clone()),
        Source::File(path) => AssetKey::File(path.to_owned()),
      },
      source_ms: at_ms,
    };
    *pending = Some(key.clone());
    let prepared = match target {
      Target::Pool => None,
      Target::Strip => cache
        .strip_asset
        .take()
        .filter(|(id, _)| *id == key.asset)
        .map(|(_, asset)| asset),
    };
    let (path, clip) = match source {
      Source::File(path) => (path.to_owned(), None),
      Source::Clip(dir, clip) => (dir.to_owned(), Some(clip.clone())),
    };
    let generation = cache.generation;
    let cache = self.0.clone();
    let task = cx.background_spawn(async move {
      let media = prepared.or_else(|| match clip {
        Some(clip) => media::prepare_media(&path, &clip).ok(),
        None => media::prepare_file(&path).ok(),
      })?;
      let image = media
        .thumbnail(at_ms)
        .map(|frame| Arc::new(RenderImage::new([frame])));
      Some((media, image))
    });
    window
      .spawn(cx, async move |cx| {
        let result = task.await;
        let _ = cx.update(|window, cx| {
          let mut cache = cache.borrow_mut();
          match target {
            Target::Pool => cache.pool = None,
            Target::Strip => cache.strip = None,
          }
          if cache.generation == generation {
            let image = result.and_then(|(media, image)| {
              if let AssetKey::File(path) = &key.asset {
                cache.files.insert(path.clone(), FileInfo::from(&media));
              }
              if matches!(target, Target::Strip) {
                cache.strip_asset = Some((key.asset.clone(), media));
              }
              image
            });
            if let Some(image) = cache.insert(Thumbnail { key, poster, image }) {
              cx.drop_image(image, Some(window));
            }
          }
          window.refresh();
        });
      })
      .detach();
    None
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn progressive_loading_covers_the_whole_strip_without_repeats() {
    assert_eq!(decode_order(8), [0, 4, 2, 6, 1, 5, 3, 7]);
    for count in 0..=TAPE_THUMBNAILS {
      let mut order = decode_order(count);
      order.sort_unstable();
      assert!(order.into_iter().eq(0..count));
    }
  }

  #[test]
  fn zooming_keeps_overview_posters_and_replaces_old_details() {
    let mut cache = Cache::default();
    let entry = |index: usize, poster| Thumbnail {
      key: FrameKey {
        asset: AssetKey::Clip(index.to_string()),
        source_ms: u64::from(poster),
      },
      poster,
      image: None,
    };
    for index in 0..TAPE_THUMBNAILS {
      cache.insert(entry(index, true));
    }
    for index in 0..CACHE_CAPACITY * 3 {
      cache.insert(entry(index, false));
    }
    assert_eq!(cache.frames.len(), CACHE_CAPACITY);
    assert_eq!(
      cache.frames.iter().filter(|item| item.poster).count(),
      TAPE_THUMBNAILS
    );
    assert_eq!(
      cache.frames.back().unwrap().key.asset,
      AssetKey::Clip("0".into())
    );
    cache.insert(entry(TAPE_THUMBNAILS, true));
    assert_eq!(
      cache.frames.back().unwrap().key.asset,
      AssetKey::Clip("1".into())
    );
    assert_eq!(cache.frames.len(), CACHE_CAPACITY);
  }
}
