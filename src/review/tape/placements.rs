use std::collections::HashMap;

// A key is stable across moves, removals and undo within a single tape. Source
// review uses the library index directly. Extra occurrences live above the
// library's index range, never in the library, search index or media caches.
#[derive(Clone, Default)]
pub(in crate::review) struct Placements {
  slots: HashMap<usize, Placement>,
  extras: usize,
}

#[derive(Clone)]
struct Placement {
  source: usize,
  shot_id: Option<String>,
}

impl Placements {
  pub(in crate::review) fn push(&mut self, source: usize, shot_id: Option<String>) -> usize {
    let key = if self.slots.contains_key(&source) {
      // The library may grow while this tape is parked. A Vec of clips can
      // never reach the upper half of usize, so appended sources cannot
      // alias an existing repeated placement (including one held by undo).
      let key = (1usize << (usize::BITS - 1)) | self.extras;
      self.extras += 1;
      key
    } else {
      source
    };
    self.slots.insert(key, Placement { source, shot_id });
    key
  }

  // A previous input may still be referenced by undo, even if it isn't
  // in the current order. Never rewrite its slot in place.
  pub(super) fn for_input(&mut self, source: usize, id: &str, clip_id: &str) -> usize {
    if let Some((&key, _)) = self
      .slots
      .iter()
      .find(|(_, p)| p.source == source && p.shot_id.as_deref().unwrap_or(clip_id) == id)
    {
      return key;
    }
    self.push(source, Some(id.to_owned()))
  }

  pub(in crate::review) fn source(&self, key: usize) -> usize {
    self.slots.get(&key).map_or(key, |entry| entry.source)
  }

  pub(in crate::review) fn shot_id(&self, key: usize) -> Option<&str> {
    self.slots.get(&key)?.shot_id.as_deref()
  }

  pub(in crate::review) fn keys_for(&self, source: usize) -> impl Iterator<Item = usize> + '_ {
    std::iter::once(source).chain(
      self
        .slots
        .iter()
        .filter_map(move |(&key, item)| (key != source && item.source == source).then_some(key)),
    )
  }

  pub(in crate::review) fn locate(
    &self,
    clips: &[crate::library::Clip],
    keys: impl Iterator<Item = usize>,
    clip_id: Option<&str>,
    shot_id: Option<&str>,
  ) -> Result<usize, String> {
    if clip_id.is_none() && shot_id.is_none() {
      return Err("Specify a shot_id or clip_id.".into());
    }
    let mut matches = keys.enumerate().filter(|&(_, key)| {
      let clip = &clips[self.source(key)];
      clip_id.is_none_or(|id| id == clip.segment_id)
        && shot_id.is_none_or(|id| id == self.shot_id(key).unwrap_or(&clip.segment_id))
    });
    let (row, _) = matches
      .next()
      .ok_or("Shot is absent from the active timeline.")?;
    if matches.next().is_some() {
      return Err("This clip occurs more than once. Specify a shot_id.".into());
    }
    Ok(row)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn adding_sources_does_not_give_them_an_existing_shot() {
    let mut placements = Placements::default();
    assert_eq!(placements.push(0, Some("one".into())), 0);
    let other = placements.push(0, Some("again".into()));
    assert_ne!(other, 1);
    assert_eq!(placements.source(other), 0);
    assert_eq!(placements.source(1), 1);
    assert_eq!(placements.shot_id(1), None);
    assert_eq!(placements.keys_for(1).collect::<Vec<_>>(), [1]);
  }
}
