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

// A whole-placement cover can intentionally show a different instant.
// Keep its pixels out of timed strips even at the same midpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum LayerSample {
  Exact,
  Poster,
}

#[derive(Default)]
pub(super) struct StripCache {
  clock: u64,
  entries: HashMap<(Arc<str>, u64, LayerSample), (u64, Picture)>,
  loading: HashSet<Arc<str>>,
  reading: HashSet<Arc<str>>,
  misses: HashSet<Arc<str>>,
  wide: HashMap<Arc<str>, f32>,
}

impl StripCache {
  #[cfg(feature = "visual-tests")]
  pub(super) fn pending(&self) -> bool {
    !self.loading.is_empty() || !self.reading.is_empty()
  }

  pub(super) fn clear(&mut self, cx: &mut App) {
    self.wide.clear();
    self.misses.clear();
    for (_, (_, image)) in self.entries.drain() {
      if let Some(image) = image {
        cx.drop_image(image, None)
      }
    }
  }

  fn insert(&mut self, key: Arc<str>, at: u64, kind: LayerSample, image: Picture) -> Picture {
    self.clock += 1;
    if let Some((_, old)) = self.entries.insert((key, at, kind), (self.clock, image)) {
      return old;
    }
    if self.entries.len() <= LIMIT {
      return None;
    }
    let oldest = self.entries.iter().min_by_key(|(_, v)| v.0)?.0.clone();
    let image = self.entries.remove(&oldest)?.1;
    if self.wide.contains_key(&oldest.0) && !self.entries.keys().any(|(k, ..)| *k == oldest.0) {
      self.wide.remove(&oldest.0);
    }
    image
  }
}

pub(crate) struct LayerBatch {
  key: Arc<str>,
  missing: Vec<u64>,
  kind: LayerSample,
  width: u32,
}

impl Thumbnails {
  pub(crate) fn wide_input(&self, key: &str) -> Option<f32> {
    self.0.borrow().layers.wide.get(key).copied()
  }

  pub(crate) fn layer_strip(
    &self,
    key: &Arc<str>,
    times: &[u64],
    kind: LayerSample,
    display_width: f32,
    decode: bool,
  ) -> (Vec<Picture>, Option<LayerBatch>) {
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
        let refine = image
          .as_ref()
          .is_some_and(|i| i.size(0).width.0 < width as i32);
        (image.clone(), refine)
      } else {
        (None, true)
      };
      if needed && schedule && missing.last() != Some(&at) {
        missing.push(at)
      }
      images.push(image);
    }
    let batch = (!missing.is_empty()).then(|| LayerBatch {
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
        && batch.missing.as_slice() == [p.start_ms + (p.end_ms - p.start_ms) / 2]
        && matches!(p.source, crate::scene::Source::Clip { .. });
      let budget = if midpoint { *POSTER_DECODERS } else { DECODERS };
      let read_only = store.loading.len() >= budget;
      if read_only {
        // Let cache hits through while all decoders are busy. A miss
        // competes for a decoder on the next draw, only if still visible.
        if !midpoint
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
      let mut frames = if read_only {
        vec![Some(input?.cached_poster(missing[0])?)]
      } else if kind == LayerSample::Poster {
        debug_assert_eq!(missing.len(), 1);
        vec![input.and_then(|s| s.representative(missing[0], width).map(|(_, frame)| frame))]
      } else {
        input
          .and_then(|s| s.frames(&missing, width).ok())
          .unwrap_or_default()
      }
      .into_iter();
      let mut wide = None;
      let samples = missing
        .into_iter()
        .map(|at| {
          let image = frames.next().flatten().and_then(|input| {
            let mut frame = input.picture;
            if let Some(ratio) = trim_wide_input(&mut frame, input.source_size) {
              wide.get_or_insert(ratio);
            }
            thumbnail(frame)
          });
          (at, image)
        })
        .collect::<Vec<_>>();
      Some((samples, wide))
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
            && let Some((result, wide)) = decoded
          {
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

// Metal returns premultiplied BGRA. Keep a subdued transparency grid in
// the thumbnail only so a black matte and a transparent hole stay distinct.
pub(super) fn thumbnail(mut f: Frame) -> Picture {
  let cell = (f.width as usize / 16).min(f.height as usize / 4).max(1);
  for (index, pixel) in f.bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
    if pixel[3] == 255 {
      continue;
    }
    let x = index % f.width as usize;
    let y = index / f.width as usize;
    let base = if ((x / cell) ^ (y / cell)) & 1 == 0 {
      40
    } else {
      54
    };
    let lift = ((255 - u16::from(pixel[3])) * base / 255) as u8;
    for c in &mut pixel[..3] {
      *c = c.saturating_add(lift)
    }
    pixel[3] = 255;
  }
  let pixels = image::RgbaImage::from_raw(f.width, f.height, f.bgra)?;
  Some(Arc::new(RenderImage::new([image::Frame::new(pixels)])))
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
      cache
        .layers
        .insert(k.clone(), 100, LayerSample::Exact, thumbnail(blank(WIDTH)));
      cache
        .layers
        .insert(k.clone(), 200, LayerSample::Exact, None);
    }
    let (cover, batch) = images.layer_strip(&k, &[100], LayerSample::Poster, 18., true);
    assert!(cover[0].is_none());
    assert_eq!(batch.unwrap().kind, LayerSample::Poster);
    let (low, playing) = images.layer_strip(&k, &[100], LayerSample::Exact, 160., false);
    assert!(low[0].is_some() && playing.is_none());
    assert!(
      images
        .layer_strip(&k, &[100], LayerSample::Exact, 18., true)
        .1
        .is_none()
    );
    let (visible, batch) = images.layer_strip(&k, &[100, 200, 300], LayerSample::Exact, 160., true);
    assert!(visible[0].is_some());
    let batch = batch.unwrap();
    assert_eq!(batch.missing, [100, 300]);
    assert!(batch.width > WIDTH);
    let old = images.0.borrow_mut().layers.insert(
      k.clone(),
      100,
      LayerSample::Exact,
      thumbnail(blank(batch.width)),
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
  }
}
