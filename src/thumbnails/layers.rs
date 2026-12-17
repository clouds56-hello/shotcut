//! Keep the working set for vertical tracks separate from V1. Schedule
//! small batches from the current viewport without queuing obsolete work.
use super::*;
use crate::render::{Frame, LayerInput};
use std::collections::HashSet;

pub(crate) const ROW_LIMIT: usize = 128;
// Six visible rows, a partially visible row and room for panning.
const LIMIT: usize = 8 * ROW_LIMIT;
const BATCH: usize = 8;
const WIDTH: u32 = 128;

type Picture = Option<Arc<RenderImage>>;
#[derive(Default)]
pub(super) struct StripCache {
  clock: u64,
  entries: HashMap<(Arc<str>, u64), (u64, Picture)>,
  loading: HashSet<Arc<str>>,
}

impl StripCache {
  #[cfg(feature = "visual-tests")]
  pub(super) fn pending(&self) -> bool {
    !self.loading.is_empty()
  }

  pub(super) fn clear(&mut self, cx: &mut App) {
    for (_, (_, image)) in self.entries.drain() {
      if let Some(image) = image {
        cx.drop_image(image, None)
      }
    }
  }

  fn insert(&mut self, key: Arc<str>, at: u64, image: Picture) -> Picture {
    self.clock += 1;
    self.entries.insert((key, at), (self.clock, image));
    if self.entries.len() <= LIMIT {
      return None;
    }
    let oldest = self.entries.iter().min_by_key(|(_, v)| v.0)?.0.clone();
    self.entries.remove(&oldest)?.1
  }
}

pub(crate) struct LayerBatch {
  key: Arc<str>,
  missing: Vec<u64>,
}

impl Thumbnails {
  pub(crate) fn layer_strip(
    &self,
    key: &Arc<str>,
    times: &[u64],
    decode: bool,
  ) -> (Vec<Picture>, Option<LayerBatch>) {
    let mut cache = self.0.borrow_mut();
    let store = &mut cache.layers;
    let schedule = decode && store.loading.len() < 2 && !store.loading.contains(key);
    let mut missing = vec![];
    let mut images = Vec::with_capacity(times.len());
    for &at in times {
      let entry = store.entries.get_mut(&(key.clone(), at));
      let image = if let Some((used, image)) = entry {
        store.clock += 1;
        *used = store.clock;
        image.clone()
      } else {
        if schedule && missing.last() != Some(&at) {
          missing.push(at)
        }
        None
      };
      images.push(image);
    }
    let batch = (!missing.is_empty()).then(|| LayerBatch {
      key: key.clone(),
      missing,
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
      if cache.layers.loading.len() >= 2 {
        break;
      }
      if !cache.layers.loading.insert(batch.key.clone()) {
        continue;
      }
      let generation = cache.generation;
      drop(cache);
      self.schedule_layer(batch, build(p), generation, window, cx);
    }
  }

  fn schedule_layer(
    &self,
    batch: LayerBatch,
    input: Option<LayerInput>,
    generation: u64,
    window: &Window,
    cx: &App,
  ) {
    let LayerBatch { key, mut missing } = batch;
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
      let mut frames = input
        .and_then(|s| s.frames(&missing, WIDTH).ok())
        .unwrap_or_default()
        .into_iter();
      missing
        .into_iter()
        .map(|at| (at, frames.next().flatten().and_then(thumbnail)))
        .collect::<Vec<_>>()
    });
    window
      .spawn(cx, async move |cx| {
        let result = task.await;
        let _ = cx.update(|window, cx| {
          let mut cache = cache.borrow_mut();
          cache.layers.loading.remove(&key);
          if cache.generation == generation {
            for (at, frame) in result {
              if let Some(old) = cache.layers.insert(key.clone(), at, frame) {
                cx.drop_image(old, Some(window));
              }
            }
          }
          window.refresh();
        });
      })
      .detach();
  }
}

// Metal returns premultiplied BGRA. Keep a subdued transparency grid in
// the thumbnail only so a black matte and a transparent hole stay distinct.
pub(super) fn thumbnail(mut f: Frame) -> Picture {
  for (index, pixel) in f.bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
    if pixel[3] == 255 {
      continue;
    }
    let x = index % f.width as usize;
    let y = index / f.width as usize;
    let cell = (f.width as usize / 16).max(1);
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
