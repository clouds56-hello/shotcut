//! Place exact shot keys on a sequence lane. Camera and speed use
//! different vertical scales and share the same horizontal hit targets.
use super::{Layout, Model, Time};
use review_core::Cut;

pub struct KeyTarget {
  /// The symbol belongs to the first key. The next action can change.
  pub x: f32,
  pub first: usize,
  pub count: usize,
  pub index: usize,
  pub at: Time,
}

impl Layout {
  pub fn key_targets<'a, K: Copy>(
    self,
    model: &'a Model,
    cut: &'a Cut,
    selected: bool,
    keys: &'a [K],
    time: impl Fn(K) -> Time + Copy + 'a,
  ) -> impl Iterator<Item = KeyTarget> + 'a {
    let total = model.total().as_seconds();
    let duration = cut.span.duration.as_seconds();
    let left = self.x((cut.span.start.as_seconds() / total) as f32);
    let width = self.scaled() * (duration / total) as f32;
    let pad = (width * 0.5).min(4.);
    let raw = move |k: K| left + width * (time(k).as_seconds() / duration) as f32;
    let center = move |k: K| {
      raw(k)
        .max(left + pad)
        .min(left + width - pad)
        .clamp(4., (self.width - 4.).max(4.))
    };
    let seek = move |k: K| model.timeline_key_at(cut, time(k));
    let mut cursor = keys.partition_point(|&k| raw(k) < -0.01);
    let end = keys.partition_point(|&k| raw(k) <= self.width + 0.01);
    std::iter::from_fn(move || {
      if cursor >= end {
        return None;
      }
      let first = cursor;
      let x = center(keys[first]);
      // A zoom can separate a group. When panning a cropped strip,
      // keys beyond the right edge must never join its last group.
      cursor += keys[first..end].partition_point(|&k| center(k) < x + 7.);
      let group = &keys[first..cursor];
      let index = if selected && group.len() > 1 {
        first + next_target(group, model.at, seek)
      } else {
        first
      };
      Some(KeyTarget {
        x,
        first,
        count: group.len(),
        index,
        at: seek(keys[index]),
      })
    })
  }
}

/// The exclusive end can resolve to a frame before a late sub-frame
/// key. Only the prefix is guaranteed to be in playback order.
fn next_target<K: Copy>(keys: &[K], at: Time, position: impl Fn(K) -> Time) -> usize {
  let last = keys.len() - 1;
  let i = keys[..last].partition_point(|&k| position(k) <= at);
  let i = if i == last { 0 } else { i };
  let order = |k| {
    let time = position(k);
    (time <= at, time)
  };
  if order(keys[last]) < order(keys[i]) {
    last
  } else {
    i
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn an_exclusive_end_does_not_hide_subframe_keys() {
    let next = |keys: &[u64], at| next_target(keys, Time::millis(at), Time::millis);
    let tail = [3940, 3990, 3999, 3960];
    assert_eq!(next(&tail, 3940), 3);
    assert_eq!(next(&tail, 3960), 1);
    assert_eq!(next(&tail, 3990), 2);
    assert_eq!(next(&tail, 3999), 0);
    assert_eq!(next(&[20, 30, 40], 29), 1);
    assert_eq!(next(&[20, 30, 40], 39), 2);
    assert_eq!(next(&[20, 30, 40], 40), 0);
  }
}
