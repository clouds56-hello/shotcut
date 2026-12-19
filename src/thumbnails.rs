mod layers;
use crate::{
  library::Clip,
  media::{self, PreparedMedia},
};
use gpui::{App, AppContext, RenderImage, Window};
pub(crate) use layers::{LayerBatch, LayerSample, ROW_LIMIT};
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
const CACHE_CAPACITY: usize = ROW_LIMIT + TAPE_THUMBNAILS + CLIP_THUMBNAILS + POOL_THUMBNAILS;
const PRIMARY_DECODERS: usize = 3;
// A separate pool limits the extra RGBA pixels to about 35 MiB. It cannot
// displace tape frames or the small posters used while a large tile loads.
const LARGE_CAPACITY: usize = 40;

fn poster_time(clip: &Clip) -> u64 {
  clip.start_ms + (clip.end_ms - clip.start_ms) / 2
}

// Spread the first decoded frames across the row, then fill the gaps.
pub(crate) fn decode_order(count: usize) -> Vec<usize> {
  let mut indices: Vec<_> = (0..count).collect();
  indices.sort_unstable_by_key(|index| index.reverse_bits());
  indices
}

// An empty slot may still get a frame. Once a decode has failed, a
// cached miss stays unavailable until the source changes or is evicted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Missing {
  Waiting,
  Unavailable,
}
pub(crate) type TileImage = Result<Arc<RenderImage>, Missing>;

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

/// Inspect an unplayable alpha or RGB movie without preparing a full-length
/// playback proxy. Posters, pointer skims and file sorting share this path.
pub(crate) struct Pictures {
  pub info: FileInfo,
  source: PictureReader,
}

enum PictureReader {
  Native(Box<PreparedMedia>),
  Movie(PathBuf),
}

impl Pictures {
  pub fn open(path: &Path, clip: Option<&Clip>) -> Option<Self> {
    let native = match clip {
      Some(c) => media::prepare_media(path, c),
      None => media::prepare_file(path),
    };
    if let Ok(m) = native {
      return Some(Self {
        info: FileInfo::from(&m),
        source: PictureReader::Native(Box::new(m)),
      });
    }
    let path = match clip {
      Some(c) => c.media_path(path).ok()?,
      None => path.to_owned(),
    };
    let (mut span, dimensions) = crate::render::proxy::details(&path)?;
    if let Some(c) = clip {
      span.start = span.start.max(c.start_ms);
      span.end = span.end.min(c.end_ms);
    }
    (!span.is_empty()).then_some(Self {
      info: FileInfo {
        start_ms: span.start,
        end_ms: span.end,
        dimensions,
        created_ms: None,
      },
      source: PictureReader::Movie(path),
    })
  }

  pub fn clamp(&self, at: u64) -> u64 {
    at.clamp(self.info.start_ms, self.info.end_ms - 1)
  }

  pub fn image(&self, at: u64, width: u32) -> Option<Arc<RenderImage>> {
    let at = self.clamp(at);
    match &self.source {
      PictureReader::Native(asset) => {
        let frame = match width {
          ..=240 => asset.thumbnail(at),
          241..=640 => asset.large_thumbnail(at),
          _ => asset.skim_frame(at),
        }?;
        Some(Arc::new(RenderImage::new([frame])))
      }
      PictureReader::Movie(path) => {
        layers::Grid::NEUTRAL.thumbnail(crate::render::poster(path, at, width)?)
      }
    }
  }
}

#[derive(Default)]
struct Cache {
  files: HashMap<PathBuf, FileInfo>,
  layers: layers::StripCache,
  generation: u64,
  frames: VecDeque<Thumbnail>,
  large: VecDeque<Thumbnail>,
  pool: Option<FrameKey>,
  primary: Vec<FrameKey>,
  strip: Option<FrameKey>,
  strip_asset: Option<(AssetKey, Pictures)>,
}

struct Thumbnail {
  key: FrameKey,
  poster: bool,
  sample_ms: u64,
  image: Option<Arc<RenderImage>>,
}

impl Thumbnail {
  fn sample(&self) -> Option<(u64, Arc<RenderImage>)> {
    Some((self.sample_ms, self.image.clone()?))
  }
}

impl Cache {
  fn touch(
    queue: &mut VecDeque<Thumbnail>,
    matches: impl Fn(&FrameKey) -> bool,
  ) -> Option<&Thumbnail> {
    let index = queue.iter().position(|frame| matches(&frame.key))?;
    if index != 0 {
      let frame = queue.remove(index)?;
      queue.push_front(frame);
    }
    queue.front()
  }

  fn insert_large(&mut self, frame: Thumbnail) -> Option<Arc<RenderImage>> {
    self.large.push_front(frame);
    if self.large.len() > LARGE_CAPACITY {
      self.large.pop_back()?.image
    } else {
      None
    }
  }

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
  Image(String),
  Render(String),
  Clip(String),
  File(std::path::PathBuf),
  Layer(String),
}

