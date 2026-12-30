//! Keep the small input window needed to reproject a Scene while its
//! video readers have already advanced to fill the playback queue.
//! A hit never moves the presentation cursor or changes camera output.
use super::{Cached, Media, Sources, Stamp};
use crate::{ReaderCost, Video, reader::timed};
use anyhow::{Context, Result, ensure};
use review_core::Time;
use review_render::{Gpu, Input};
use review_storage::Member;
use std::collections::VecDeque;

const MAX_BYTES: u64 = 48 * 1024 * 1024;
const MAX_INPUTS: usize = 32;

struct Sample {
  reader: u64,
  // The latest timeline slot using this decoded sample. Source time
  // may run backwards or hold while the timeline keeps advancing.
  slot: Option<Time>,
  selected: Time,
  through: Time,
  input: Input,
  bytes: u64,
}

#[derive(Default)]
pub(super) struct Window {
  entries: VecDeque<Sample>,
  pub bytes: u64,
  observing: bool,
  last_use: u64,
  drawing: Option<Time>,
  playhead: Option<Time>,
}

impl Window {
  pub(super) fn advance(&mut self, playhead: Time, at: Time) {
    if self.playhead.is_some_and(|previous| playhead < previous) {
      *self = Self::default();
    }
    self.playhead = Some(playhead);
    self.drawing = Some(at);
    self.entries.retain_mut(|sample| {
      // Paused pictures can seed the first rolling window.
      if *sample.slot.get_or_insert(playhead) < playhead {
        self.bytes -= sample.bytes;
        return false;
      }
      true
    });
  }

  pub(super) fn needs(&self, reader: u64) -> bool {
    self.drawing.is_some() && self.entries.iter().any(|f| f.reader == reader)
  }

  fn recall(
    &mut self,
    readers: &mut VecDeque<Cached<Video>>,
    media: &Media,
    stamp: Stamp,
    at: Time,
    clock: u64,
  ) -> Option<(Input, Time)> {
    // The decoder proved the sample covers this closed interval.
    // Never infer a future boundary from nominal frame rate.
    let (slot, owner) = self
      .entries
      .iter()
      .enumerate()
      .rev()
      .find_map(|(slot, f)| {
        if at < f.selected || at > f.through {
          return None;
        }
        let owner = readers
          .iter()
          .position(|v| v.inserted == f.reader && v.matches(media, stamp))?;
        Some((slot, owner))
      })?;
    // Two trims of one file can have different advancing cursors.
    // Retain the one that actually produced this sample.
    let mut reader = readers.remove(owner)?;
    reader.used = clock;
    readers.push_back(reader);
    let mut entry = self.entries.remove(slot)?;
    entry.slot = entry.slot.max(self.drawing);
    self.last_use = clock;
    let result = (entry.input.clone(), entry.selected);
    self.entries.push_back(entry);
    Some(result)
  }

  fn remember(&mut self, mut sample: Sample, clock: u64) {
    sample.slot = self.drawing;
    let bytes = sample.bytes;
    if bytes == 0 || bytes > MAX_BYTES {
      return;
    }
    // Two off-grid requests can select the same held buffer.
    if let Some(index) = self
      .entries
      .iter()
      .rposition(|f| f.reader == sample.reader && f.selected == sample.selected)
    {
      let previous = self.entries.remove(index).unwrap();
      sample.slot = sample.slot.max(previous.slot);
      self.bytes -= previous.bytes;
    }
    while self.bytes + bytes > MAX_BYTES || self.entries.len() >= MAX_INPUTS {
      self.bytes -= self.entries.pop_front().unwrap().bytes;
    }
    self.last_use = clock;
    self.bytes += bytes;
    self.entries.push_back(sample);
  }

  pub fn finish(&mut self, marker: u64) {
    if self.drawing.is_some() {
      return;
    }
    if self.playhead.take().is_some() {
      for sample in &mut self.entries {
        sample.slot = None;
      }
    }
    if self.bytes != 0 && self.last_use <= marker {
      *self = Self::default();
    }
  }
}

