//! Retain a few complete pairs while stepping around a cut. Only neighboring
//! paused monitors share these pictures. Playback never supplies a still.
use super::*;
use std::{collections::VecDeque, sync::Mutex};

#[derive(PartialEq, Eq)]
struct Key {
  active: String,
  other: String,
  alpha: bool,
}

#[derive(Clone)]
pub(super) struct Cache {
  width: u32,
  limit: usize,
  entries: Arc<Mutex<VecDeque<(Key, Picture)>>>,
}

impl Cache {
  pub(super) fn for_stills(previous: Option<&Self>, width: u32, budget: FrameBudget) -> Self {
    previous
      .filter(|cache| cache.width == width)
      .cloned()
      .unwrap_or_else(|| Self {
        width,
        limit: budget.paused_pairs(),
        entries: Default::default(),
      })
  }

  fn get(&self, key: &Key, at: u64) -> Option<Picture> {
    let mut entries = self.entries.lock().ok()?;
    let index = entries.iter().position(|(k, _)| k == key)?;
    let (k, mut hit) = entries.remove(index)?;
    // Different positions can point to the same encoded sample.
    hit.at = at;
    entries.push_front((k, hit.clone()));
    Some(hit)
  }

  fn insert(&self, key: Key, picture: &Picture) {
    if let Ok(mut entries) = self.entries.lock() {
      entries.retain(|(k, _)| *k != key);
      entries.push_front((key, picture.clone()));
      entries.truncate(self.limit);
    }
  }

  pub(super) fn picture(
    &self,
    plan: &render::Plan,
    reference: &drafts::Reference,
    at: u64,
    view: View,
    cancel: &AtomicBool,
    preload: &Preload,
  ) -> Result<Picture, String> {
    let sample = reference
      .output_clock()
      .and_then(|clock| clock.sample(at))
      .map_or(at, |s| s.sequence_ms);
    let target = reference.picture(at, view);
    // Recompute both keys on the decoder thread. A relink, a grade or a
    // placement edit can change either side without moving the playhead.
    let key = target.and_then(|(time, input)| {
      Some(Key {
        active: plan.preview_key(sample, self.width, view).ok()?,
        other: reference.plan.preview_key(time, self.width, input).ok()?,
        alpha: reference.isolated_layer(),
      })
    });
    if let Some(hit) = key.as_ref().and_then(|k| self.get(k, at))
      && reference.still_available()
    {
      preload.used_picture();
      return Ok(hit);
    }
    // A gap still has a valid active picture. Never populate the cache
    // until both decoders have supplied the same request.
    let read_reference = || {
      target
        .map(|(time, input)| {
          reference_renderer(reference, self.width)?
            .paused(time, input, cancel)
            .map(|(frame, _)| frame)
        })
        .transpose()
    };
    let (active, other) = std::thread::scope(|scope| {
      let worker = target.and_then(|_| {
        std::thread::Builder::new()
          .spawn_scoped(scope, read_reference)
          .ok()
      });
      let (active, _) =
        render::Renderer::preview(plan, self.width)?.paused(sample, view, cancel)?;
      let other = match worker {
        Some(handle) => handle
          .join()
          .map_err(|_| "Reference frame worker stopped.")??,
        None => read_reference()?,
      };
      Ok::<_, String>((active, other.filter(|_| reference.still_available())))
    })?;
    let picture = Picture {
      at,
      difference: other.as_ref().and_then(|f| Difference::between(&active, f)),
      drawing: None,
      active: display_image(active)?,
      coverage: None,
      other: other.map(|f| reference_image(reference, f)).transpose()?,
    };
    if picture.other.is_some()
      && !cancel.load(Ordering::Acquire)
      && let Some(key) = key
    {
      self.insert(key, &picture);
    }
    Ok(picture)
  }
}
