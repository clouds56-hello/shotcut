//! Keep the working set for vertical tracks separate from V1. Schedule
//! small batches from the current viewport without queuing obsolete work.
use super::*;
use crate::render::{Frame, LayerInput};
use std::collections::HashSet;

pub(crate) const ROW_LIMIT: usize = 128;
// Six visible rows, a partially visible row and room for panning.
const LIMIT: usize = 8 * ROW_LIMIT;
const BATCH: usize = 8;
const DECODERS: usize = 2;
const POSTER_READS: usize = 16;
const WIDTH: u32 = LayerInput::POSTER_WIDTH;

// A single small input frame can use spare cores. Keep larger strips,
// nested scenes and long-lived movie streams on the lower budget.
static POSTER_DECODERS: std::sync::LazyLock<usize> = std::sync::LazyLock::new(|| {
  let cores = std::thread::available_parallelism().map_or(DECODERS, usize::from);
  (cores / 2).clamp(DECODERS, 4)
});

type Picture = Option<Arc<RenderImage>>;

// Kept with the same image so eviction and resolution changes cannot leave
// stale bounds behind. None means every pixel of the source is transparent.
struct Prepared {
  image: Arc<RenderImage>,
  content: Option<gpui::Bounds<f32>>,
}

// A whole-placement cover can intentionally show a different instant.
// Keep its pixels out of timed strips even at the same midpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum LayerSample {
  Exact,
  Poster,
}

type SampleKey = (Arc<str>, u64, LayerSample);

#[derive(Default)]
pub(super) struct StripCache {
  clock: u64,
  entries: HashMap<SampleKey, (u64, Option<Prepared>)>,
  loading: HashSet<Arc<str>>,
  reading: HashSet<Arc<str>>,
  misses: HashSet<Arc<str>>,
  wide: HashMap<Arc<str>, f32>,
  guides: HashMap<Arc<str>, Guide>,
}

impl StripCache {
  #[cfg(feature = "visual-tests")]
  pub(super) fn pending(&self) -> bool {
    !self.loading.is_empty() || !self.reading.is_empty()
  }

  pub(super) fn clear(&mut self, cx: &mut App) {
    self.wide.clear();
    self.guides.clear();
    self.misses.clear();
    for (_, (_, image)) in self.entries.drain() {
      if let Some(image) = image {
        cx.drop_image(image.image, None)
      }
    }
  }

  fn insert(
    &mut self,
    key: Arc<str>,
    at: u64,
    kind: LayerSample,
    image: Option<Prepared>,
  ) -> Picture {
    self.clock += 1;
    if let Some((_, old)) = self.entries.insert((key, at, kind), (self.clock, image)) {
      return old.map(|p| p.image);
    }
    if self.entries.len() <= LIMIT {
      return None;
    }
    let oldest = self.entries.iter().min_by_key(|(_, v)| v.0)?.0.clone();
    let image = self.entries.remove(&oldest)?.1;
    if !self.entries.keys().any(|(k, ..)| *k == oldest.0) {
      self.wide.remove(&oldest.0);
      self.guides.remove(&oldest.0);
    }
    image.map(|p| p.image)
  }
}

#[derive(Clone, Copy)]
struct Guide {
  at: u64,
  grid: Grid,
}

pub(crate) struct LayerBatch {
  guide: Option<Guide>,
  key: Arc<str>,
  missing: Vec<u64>,
  kind: LayerSample,
  width: u32,
}

impl Thumbnails {
  pub(crate) fn layer_poster_time(&self, key: &str) -> Option<u64> {
    Some(self.0.borrow().layers.guides.get(key)?.at)
  }

  pub(crate) fn wide_input(&self, key: &str) -> Option<f32> {
    self.0.borrow().layers.wide.get(key).copied()
  }

  pub(crate) fn layer_content(&self, key: &Arc<str>, at: u64) -> Option<gpui::Bounds<f32>> {
    let cache = self.0.borrow();
    let sample = cache
      .layers
      .entries
      .get(&(key.clone(), at, LayerSample::Exact))?;
    sample.1.as_ref()?.content
  }