#[derive(Clone, Copy)]
enum Source<'a> {
  Image(&'a crate::library::inputs::Asset),
  Render(&'a crate::render::output::Poster),
  Clip(&'a Path, &'a Clip),
  File(&'a Path),
  Layer(&'a str, &'a dyn Fn() -> Option<crate::render::LayerInput>),
}

#[derive(Clone, PartialEq, Eq)]
struct FrameKey {
  asset: AssetKey,
  source_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
  Pool,
  LargePool,
  Primary,
  Strip,
}

impl Target {
  fn tile(width: f32, viewport_height: f32) -> Self {
    // At most two tiles this wide fit in a panel. Include partial rows
    // and virtual-list overscan to avoid evicting still-visible posters.
    let rows = (viewport_height / (width.max(1.) * 9. / 16.)).ceil() as usize + 2;
    if width > PreparedMedia::SMALL_TILE.0 as f32 && rows * 2 <= LARGE_CAPACITY {
      Self::LargePool
    } else {
      Self::Pool
    }
  }
}

impl Thumbnails {
  pub(crate) fn generation(&self) -> u64 {
    self.0.borrow().generation
  }

  #[cfg(feature = "visual-tests")]
  pub fn pending(&self) -> bool {
    let cache = self.0.borrow();
    cache.pool.is_some()
      || cache.strip.is_some()
      || !cache.primary.is_empty()
      || cache.layers.pending()
  }

  pub fn primary_frame(
    &self,
    source_dir: Option<&Path>,
    clip: &Clip,
    at_ms: u64,
    window: &Window,
    cx: &App,
  ) -> TileImage {
    self
      .request_sample(
        Source::Clip(source_dir.ok_or(Missing::Unavailable)?, clip),
        at_ms,
        Target::Primary,
        window,
        cx,
      )
      .map(|(_, image)| image)
  }

  pub fn clip_frame(
    &self,
    source_dir: Option<&Path>,
    clip: &Clip,
    at_ms: u64,
    window: &Window,
    cx: &App,
  ) -> Option<Arc<RenderImage>> {
    self.request(
      Source::Clip(source_dir?, clip),
      at_ms,
      Target::Pool,
      window,
      cx,
    )
  }

  // Build a render snapshot only when a visible input wins the shared
  // pool decoder slot. A scrolling grid must never queue entire scenes.
  pub fn layer_poster(
    &self,
    key: &str,
    at_ms: u64,
    width: f32,
    plan: impl Fn() -> Option<crate::render::LayerInput>,
    window: &Window,
    cx: &App,
  ) -> Option<(u64, Arc<RenderImage>)> {
    self
      .request_sample(
        Source::Layer(key, &plan),
        at_ms,
        Target::tile(width, window.viewport_size().height.into()),
        window,
        cx,
      )
      .ok()
  }

  // The hover card can finish before the strip, and a particularly
  // narrow placement might never have a strip. Only scan on a click.
  pub(crate) fn layer_card_time(&self, key: &str) -> Option<u64> {
    let cache = self.0.borrow();
    cache
      .large
      .iter()
      .chain(&cache.frames)
      .find(|t| t.image.is_some() && matches!(&t.key.asset, AssetKey::Layer(id) if id == key))
      .map(|t| t.sample_ms)
  }

  pub fn grid_poster(
    &self,
    source_dir: Option<&Path>,
    clip: &Clip,
    kept: std::ops::Range<u64>,
    width: f32,
    window: &Window,
    cx: &App,
  ) -> Option<Arc<RenderImage>> {
    self.request(
      Source::Clip(source_dir?, clip),
      kept.start + (kept.end - kept.start) / 2,
      Target::tile(width, window.viewport_size().height.into()),
      window,
      cx,
    )
  }

  pub fn clear(&self, cx: &mut App) {
    let mut cache = self.0.borrow_mut();
    cache.generation += 1;
    cache.strip_asset = None;
    cache.files.clear();
    cache.layers.clear(cx);
    let Cache { frames, large, .. } = &mut *cache;
    for frame in frames.drain(..).chain(large.drain(..)) {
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
    self.clip_frame(source_dir, clip, poster_time(clip), window, cx)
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
    self
      .timeline_strip(source_dir, clip, count, source_ms, window, cx)
      .into_iter()
      .map(Result::ok)
      .collect()
  }

  pub(crate) fn timeline_strip(
    &self,
    source_dir: Option<&Path>,
    clip: &Clip,
    count: usize,
    source_ms: impl Fn(usize) -> u64,
    window: &Window,
    cx: &App,
  ) -> Vec<TileImage> {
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
  ) -> Vec<TileImage> {
    let mut images = vec![Err(Missing::Unavailable); count];
    if let Some(source) = source {
      for index in decode_order(count) {
        images[index] = self
          .request_sample(source, source_ms(index), Target::Strip, window, cx)
          .map(|(_, image)| image);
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

  pub fn render_poster(
    &self,
    output: &crate::render::output::Poster,
    at_ms: u64,
    window: &Window,
    cx: &App,
  ) -> Option<Arc<RenderImage>> {
    self.request(Source::Render(output), at_ms, Target::Pool, window, cx)
  }

  pub fn image_poster(
    &self,
    input: &crate::library::inputs::Asset,
    window: &Window,
    cx: &App,
  ) -> Option<Arc<RenderImage>> {
    self.request(Source::Image(input), 0, Target::Pool, window, cx)
  }

  pub fn file_poster(
    &self,
    path: &Path,
    range: Option<&std::ops::Range<u64>>,
    width: f32,
    window: &Window,
    cx: &App,
  ) -> Option<Arc<RenderImage>> {
    let at_ms = range.map_or(1000, |r| r.start + (r.end - r.start) / 2);
    self.request(
      Source::File(path),
      at_ms,
      Target::tile(width, window.viewport_size().height.into()),
      window,
      cx,
    )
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
    self
      .strip_frames(Some(Source::File(path)), count, source_ms, window, cx)
      .into_iter()
      .map(Result::ok)
      .collect()
  }

  fn request(
    &self,
    source: Source<'_>,
    at_ms: u64,
    target: Target,
    window: &Window,
    cx: &App,
  ) -> Option<Arc<RenderImage>> {
    self
      .request_sample(source, at_ms, target, window, cx)
      .ok()
      .map(|(_, image)| image)
  }

  fn request_sample(
    &self,
    source: Source<'_>,
    at_ms: u64,
    target: Target,
    window: &Window,
    cx: &App,
  ) -> Result<(u64, Arc<RenderImage>), Missing> {
    let (at_ms, poster) = match source {
      Source::Layer(..) | Source::Render(_) => (at_ms, true),
      Source::Image(_) => (0, true),
      Source::Clip(_, clip) if clip.image_sha256.is_some() => (0, true),
      Source::Clip(_, clip) => {
        let at = at_ms.clamp(clip.start_ms, clip.end_ms - 1);
        (at, at == poster_time(clip))
      }
      Source::File(_) => (at_ms, target != Target::Strip),
    };
    let requested = |key: &FrameKey| {
      key.source_ms == at_ms
        && match (&key.asset, source) {
          (AssetKey::Render(id), Source::Render(output)) => *id == output.stamp,
          (AssetKey::Layer(id), Source::Layer(key, _)) => id == key,
          (AssetKey::Image(id), Source::Image(input)) => *id == input.asset_id,
          (AssetKey::Clip(id), Source::Clip(_, clip)) => *id == clip.segment_id,
          (AssetKey::File(stored), Source::File(path)) => stored == path,
          _ => false,
        }
    };
    let mut cache = self.0.borrow_mut();
    let large = target == Target::LargePool;
    // A failed decode is a cached result too. Show a smaller frame during
    // an upgrade and keep it if the large decode fails.
    if let Some(frame) = Cache::touch(&mut cache.large, requested)
      && (frame.image.is_some() || large)
    {
      return frame
        .sample()
        .or_else(|| Cache::touch(&mut cache.frames, requested)?.sample())
        .ok_or(Missing::Unavailable);
    }
    let fallback = if let Some(frame) = Cache::touch(&mut cache.frames, requested) {
      if !large {
        return frame.sample().ok_or(Missing::Unavailable);
      }
      frame.sample()
    } else {
      None
    };

    // V1 can contain hundreds of independent files. Keep its few poster
    // slots separate from the pool and the decoder for adjacent frames.
    let busy = match target {
      Target::Pool | Target::LargePool => cache.pool.is_some(),
      Target::Strip => cache.strip.is_some(),
      Target::Primary => cache.primary.len() >= PRIMARY_DECODERS,
    };
    if busy
      || cache.pool.as_ref().is_some_and(requested)
      || cache.strip.as_ref().is_some_and(requested)
      || cache.primary.iter().any(requested)
    {
      return fallback.ok_or(Missing::Waiting);
    }
    let key = FrameKey {
      asset: match source {
        Source::Render(output) => AssetKey::Render(output.stamp.clone()),
        Source::Image(input) => AssetKey::Image(input.asset_id.clone()),
        Source::Clip(_, clip) => AssetKey::Clip(clip.segment_id.clone()),
        Source::File(path) => AssetKey::File(path.to_owned()),
        Source::Layer(id, _) => AssetKey::Layer(id.into()),
      },
      source_ms: at_ms,
    };
    match target {
      Target::Pool | Target::LargePool => cache.pool = Some(key.clone()),
      Target::Strip => cache.strip = Some(key.clone()),
      Target::Primary => cache.primary.push(key.clone()),
    }
    let prepared = if target == Target::Strip {
      cache
        .strip_asset
        .take()
        .filter(|(id, _)| *id == key.asset)
        .map(|(_, asset)| asset)
    } else {
      None
    };
    enum Job {
      Layer(Option<Box<crate::render::LayerInput>>),
      Image(PathBuf),
      Render(crate::render::output::Poster),
      File(PathBuf),
      Clip(PathBuf, Box<Clip>),
    }
    let job = match source {
      Source::Layer(_, build) => Job::Layer(build().map(Box::new)),
      Source::Render(output) => Job::Render(output.clone()),
      Source::Image(input) => Job::Image(input.path.clone()),
      Source::File(path) => Job::File(path.to_owned()),
      Source::Clip(dir, clip) => Job::Clip(dir.to_owned(), Box::new(clip.clone())),
    };
    let generation = cache.generation;
    let cache = self.0.clone();
    let task = cx.background_spawn(async move {
      let photo =
        |path: &Path| media::photo(path, 160).map(|frame| Arc::new(RenderImage::new([frame])));
      let media = match job {
        Job::Render(saved) => {
          let path = saved.path()?;
          if saved.frame {
            return Some((None, photo(&path), at_ms));
          }
          Pictures::open(&path, None)?
        }
        Job::Layer(plan) => {
          let (sample_ms, mut frame) =
            plan?.representative(at_ms, if large { 640 } else { 256 })?;
          layers::trim_wide_input(&mut frame.picture, frame.source_size);
          return Some((
            None,
            layers::Grid::for_input(&frame.picture).thumbnail(frame.picture),
            sample_ms,
          ));
        }
        Job::Image(path) => return Some((None, photo(&path), at_ms)),
        Job::Clip(path, clip) => prepared.or_else(|| Pictures::open(&path, Some(&clip)))?,
        Job::File(path) => prepared.or_else(|| Pictures::open(&path, None))?,
      };
      let image = media.image(at_ms, if large { 640 } else { 240 });
      Some((Some(media), image, at_ms))
    });
    window
      .spawn(cx, async move |cx| {
        let result = task.await;
        let _ = cx.update(|window, cx| {
          let mut cache = cache.borrow_mut();
          match target {
            Target::Pool | Target::LargePool => cache.pool = None,
            Target::Strip => cache.strip = None,
            Target::Primary => cache.primary.retain(|frame| *frame != key),
          }
          if cache.generation == generation {
            let sample_ms = result.as_ref().map_or(at_ms, |r| r.2);
            let image = result.and_then(|(media, image, _)| {
              let Some(media) = media else { return image };
              if let AssetKey::File(path) = &key.asset {
                cache.files.insert(path.clone(), media.info);
              }
              if matches!(target, Target::Strip) {
                cache.strip_asset = Some((key.asset.clone(), media));
              }
              image
            });
            let frame = Thumbnail {
              key,
              poster,
              image,
              sample_ms,
            };
            let discarded = if large {
              cache.insert_large(frame)
            } else {
              cache.insert(frame)
            };
            if let Some(image) = discarded {
              cx.drop_image(image, Some(window));
            }
          }
          window.refresh();
        });
      })
      .detach();
    fallback.ok_or(Missing::Waiting)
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
  fn enlarged_tiles_use_a_separate_bounded_cache() {
    assert_eq!(Target::tile(240., 815.), Target::Pool);
    assert_eq!(Target::tile(241., 815.), Target::LargePool);
    assert_eq!(Target::tile(300., 1800.), Target::LargePool);
    assert_eq!(Target::tile(250., 6000.), Target::Pool);
    let mut cache = Cache::default();
    let frame = |at: usize| Thumbnail {
      key: FrameKey {
        asset: AssetKey::Clip("slide".into()),
        source_ms: at as u64,
      },
      poster: true,
      sample_ms: 0,
      image: None,
    };
    cache.insert(frame(1));
    for i in 0..LARGE_CAPACITY {
      cache.insert_large(frame(i));
    }
    // Reuse the oldest poster before adding a new one. The small version
    // of the evicted frame must still be available to the filmstrip.
    assert!(Cache::touch(&mut cache.large, |key| key.source_ms == 0).is_some());
    cache.insert_large(frame(LARGE_CAPACITY));
    assert_eq!(cache.large.len(), LARGE_CAPACITY);
    assert!(Cache::touch(&mut cache.large, |key| key.source_ms == 0).is_some());
    assert!(Cache::touch(&mut cache.large, |key| key.source_ms == 1).is_none());
    assert!(Cache::touch(&mut cache.frames, |key| key.source_ms == 1).is_some());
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
      sample_ms: 0,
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
