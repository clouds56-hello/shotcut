use crate::{
  library::Clip,
  media::{self, PreparedMedia},
};
use gpui::{App, AppContext, RenderImage, Window};
use std::{cell::RefCell, collections::VecDeque, path::Path, rc::Rc, sync::Arc};

const CACHE_CAPACITY: usize = 128;

// Spread the first decoded frames across the row, then fill the gaps.
fn decode_order(count: usize) -> Vec<usize> {
  let mut indices: Vec<_> = (0..count).collect();
  indices.sort_unstable_by_key(|index| index.reverse_bits());
  indices
}

#[derive(Default)]
pub struct Thumbnails(Rc<RefCell<Cache>>);

#[derive(Default)]
struct Cache {
  generation: u64,
  frames: VecDeque<Thumbnail>,
  pool: Option<FrameKey>,
  strip: Option<FrameKey>,
  strip_asset: Option<(String, PreparedMedia)>,
}

struct Thumbnail {
  key: FrameKey,
  image: Option<Arc<RenderImage>>,
}

#[derive(Clone)]
struct FrameKey {
  segment_id: String,
  source_ms: u64,
}

#[derive(Clone, Copy)]
enum Target {
  Pool,
  Strip,
}

impl Thumbnails {
  pub fn clear(&self, cx: &mut App) {
    let mut cache = self.0.borrow_mut();
    cache.generation += 1;
    cache.strip_asset = None;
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
    let middle = clip.start_ms + (clip.end_ms - clip.start_ms) / 2;
    self.request(source_dir?, clip, middle, Target::Pool, window, cx)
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
    let mut images = vec![None; count];
    if let Some(dir) = source_dir {
      for index in decode_order(count) {
        images[index] = self.request(dir, clip, source_ms(index), Target::Strip, window, cx);
      }
    }
    images
  }

  fn request(
    &self,
    source_dir: &Path,
    clip: &Clip,
    at_ms: u64,
    target: Target,
    window: &Window,
    cx: &App,
  ) -> Option<Arc<RenderImage>> {
    let at_ms = at_ms.clamp(clip.start_ms, clip.end_ms - 1);
    let requested = |key: &FrameKey| key.source_ms == at_ms && key.segment_id == clip.segment_id;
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
      segment_id: clip.segment_id.clone(),
      source_ms: at_ms,
    };
    *pending = Some(key.clone());
    let prepared = match target {
      Target::Pool => None,
      Target::Strip => cache
        .strip_asset
        .take()
        .filter(|(segment_id, _)| *segment_id == key.segment_id)
        .map(|(_, asset)| asset),
    };
    let clip = clip.clone();
    let directory = source_dir.to_owned();
    let generation = cache.generation;
    let cache = self.0.clone();
    let task = cx.background_spawn(async move {
      let media = prepared.or_else(|| media::prepare_media(&directory, &clip).ok())?;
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
              if matches!(target, Target::Strip) {
                cache.strip_asset = Some((key.segment_id.clone(), media));
              }
              image
            });
            cache.frames.push_front(Thumbnail { key, image });
            if cache.frames.len() > CACHE_CAPACITY
              && let Some(image) = cache.frames.pop_back().and_then(|frame| frame.image)
            {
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
    for count in 0..=56 {
      let mut order = decode_order(count);
      order.sort_unstable();
      assert!(order.into_iter().eq(0..count));
    }
  }
}