  pub(crate) fn layer_strip(
    &self,
    key: &Arc<str>,
    times: &[u64],
    kind: LayerSample,
    display_width: f32,
    decode: bool,
  ) -> (Vec<TileImage>, Option<LayerBatch>) {
    let mut cache = self.0.borrow_mut();
    let store = &mut cache.layers;
    let schedule = decode
      && !store.loading.contains(key)
      && !store.reading.contains(key)
      && (store.loading.len() < DECODERS
        || (times.len() == 1
          && (store.loading.len() < *POSTER_DECODERS
            || (store.reading.len() < POSTER_READS && !store.misses.contains(key)))));
    // Discover dimensions from normal samples. Refine only the frames
    // that are still visible after the source changes the grid pitch.
    let width = match store.wide.get(key) {
      _ if display_width <= WIDTH as f32 / 2. => WIDTH,
      Some(&ratio) if ratio >= 5. => WIDTH * 3,
      Some(_) => WIDTH * 2,
      None => WIDTH,
    };
    let mut missing = vec![];
    let mut images = Vec::with_capacity(times.len());
    for &at in times {
      let entry = store.entries.get_mut(&(key.clone(), at, kind));
      let (image, needed) = if let Some((used, image)) = entry {
        store.clock += 1;
        *used = store.clock;
        let image = image.as_ref().map(|p| &p.image);
        let refine = image.is_some_and(|i| i.size(0).width.0 < width as i32);
        (image.cloned().ok_or(Missing::Unavailable), refine)
      } else {
        (Err(Missing::Waiting), true)
      };
      if needed && schedule && missing.last() != Some(&at) {
        missing.push(at)
      }
      images.push(image);
    }
    let batch = (!missing.is_empty()).then(|| LayerBatch {
      guide: store.guides.get(key).copied(),
      key: key.clone(),
      missing,
      kind,
      width,
    });
    (images, batch)
  }

  pub(crate) fn schedule_layers<'a>(
    &self,
    batches: impl Iterator<Item = (LayerBatch, &'a crate::scene::Placement)>,
    build: impl Fn(&crate::scene::Placement) -> Option<LayerInput>,
    window: &Window,
    cx: &App,
  ) {
    for (batch, p) in batches {
      let mut cache = self.0.borrow_mut();
      let store = &mut cache.layers;
      let midpoint = batch.kind == LayerSample::Poster
        && batch.width == WIDTH
        && batch.missing.as_slice() == [p.start_ms + (p.end_ms - p.start_ms) / 2];
      // An animation can upload an entire rig even for a small picture.
      // Let it share the disk reader pool without increasing GPU work.
      let clip = midpoint && matches!(p.source, crate::scene::Source::Clip { .. });
      let budget = if clip { *POSTER_DECODERS } else { DECODERS };
      let read_only = store.loading.len() >= budget;
      if read_only {
        // Let cache hits through while all decoders are busy. A miss
        // competes for a decoder on the next draw, only if still visible.
        if !midpoint
          || !matches!(
            p.source,
            crate::scene::Source::Clip { .. }
              | crate::scene::Source::Animation { .. }
              | crate::scene::Source::Frames { .. }
          )
          || store.reading.len() >= POSTER_READS
          || store.misses.contains(&batch.key)
          || !store.reading.insert(batch.key.clone())
        {
          continue;
        }
      } else if store.loading.insert(batch.key.clone()) {
        store.misses.remove(&batch.key);
      } else {
        continue;
      }
      let generation = cache.generation;
      drop(cache);
      self.schedule_layer(batch, build(p), read_only, generation, window, cx);
    }
  }