pub(super) enum MovieTime {
  Original(Time),
  Proxy(Time),
}

impl Sources {
  pub(crate) fn project_slot(&mut self, playhead: Time, at: Time) {
    self.window.advance(playhead, at);
  }

  pub(super) fn finish_slot(&mut self) {
    self.window.drawing = None;
  }

  pub(crate) fn observing<T>(&mut self, draw: impl FnOnce(&mut Self) -> T) -> T {
    // Only the paired monitor owns a rolling window. Standalone
    // calls to observe use the same renderer without retaining video.
    self.window.observing = self.monitor.is_some_and(|(_, end)| end == u64::MAX);
    let result = draw(self);
    self.window.observing = false;
    result
  }

  /// A proxy arrives here only after the original and its index have
  /// been checked. The key and time then belong to the actual movie.
  pub(super) fn movie_input(
    &mut self,
    gpu: &Gpu,
    path: &Member,
    stamp: Stamp,
    media: &Media,
    time: MovieTime,
    stats: &mut Option<ReaderCost>,
  ) -> Result<(Input, Time)> {
    let at = match time {
      MovieTime::Original(t) | MovieTime::Proxy(t) => t,
    };
    let observing = self.window.observing;
    let clock = self.clock;
    if observing
      && let Some(hit) = self
        .window
        .recall(&mut self.videos, media, stamp, at, clock)
    {
      if let Some(cost) = &mut self.cost {
        cost.reused_inputs += 1;
      }
      return Ok(hit);
    }
    let reader = timed(stats.as_mut().map(|s| &mut s.cursor_us), || {
      self.video(path, stamp, media, at)
    })?;
    let cursor = &mut reader.source;
    if matches!(time, MovieTime::Proxy(_)) {
      ensure!(
        cursor.kind()? == media.media,
        "inconsistent preview duration"
      );
    }
    let input = cursor.frame_with_readout(gpu, at, media.media.panorama_readout(), stats)?;
    let selected = cursor.selected_time().context("missing video timestamp")?;
    if observing {
      let bytes = cursor.selected_bytes();
      let owner = reader.inserted;
      self.window.remember(
        Sample {
          reader: owner,
          slot: None,
          selected,
          through: at,
          input: input.clone(),
          bytes,
        },
        clock,
      );
    }
    Ok((input, selected))
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use review_core::Size;
  use review_render::Renderer;

  #[test]
  fn input_count_memory_and_duplicate_holds_have_separate_bounds() -> Result<()> {
    let renderer = Renderer::new()?;
    let input = renderer.gpu().upload(
      Size {
        width: 1,
        height: 1,
      },
      &[24, 70, 8, 255],
    )?;
    let sample = |i, bytes| Sample {
      reader: 1,
      slot: None,
      selected: Time::millis(i),
      through: Time::millis(i),
      input: input.clone(),
      bytes,
    };
    let mut window = Window::default();
    for i in 0..60 {
      window.remember(sample(i, 4), i + 1);
    }
    assert_eq!(window.entries.len(), MAX_INPUTS);
    assert_eq!(window.bytes, 4 * MAX_INPUTS as u64);
    window.remember(sample(60, MAX_BYTES + 1), 61);
    assert_eq!(window.entries.back().unwrap().selected, Time::millis(59));
    window.remember(sample(60, MAX_BYTES), 62);
    assert_eq!(window.entries.len(), 1);
    window.remember(
      Sample {
        through: Time::seconds(1),
        ..sample(60, MAX_BYTES / 2)
      },
      63,
    );
    assert_eq!(window.bytes, MAX_BYTES / 2);
    assert_eq!(window.entries.len(), 1);
    window.finish(62);
    assert_eq!(window.bytes, MAX_BYTES / 2);
    window.finish(63);
    assert!(window.entries.is_empty());
    assert_eq!(window.bytes, 0);
    Ok(())
  }
}
