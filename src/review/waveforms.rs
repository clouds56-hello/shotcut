mod peaks;

use super::*;
use gpui::{fill, point};
use peaks::{Builder, Peaks};
use std::{
  collections::HashMap,
  ops::Range,
  sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
  },
};

pub(super) const MAX_VISIBLE: usize = 96;
const CAPACITY: usize = 128;

pub(super) enum Lane {
  Clip,
  Tape { selected: bool, width: f32 },
}

enum Audio {
  Ready(Arc<Peaks>),
  Absent,
  Failed,
}

struct Job {
  index: usize,
  cancelled: Arc<AtomicBool>,
}

impl Drop for Job {
  fn drop(&mut self) {
    self.cancelled.store(true, Ordering::Relaxed);
  }
}

#[derive(Default)]
pub(super) struct Waveforms {
  pub hidden: bool,
  clips: HashMap<usize, Audio>,
  job: Option<Job>,
}

impl Waveforms {
  fn cancel(&self) {
    if let Some(job) = &self.job {
      job.cancelled.store(true, Ordering::Relaxed);
    }
  }

  pub fn clear(&mut self) {
    self.cancel();
    self.clips.clear();
  }

  fn next(&mut self, current: usize, visible: &[usize]) -> Option<usize> {
    let selected_missing = !self.clips.contains_key(&current);
    if let Some(job) = &self.job {
      if job.index != current && (selected_missing || !visible.contains(&job.index)) {
        self.cancel();
      }
      return None;
    }
    let index = if selected_missing {
      current
    } else {
      *visible
        .iter()
        .find(|index| !self.clips.contains_key(index))?
    };
    // The visible set is capped below capacity, so loading a waveform
    // cannot evict another one that is still on screen.
    if self.clips.len() >= CAPACITY {
      self
        .clips
        .retain(|&key, _| key == current || visible.contains(&key));
    }
    Some(index)
  }

  pub fn lane(&self, index: usize, source: Range<u64>, kind: Lane) -> Div {
    let result = self.clips.get(&index);
    let label = match result {
      Some(Audio::Ready(peaks)) if peaks.silent => "Silent",
      Some(Audio::Ready(_)) => "",
      Some(Audio::Absent) => "No audio",
      Some(Audio::Failed) => "Audio unavailable",
      None => "Reading audio…",
    };
    let (active, show_label) = match kind {
      Lane::Clip => (true, true),
      Lane::Tape { selected, width } => (
        selected,
        result.is_some() && width > 16. + 6. * label.len() as f32,
      ),
    };
    let background = if result.is_none() || matches!(result, Some(Audio::Absent | Audio::Failed)) {
      0x1a2326
    } else if active {
      0x14362e
    } else {
      0x132a25
    };
    let mut lane = div()
      .relative()
      .overflow_hidden()
      .flex()
      .items_center()
      .justify_center()
      .bg(rgb(background));
    if let Some(Audio::Ready(peaks)) = result {
      let peaks = peaks.clone();
      lane = lane.child(
        canvas(
          |_, _, _| (),
          move |bounds, (), window, _| paint(&peaks, source.clone(), active, bounds, window),
        )
        .absolute()
        .size_full(),
      );
    }
    if show_label && !label.is_empty() {
      lane = lane.child(
        div()
          .px_2()
          .text_size(px(10.))
          .text_color(rgb(MUTED))
          .bg(rgb(background))
          .child(label),
      );
    }
    lane
  }
}

impl Review {
  // Run one bounded reader at a time. Keep the old job until it acknowledges
  // cancellation so rapid scrubs cannot accumulate background readers.
  pub(super) fn request_audio(&mut self, cx: &mut Context<Self>) {
    let enabled = !self.waveforms.hidden
      && !self.loading
      && !self.comparison.playing()
      && (self.preview.is_some() || !self.panels.cinema);
    let (true, Some(current), Some(source)) = (enabled, self.selected, self.source_dir.as_ref())
    else {
      self.waveforms.cancel();
      return;
    };
    let visible = self.tape.audio_indices();
    let Some(index) = self.waveforms.next(current, &visible) else {
      return;
    };
    let clip = self.library.clips[index].clone();
    let source = source.clone();
    let cancelled = Arc::new(AtomicBool::new(false));
    self.waveforms.job = Some(Job {
      index,
      cancelled: cancelled.clone(),
    });
    let task = cx.background_spawn(async move {
      let media = media::prepare_media(&source, &clip)?;
      let mut builder = Builder::new(media.start_ms..media.end_ms);
      let present = media.read_audio(|buffer| {
        if cancelled.load(Ordering::Relaxed) {
          return false;
        }
        builder.push(buffer);
        true
      })?;
      Ok::<_, String>(if present {
        Audio::Ready(Arc::new(builder.finish()))
      } else {
        Audio::Absent
      })
    });
    cx.spawn(async move |view, cx| {
      let result = task.await.unwrap_or(Audio::Failed);
      let _ = view.update(cx, |view, cx| {
        if let Some(job) = view.waveforms.job.take()
          && !job.cancelled.load(Ordering::Relaxed)
        {
          view.waveforms.clips.insert(index, result);
        }
        cx.notify();
      });
    })
    .detach();
  }

