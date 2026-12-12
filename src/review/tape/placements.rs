use std::collections::HashMap;

// A key is stable across moves, removals and undo within a single tape. Source
// review uses the library index directly. Extra occurrences live above the
// library's index range, never in the library, search index or media caches.
#[derive(Default)]
pub(in crate::review) struct Placements {
  slots: HashMap<usize, Placement>,
  extras: usize,
}

struct Placement {
  source: usize,
  shot_id: Option<String>,
}

impl Placements {
  pub(in crate::review) fn push(
    &mut self,
    source: usize,
    shot_id: Option<String>,
    library_len: usize,
  ) -> usize {
    let key = if self.slots.contains_key(&source) {
      let key = library_len + self.extras;
      self.extras += 1;
      key
    } else {
      source
    };
    self.slots.insert(key, Placement { source, shot_id });
    key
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