  fn schedule_layer(
    &self,
    batch: LayerBatch,
    input: Option<LayerInput>,
    read_only: bool,
    generation: u64,
    window: &Window,
    cx: &App,
  ) {
    let LayerBatch {
      mut guide,
      key,
      mut missing,
      kind,
      width,
    } = batch;
    if missing.len() > BATCH {
      missing = decode_order(missing.len())
        .into_iter()
        .take(BATCH)
        .map(|i| missing[i])
        .collect();
    }
    missing.sort_unstable();
    missing.dedup();
    let cache = self.0.clone();
    let task = cx.background_spawn(async move {
      // Pick the background once per input, even when first opened at
      // high zoom. Exact samples never borrow the poster's picture.
      let mut frames = if kind == LayerSample::Poster {
        debug_assert_eq!(missing.len(), 1);
        let sample = if read_only {
          Some(input?.cached_poster(missing[0])?)
        } else {
          input.and_then(|s| s.representative(missing[0], width))
        };
        vec![sample.map(|(at, frame)| {
          guide.get_or_insert_with(|| Guide {
            at,
            grid: Grid::for_input(&frame.picture),
          });
          frame
        })]
      } else {
        input
          .and_then(|s| {
            let frames = s.frames(&missing, width).ok()?;
            if guide.is_none() {
              let mid = s.midpoint();
              guide = if s.moving() {
                s.representative(mid, WIDTH).map(|(at, frame)| Guide {
                  at,
                  grid: Grid::for_input(&frame.picture),
                })
              } else {
                frames.iter().flatten().next().map(|frame| Guide {
                  at: mid,
                  grid: Grid::for_input(&frame.picture),
                })
              };
            }
            Some(frames)
          })
          .unwrap_or_default()
      }
      .into_iter();
      let grid = guide.map_or(Grid::NEUTRAL, |g| g.grid);
      let mut wide = None;
      let samples = missing
        .into_iter()
        .map(|at| {
          let image = frames.next().flatten().and_then(|input| {
            let mut frame = input.picture;
            if let Some(ratio) = trim_wide_input(&mut frame, input.source_size) {
              wide.get_or_insert(ratio);
            }
            grid.prepare(frame)
          });
          (at, image)
        })
        .collect::<Vec<_>>();
      Some((samples, wide, guide))
    });
    window
      .spawn(cx, async move |cx| {
        let decoded = task.await;
        let _ = cx.update(|window, cx| {
          let mut cache = cache.borrow_mut();
          if read_only {
            cache.layers.reading.remove(&key);
          } else {
            cache.layers.loading.remove(&key);
          }
          if cache.generation == generation
            && let Some((result, wide, guide)) = decoded
          {
            if let Some(g) = guide {
              cache.layers.guides.insert(key.clone(), g);
            }
            if let Some(ratio) = wide {
              cache.layers.wide.entry(key.clone()).or_insert(ratio);
            }
            for (at, frame) in result {
              if let Some(old) = cache.layers.insert(key.clone(), at, kind, frame) {
                cx.drop_image(old, Some(window));
              }
            }
          } else if cache.generation == generation && cache.layers.misses.len() < LIMIT {
            cache.layers.misses.insert(key);
          }
          window.refresh();
        });
      })
      .detach();
  }
}

// The isolated renderer contains the source in a 16:9 frame. Remove
// only those fit margins, never padding authored in the source itself.
// A transparent first frame must give the same geometry as a later one.
pub(super) fn trim_wide_input(frame: &mut Frame, source: Option<(u32, u32)>) -> Option<f32> {
  let (w, h) = source?;
  if h == 0 || u64::from(w) * 2 < u64::from(h) * 5 {
    return None;
  }
  let fitted = (u64::from(frame.width) * u64::from(h)).div_ceil(u64::from(w)) as u32;
  let trim = frame.height.saturating_sub(fitted) / 2;
  if trim > 0 {
    let row = frame.width as usize * 4;
    let inset = trim as usize * row;
    let len = frame.bgra.len();
    frame.bgra.copy_within(inset..len - inset, 0);
    frame.bgra.truncate(len - 2 * inset);
    frame.bgra.shrink_to_fit();
    frame.height -= trim * 2;
  }
  Some(w as f32 / h as f32)
}

// A single pair of grays per placement keeps transparent backgrounds
// steady in a moving strip. Decoded pixels and Program stay untouched.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Grid {
  base: u16,
  gain: u16,
}

impl Grid {
  pub(super) const NEUTRAL: Self = Self::plain(74);

  const fn plain(base: u16) -> Self {
    Self { base, gain: 1 }
  }

  pub(super) fn for_input(f: &Frame) -> Self {
    let mut weight = 0u64;
    let mut light = 0u64;
    let mut mass = 0u64;
    let mut covered = 0usize;
    // Premultiplied BGRA. Weight the original luma by squared alpha so
    // faint fringes and transparent fit margins do not drive the choice.
    for &[b, g, r, a] in f.bgra.as_chunks::<4>().0 {
      if a == 0 {
        continue;
      }
      let a = u64::from(a);
      weight += a * a;
      mass += a;
      covered += 1;
      light += a * (18 * u64::from(b) + 183 * u64::from(g) + 55 * u64::from(r));
    }
    if weight == 0 {
      return Self::plain(40);
    }
    let luma = (light * 255 / (256 * weight)) as u16;
    // A thin stroke may occupy much less than a pixel after fitting.
    // Restore its contrast against the grid only for sparse artwork.
    // Keep one gain across the strip so fades retain their direction.
    let gain = if covered * 3 < f.bgra.len() / 4 {
      ((124 * mass + weight / 2) / weight).clamp(1, 12) as u16
    } else {
      1
    };
    Self {
      base: 40 + (148u16.saturating_sub(luma)).min(90),
      gain,
    }
  }

  pub(super) fn thumbnail(self, f: Frame) -> Picture {
    self.prepare(f).map(|p| p.image)
  }