  pub(super) fn toggle_waveforms(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.scrub.is_some() || self.tape.dragging() {
      return;
    }
    self.waveforms.hidden = !self.waveforms.hidden;
    self.focus_player(window, cx);
    cx.notify();
  }

  pub(super) fn waveform_button(&self, cx: &Context<Self>) -> Stateful<Div> {
    let active = !self.waveforms.hidden;
    button("waveforms", "", active)
      .px_0()
      .w(px(32.))
      .h(px(25.))
      .flex_none()
      .child(
        div()
          .flex()
          .gap(px(2.))
          .items_center()
          .children([5., 11., 17., 7., 13., 5.].map(|height| {
            div()
              .w(px(2.))
              .h(px(height))
              .bg(rgb(if active { ACCENT } else { MUTED }))
              .rounded(px(1.))
          })),
      )
      .tooltip(hint("Toggle source audio waveforms    W"))
      .on_click(cx.listener(|view, _, window, cx| view.toggle_waveforms(window, cx)))
  }
}

fn paint(
  peaks: &Peaks,
  source: Range<u64>,
  active: bool,
  bounds: Bounds<Pixels>,
  window: &mut Window,
) {
  let width = f32::from(bounds.size.width).round().max(0.) as usize;
  let height = f32::from(bounds.size.height);
  if width == 0 || height < 2. {
    return;
  }
  let center = bounds.top() + px(height / 2.);
  let mut bar = |x: usize, length: usize, amplitude: f32, color| {
    window.paint_quad(fill(
      Bounds::from_corners(
        point(bounds.left() + px(x as f32), center - px(amplitude)),
        point(
          bounds.left() + px((x + length) as f32),
          center + px(amplitude),
        ),
      ),
      rgb(color),
    ));
  };
  bar(0, width, 0.5, if active { 0x497c68 } else { 0x39564e });
  if peaks.silent {
    return;
  }
  // A fixed square-root display scale reveals quiet sounds without
  // normalizing away the difference in loudness between neighboring clips.
  let scale = |level: u16| (f32::from(level) / 32768.).sqrt() * (height / 2. - 1.);
  for (x, level) in peaks.columns(source, width).enumerate() {
    if level.peak == 0 {
      continue;
    }
    bar(
      x,
      1,
      scale(level.peak).max(0.5),
      if active { 0x53ad88 } else { 0x3d8168 },
    );
    if level.rms > 0 {
      bar(
        x,
        1,
        scale(level.rms).max(0.5),
        if active { 0x98e7be } else { 0x6bb598 },
      );
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn selection_preempts_a_tape_read_without_starting_a_second_job() {
    let mut cache = Waveforms::default();
    assert_eq!(cache.next(2, &[0, 1, 2]), Some(2));
    cache.clips.insert(2, Audio::Absent);
    assert_eq!(cache.next(2, &[0, 1, 2]), Some(0));
    let cancelled = Arc::new(AtomicBool::new(false));
    cache.job = Some(Job {
      index: 0,
      cancelled: cancelled.clone(),
    });
    assert_eq!(cache.next(2, &[0, 1, 2]), None);
    assert!(!cancelled.load(Ordering::Relaxed));
    assert_eq!(cache.next(1, &[0, 1, 2]), None);
    assert!(cancelled.load(Ordering::Relaxed));
    cache.job = None;
    assert_eq!(cache.next(1, &[0, 1, 2]), Some(1));
  }

  #[test]
  fn eviction_preserves_visible_entries_and_refresh_invalidates_pending_reads() {
    let mut cache = Waveforms::default();
    for i in 0..CAPACITY {
      cache.clips.insert(i, Audio::Absent);
    }
    assert_eq!(cache.next(7, &[5, 6, CAPACITY]), Some(CAPACITY));
    assert_eq!(cache.clips.len(), 3);
    let cancelled = Arc::new(AtomicBool::new(false));
    cache.job = Some(Job {
      index: 2,
      cancelled: cancelled.clone(),
    });
    cache.clear();
    assert!(cancelled.load(Ordering::Relaxed));
    assert!(cache.clips.is_empty());
  }
}
