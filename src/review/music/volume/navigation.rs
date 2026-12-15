//! Stepping uses the retained source keys, including the ones too close
//! together to have individual handles at the current timeline zoom.
use super::*;

#[derive(Default)]
pub(super) struct Neighbors {
  pub previous: Option<u64>,
  pub current_index: Option<usize>,
  pub next: Option<u64>,
}

impl Neighbors {
  fn at(keys: &[VolumeKey], r: Region, time: u64) -> Self {
    let start = keys.partition_point(|k| k.source_ms < r.source_in_ms);
    let end = keys.partition_point(|k| k.source_ms < r.source_out_ms);
    let retained = &keys[start..end];
    let tape = |k: &VolumeKey| r.tape_in_ms + (k.source_ms - r.source_in_ms);
    let i = retained.partition_point(|key| tape(key) < time);
    let here = retained.get(i).is_some_and(|k| tape(k) == time);
    Self {
      previous: retained[..i].last().map(tape),
      current_index: here.then_some(start + i),
      next: retained.get(i + usize::from(here)).map(tape),
    }
  }
}

impl Review {
  pub(super) fn volume_neighbors(&self) -> Neighbors {
    let Some(track) = self.music.track.as_ref() else {
      return Neighbors::default();
    };
    let Some(region) = track.placement.region(self.tape_duration()) else {
      return Neighbors::default();
    };
    Neighbors::at(track.curve.keys(), region, self.tape_position())
  }

  pub(in crate::review) fn step_volume_key(
    &mut self,
    forward: bool,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_sequence_seek()?;
    if self.music.loading() || self.assets.pending() {
      return Err("Wait for the music to finish loading.".into());
    }
    let keys = self.volume_neighbors();
    let time = if forward { keys.next } else { keys.previous }
      .ok_or("No A2 volume key in that direction.")?;
    self.select_timeline(cx);
    self.clear_skim(cx);
    self.seek_tape(time, 0., cx);
    self.focus_player(window, cx);
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn adjacent_volume_keys_respect_trim_edges_and_source_indices() {
    let keys = [15, 50, 51, 80, 99, 100].map(|source_ms| VolumeKey {
      source_ms,
      gain_percent: 100,
    });
    let r = Region::new(50..100, 330, AudioClip::default());
    let jump = |time| {
      let n = Neighbors::at(&keys, r, time);
      (n.previous, n.current_index, n.next)
    };
    assert_eq!(jump(100), (None, None, Some(330)));
    assert_eq!(jump(330), (None, Some(1), Some(331)));
    assert_eq!(jump(331), (Some(330), Some(2), Some(360)));
    assert_eq!(jump(343), (Some(331), None, Some(360)));
    assert_eq!(jump(379), (Some(360), Some(4), None));
    assert_eq!(jump(400), (Some(379), None, None));
  }
}