  fn prepare(self, mut f: Frame) -> Option<Prepared> {
    let (mut left, mut top) = (f.width, f.height);
    let (mut right, mut bottom) = (0, 0);
    let cell = (f.width as usize / 16).min(f.height as usize / 4).max(1);
    for (index, pixel) in f.bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
      let x = index as u32 % f.width;
      let y = index as u32 / f.width;
      if pixel[3] != 0 {
        left = left.min(x);
        top = top.min(y);
        right = right.max(x + 1);
        bottom = bottom.max(y + 1);
      }
      if pixel[3] == 255 {
        continue;
      }
      if self.gain > 1 && pixel[3] > 0 {
        let before = u16::from(pixel[3]);
        let after = (before * self.gain).min(255);
        for c in &mut pixel[..3] {
          *c = ((u16::from(*c) * after + before / 2) / before).min(after) as u8;
        }
        pixel[3] = after as u8;
      }
      let base = if ((x as usize / cell) ^ (y as usize / cell)) & 1 == 0 {
        self.base
      } else {
        self.base + if self.gain > 1 { 6 } else { 14 }
      };
      let lift = ((255 - u16::from(pixel[3])) * base / 255) as u8;
      for c in &mut pixel[..3] {
        *c = c.saturating_add(lift)
      }
      pixel[3] = 255;
    }
    let pixels = image::RgbaImage::from_raw(f.width, f.height, f.bgra)?;
    let content = (left < right).then(|| {
      gpui::Bounds::new(
        gpui::point(left as f32, top as f32),
        gpui::size((right - left) as f32, (bottom - top) as f32),
      )
    });
    Some(Prepared {
      image: Arc::new(RenderImage::new([image::Frame::new(pixels)])),
      content,
    })
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn blank(width: u32) -> Frame {
    let height = width * 9 / 16;
    Frame {
      width,
      height,
      bgra: vec![0; (width * height * 4) as usize],
    }
  }

  #[test]
  fn input_bounds_use_original_alpha_before_the_grid_and_expire_with_the_image() {
    let images = Thumbnails::default();
    let k: Arc<str> = "title".into();
    let mut frame = blank(128);
    for (x, y, a) in [(20, 52, 1), (80, 65, 255)] {
      frame.bgra[(y * 128 + x) * 4 + 3] = a;
    }
    let prepared = Grid::NEUTRAL.prepare(frame);
    images
      .0
      .borrow_mut()
      .layers
      .insert(k.clone(), 100, LayerSample::Exact, prepared);
    let bounds = images.layer_content(&k, 100).unwrap();
    assert_eq!(bounds.origin, gpui::point(20., 52.));
    assert_eq!(bounds.size, gpui::size(61., 14.));
    assert!(images.layer_content(&k, 101).is_none());
    images.0.borrow_mut().layers.insert(
      k.clone(),
      100,
      LayerSample::Exact,
      Grid::NEUTRAL.prepare(blank(256)),
    );
    assert!(images.layer_content(&k, 100).is_none());
    let (ready, batch) = images.layer_strip(&k, &[100], LayerSample::Exact, 30., true);
    assert!(ready[0].is_ok() && batch.is_none());
  }

  #[test]
  fn dark_silhouettes_and_light_text_keep_their_original_color() {
    for (tone, base) in [(15u8, 130u8), (221, 40)] {
      let mut f = blank(WIDTH);
      f.bgra[0..4].copy_from_slice(&[tone, tone, tone, 255]);
      f.bgra[4..8].copy_from_slice(&[tone / 2, tone / 2, tone / 2, 128]);
      let grid = Grid::for_input(&f);
      let image = grid.thumbnail(f).unwrap();
      let bytes = image.as_bytes(0).unwrap();
      let half = tone / 2 + (u16::from(base) * 127 / 255) as u8;
      assert_eq!(&bytes[..4], &[tone, tone, tone, 255]);
      assert_eq!(&bytes[4..8], &[half, half, half, 255]);
      assert_eq!(&bytes[8..12], &[base, base, base, 255]);
      assert_eq!(bytes[32], base + 14);
    }
    let mut f = blank(128);
    f.bgra[..4].copy_from_slice(&[23, 23, 23, 24]);
    assert_eq!(Grid::for_input(&f).base, 40);
  }

  #[test]
  fn sparse_strokes_keep_their_hue_and_a_shared_scale_during_fades() {
    let mut frame = blank(WIDTH);
    for pixel in frame.bgra[..WIDTH as usize * 4].as_chunks_mut::<4>().0 {
      pixel.copy_from_slice(&[16, 12, 8, 16]);
    }
    let grid = Grid::for_input(&frame);
    assert_eq!(grid.gain, 8);
    frame.bgra[4..8].copy_from_slice(&[8, 6, 4, 8]);
    frame.bgra[8..12].copy_from_slice(&[255, 200, 32, 255]);
    let image = grid.thumbnail(frame).unwrap();
    let bytes = image.as_bytes(0).unwrap();
    assert_eq!(&bytes[..4], &[147, 115, 83, 255]);
    assert_eq!(&bytes[4..8], &[93, 77, 61, 255]);
    assert_eq!(&bytes[8..12], &[255, 200, 32, 255]);
    let mut wash = blank(WIDTH);
    for pixel in wash.bgra.as_chunks_mut::<4>().0 {
      pixel.copy_from_slice(&[16, 12, 8, 16]);
    }
    assert_eq!(Grid::for_input(&wash).gain, 1);
    assert_eq!(Grid::for_input(&blank(WIDTH)).gain, 1);
  }

  #[test]
  fn wide_samples_trim_only_the_fit_margins_even_when_empty() {
    let mut frame = blank(128);
    assert_eq!(trim_wide_input(&mut frame, Some((512, 64))), Some(8.));
    assert_eq!((frame.width, frame.height), (128, 16));
    assert_eq!(frame.bgra.len(), 128 * 16 * 4);
    let mut dots = blank(128);
    for (x, y) in [(0, 28), (127, 43)] {
      dots.bgra[(y * 128 + x) * 4 + 3] = 255;
    }
    trim_wide_input(&mut dots, Some((512, 64)));
    assert_eq!(dots.bgra[3], 255);
    assert_eq!(dots.bgra.last(), Some(&255));
    for size in [None, Some((512, 0)), Some((1920, 1080)), Some((1080, 1920))] {
      let mut picture = blank(128);
      assert_eq!(trim_wide_input(&mut picture, size), None);
      assert_eq!(picture.height, 72);
    }
  }

  #[test]
  fn discovery_updates_only_visible_samples_once_and_releases_shape_on_eviction() {
    let images = Thumbnails::default();
    let k: Arc<str> = "wide".into();
    {
      let mut cache = images.0.borrow_mut();
      cache.layers.wide.insert(k.clone(), 8.);
      cache.layers.guides.insert(
        k.clone(),
        Guide {
          at: 155,
          grid: Grid::plain(124),
        },
      );
      cache.layers.insert(
        k.clone(),
        100,
        LayerSample::Exact,
        Grid::NEUTRAL.prepare(blank(WIDTH)),
      );
      cache
        .layers
        .insert(k.clone(), 200, LayerSample::Exact, None);
    }
    let (cover, batch) = images.layer_strip(&k, &[100], LayerSample::Poster, 18., true);
    assert_eq!(cover[0], Err(Missing::Waiting));
    assert_eq!(batch.unwrap().kind, LayerSample::Poster);
    let (low, playing) = images.layer_strip(&k, &[100], LayerSample::Exact, 160., false);
    assert!(low[0].is_ok() && playing.is_none());
    assert!(
      images
        .layer_strip(&k, &[100], LayerSample::Exact, 18., true)
        .1
        .is_none()
    );
    let (visible, batch) = images.layer_strip(&k, &[100, 200, 300], LayerSample::Exact, 160., true);
    assert!(visible[0].is_ok());
    assert_eq!(visible[1], Err(Missing::Unavailable));
    assert_eq!(visible[2], Err(Missing::Waiting));
    let batch = batch.unwrap();
    assert_eq!(batch.missing, [100, 300]);
    assert_eq!(images.layer_poster_time(&k), Some(155));
    assert_eq!(batch.guide.unwrap().grid, Grid::plain(124));
    assert!(batch.width > WIDTH);
    let old = images.0.borrow_mut().layers.insert(
      k.clone(),
      100,
      LayerSample::Exact,
      Grid::NEUTRAL.prepare(blank(batch.width)),
    );
    assert!(old.is_some());
    assert!(
      images
        .layer_strip(&k, &[100, 200], LayerSample::Exact, 160., true)
        .1
        .is_none()
    );
    let mut cache = images.0.borrow_mut();
    for time in 0..LIMIT {
      cache
        .layers
        .insert("normal".into(), time as u64, LayerSample::Exact, None);
    }
    assert!(cache.layers.wide.is_empty());
    assert!(cache.layers.guides.is_empty());
  }
}
