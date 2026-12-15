mod peaks;
mod recording;

use super::*;
use crate::soundtrack::{FadeEdge, FadeEnvelope};
use crate::{session::WaveformScale, timing::Timeline};
use gpui::{PathBuilder, fill, point, rgba};
pub(super) use peaks::{Builder, Peaks};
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
  Tape {
    selected: bool,
    width: f32,
    gain: f64,
    fades: Option<(FadeEnvelope, Range<u64>)>,
    timing: Option<(Timeline, usize)>,
  },
  Handle,
}

#[derive(Clone, Copy)]
enum Palette {
  Source,
  Background,
  Music,
}

impl WaveformScale {
  fn next(self) -> Self {
    match self {
      Self::Normal => Self::Double,
      Self::Double => Self::Quadruple,
      Self::Quadruple => Self::Normal,
    }
  }

  fn factor(self) -> u8 {
    match self {
      Self::Normal => 1,
      Self::Double => 2,
      Self::Quadruple => 4,
    }
  }

  fn height(self, amplitude: u16, max_height: f32) -> f32 {
    let fraction = (f32::from(amplitude) / 32768.).sqrt() * f32::from(self.factor());
    fraction.min(1.) * max_height
  }
}

enum Audio {
  Ready(Arc<Peaks>),
  Absent,
  Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
  Clip(usize),
  File(recording::Page),
}

struct Job {
  target: Target,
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
  pub scale: WaveformScale,
  clips: HashMap<usize, Audio>,
  files: recording::Cache,
  job: Option<Job>,
}

impl Waveforms {
  #[cfg(feature = "visual-tests")]
  pub fn pending(&self) -> bool {
    self.job.is_some()
  }

  fn cancel(&self) {
    if let Some(job) = &self.job {
      job.cancelled.store(true, Ordering::Relaxed);
    }
  }

  pub fn clear(&mut self) {
    self.cancel();
    self.clips.clear();
    self.files = Default::default();
  }

  pub fn clear_files(&mut self) {
    if self
      .job
      .as_ref()
      .is_some_and(|j| matches!(j.target, Target::File(_)))
    {
      self.cancel();
    }
    self.files = Default::default();
  }

  // Jobs read the full library clip. Each placement draws its own interval
  // from those same peaks, including when two handles share a source.
  fn next_source(
    &mut self,
    placements: &tape::Placements,
    current: usize,
    mut visible: Vec<usize>,
    can_have_audio: impl Fn(usize) -> bool,
  ) -> Option<usize> {
    for key in &mut visible {
      *key = placements.source(*key);
    }
    visible.retain(|&index| can_have_audio(index));
    let current = placements.source(current);
    if can_have_audio(current) {
      self.next(current, &visible)
    } else if let Some(&first) = visible.first() {
      self.next(first, &visible)
    } else {
      self.cancel();
      None
    }
  }

  fn next(&mut self, current: usize, visible: &[usize]) -> Option<usize> {
    let selected_missing = !self.clips.contains_key(&current);
    if let Some(job) = &self.job {
      if !matches!(job.target,Target::Clip(i) if i==current || (!selected_missing && visible.contains(&i)))
      {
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

  fn lane(&self, index: usize, visible: Range<u64>, kind: Lane) -> Div {
    let result = self.clips.get(&index);
    let label = match result {
      Some(Audio::Ready(peaks)) if peaks.silent => "Silent",
      Some(Audio::Ready(_)) => "",
      Some(Audio::Absent) => "No audio",
      Some(Audio::Failed) => "Audio unavailable",
      None => "Reading audio…",
    };
    let (active, show_label, timing, gain, fades) = match kind {
      Lane::Clip => (true, true, None, 1., None),
      Lane::Handle => (true, false, None, 1., None),
      Lane::Tape {
        selected,
        width,
        timing,
        gain,
        fades,
      } => (
        selected,
        result.is_some() && width > 16. + 6. * label.len() as f32,
        timing,
        gain,
        fades,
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
      let scale = self.scale;
      let palette = if active {
        Palette::Source
      } else {
        Palette::Background
      };
      lane = lane.child(
        canvas(
          |_, _, _| (),
          move |bounds, (), window, _| {
            let width = pixel_width(bounds);
            let columns = peaks
              .columns(visible.clone(), width, timing.as_ref())
              .enumerate()
              .take(if peaks.silent || gain == 0. { 0 } else { width })
              .map(|(i, level)| {
                let envelope = fades.as_ref().map_or(1., |(f, output)| {
                  let step = (output.end - output.start) as f64 / width.max(1) as f64;
                  f.gain(output.start as f64 + (i as f64 + 0.5) * step)
                });
                (i, level.scaled(gain * envelope))
              });
            paint_columns(columns, palette, scale, bounds, window)
          },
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
  pub(super) fn clip_without_audio(&self, key: usize) -> bool {
    let source = self.tape.placements.source(key);
    matches!(self.waveforms.clips.get(&source), Some(Audio::Absent))
  }

  pub(super) fn clip_has_waveform(&self, key: usize) -> bool {
    let source = self.tape.placements.source(key);
    matches!(self.waveforms.clips.get(&source), Some(Audio::Ready(_)))
  }

  pub(super) fn waveform_lane(&self, key: usize, visible: Range<u64>, kind: Lane) -> Div {
    let index = self.tape.placements.source(key);
    if self.library.clips[index].image_sha256.is_some() {
      return div().bg(rgb(BASE));
    }
    self.waveforms.lane(index, visible, kind)
  }

  // Run one bounded reader at a time. Keep the old job until it acknowledges
  // cancellation so rapid scrubs cannot accumulate background readers.
  pub(super) fn request_audio(&mut self, cx: &mut Context<Self>) {
    let enabled =
      !self.waveforms.hidden && !self.loading && (self.preview.is_some() || !self.panels.cinema);
    if enabled && self.files.active() {
      self.request_file_audio(cx);
      return;
    }
    let (true, Some(current), Some(source)) = (enabled, self.selected, self.source_dir.as_ref())
    else {
      self.waveforms.cancel();
      return;
    };
    let mut visible = if self.comparison.playing() {
      Vec::new()
    } else {
      self.tape.audio_indices()
    };
    if let Some(outgoing) = self.comparison.outgoing_index(&self.visible) {
      visible.insert(0, outgoing);
    }
    let Some(index) =
      self
        .waveforms
        .next_source(&self.tape.placements, current, visible, |index| {
          self.library.clips[index].image_sha256.is_none()
        })
    else {
      return;
    };
    let clip = self.library.clips[index].clone();
    let source = source.clone();
    self.start_audio(
      Target::Clip(index),
      move || media::prepare_media(&source, &clip),
      cx,
    );
  }

  fn start_audio(
    &mut self,
    target: Target,
    prepare: impl FnOnce() -> Result<media::PreparedMedia, String> + Send + 'static,
    cx: &mut Context<Self>,
  ) {
    let cancelled = Arc::new(AtomicBool::new(false));
    self.waveforms.job = Some(Job {
      target,
      cancelled: cancelled.clone(),
    });
    let task = cx.background_spawn(async move {
      let media = prepare()?;
      let range = match target {
        Target::Clip(_) => media.start_ms..media.end_ms,
        Target::File(page) => page.range(),
      };
      let mut builder = Builder::new(range.clone());
      let present = media.read_audio(range, |buffer| {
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
          match target {
            Target::Clip(index) => {
              view.waveforms.clips.insert(index, result);
            }
            Target::File(page) => view.waveforms.files.insert(page, result),
          }
        }
        // An offscreen viewer has no regular display ticks. Continue reading
        // the visible interval without waiting for another screenshot.
        if view.files.active() {
          view.request_audio(cx);
        }
        cx.notify();
      });
    })
    .detach();
  }

  pub(super) fn toggle_waveforms(
    &mut self,
    magnify: bool,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.scrub.is_some() || self.tape.dragging() {
      return;
    }
    if magnify {
      self.waveforms.hidden = false;
      self.waveforms.scale = self.waveforms.scale.next();
    } else {
      self.waveforms.hidden = !self.waveforms.hidden;
    }
    self.focus_player(window, cx);
    cx.notify();
  }

  pub(super) fn waveform_button(&self, compact: bool, cx: &Context<Self>) -> Stateful<Div> {
    let active = !self.waveforms.hidden;
    let magnified = active && self.waveforms.scale != WaveformScale::Normal;
    icon_button(
      "waveforms",
      Icon::Waveform,
      active,
      format!(
        "Show or hide waveforms ({}×)    W     Change height    Shift-W or Shift-click",
        self.waveforms.scale.factor()
      ),
    )
    .when(compact, |b| b.w(px(26.)))
    .when(magnified && !compact, |button| {
      button
        .w(px(52.))
        .gap_1()
        .child(format!("{}×", self.waveforms.scale.factor()))
    })
    .on_click(cx.listener(|view, event: &gpui::ClickEvent, window, cx| {
      view.toggle_waveforms(event.modifiers().shift, window, cx)
    }))
  }
}

pub(super) fn fade_layer(
  r: FadeEnvelope,
  visible: Range<u64>,
  top: f32,
  shade: bool,
) -> impl IntoElement {
  canvas(
    |_, _, _| (),
    move |bounds, _, window, _| {
      let x = |ms| {
        bounds.left()
          + bounds.size.width * ((ms - visible.start) as f32 / (visible.end - visible.start) as f32)
      };
      // With waveforms hidden the title occupies the entire lane. Keep
      // the line under the text and leave the title background intact.
      let rise = if shade {
        (bounds.size.height - px(5.)).max(px(1.))
      } else {
        px(3.)
      };
      let y = |gain| bounds.bottom() - px(1.) - rise * gain;
      for (a, b, head) in [
        (r.start_ms, r.time(FadeEdge::In), true),
        (r.time(FadeEdge::Out), r.end_ms, false),
      ] {
        let start = visible.start.max(a);
        let end = visible.end.min(b);
        if end <= start {
          continue;
        }
        let level = |ms| {
          let fraction = (ms - a) as f32 / (b - a) as f32;
          if head { fraction } else { 1. - fraction }
        };
        let from = point(x(start), y(level(start)));
        let to = point(x(end), y(level(end)));
        if shade {
          let mut mask = PathBuilder::fill();
          mask.move_to(point(from.x, bounds.top()));
          mask.line_to(from);
          mask.line_to(to);
          mask.line_to(point(to.x, bounds.top()));
          mask.close();
          if let Ok(path) = mask.build() {
            window.paint_path(path, rgba(0x0a0814b0));
          }
        }
        let mut ramp = PathBuilder::stroke(px(1.5));
        ramp.move_to(from);
        ramp.line_to(to);
        if let Ok(path) = ramp.build() {
          window.paint_path(path, rgb(ACCENT));
        }
      }
    },
  )
  .absolute()
  .top(px(top))
  .left_0()
  .w_full()
  .bottom_0()
}

pub(super) fn audio_guide(text: String, x: f32, width: f32, height: f32, color: u32) -> Div {
  let size = (text.len() as f32 * 6.5 + 16.).min(width);
  let left = if x + 5. + size <= width {
    x + 5.
  } else {
    (x - size - 5.).max(0.)
  };
  div()
    .absolute()
    .inset_0()
    .child(
      div()
        .absolute()
        .left(px(x.clamp(0., width - 1.)))
        .w(px(1.))
        .top_0()
        .bottom_0()
        .bg(rgb(color)),
    )
    .child(
      div()
        .absolute()
        .bottom(px(height + 3.))
        .left(px(left))
        .h(px(19.))
        .max_w(px(size))
        .px_2()
        .rounded(px(3.))
        .bg(rgb(BASE))
        .flex()
        .items_center()
        .text_color(rgb(color))
        .text_size(px(11.))
        .child(text),
    )
}

pub(super) fn music_wave(peaks: Arc<Peaks>, source: Range<u64>) -> Div {
  music_wave_with_gain(peaks, source, |_| 1.)
}

/// Sample the displayed part of the clip in source time. The source
/// viewer keeps its raw waveform while A2 previews the changing envelope.
pub(super) fn music_wave_with_gain(
  peaks: Arc<Peaks>,
  source: Range<u64>,
  gain: impl Fn(f64) -> f64 + 'static,
) -> Div {
  div().relative().overflow_hidden().bg(rgb(0x292238)).child(
    canvas(
      |_, _, _| (),
      move |bounds, (), window, _| {
        let width = pixel_width(bounds);
        let step = (source.end - source.start) as f64 / width.max(1) as f64;
        let columns = peaks
          .columns(source.clone(), width, None)
          .enumerate()
          .take(if peaks.silent { 0 } else { width })
          .map(|(i, level)| {
            let level_gain = gain(source.start as f64 + (i as f64 + 0.5) * step);
            (i, level.scaled(level_gain))
          });
        paint_columns(
          columns,
          Palette::Music,
          WaveformScale::Normal,
          bounds,
          window,
        );
      },
    )
    .absolute()
    .size_full(),
  )
}

fn pixel_width(bounds: Bounds<Pixels>) -> usize {
  f32::from(bounds.size.width).round().max(0.) as usize
}

fn paint_columns(
  columns: impl Iterator<Item = (usize, peaks::Level)>,
  palette: Palette,
  zoom: WaveformScale,
  bounds: Bounds<Pixels>,
  window: &mut Window,
) {
  let width = pixel_width(bounds);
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
  let (centerline, outer, inner) = match palette {
    Palette::Source => (0x497c68, 0x53ad88, 0x98e7be),
    Palette::Background => (0x39564e, 0x3d8168, 0x6bb598),
    Palette::Music => (0x71658c, 0x9f88d5, 0xd8c3ff),
  };
  bar(0, width, 0.5, centerline);
  // Use the same scale across clips so changes in loudness remain visible.
  let scale = |level| zoom.height(level, height / 2. - 1.);
  for (x, level) in columns {
    if level.peak == 0 {
      continue;
    }
    bar(x, 1, scale(level.peak).max(0.5), outer);
    if level.rms > 0 {
      bar(x, 1, scale(level.rms).max(0.5), inner);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn visual_magnification_cycles_back_and_never_overflows_the_lane() {
    let normal = WaveformScale::Normal;
    assert_eq!(normal.next().next().next(), normal);
    assert_eq!(normal.height(512, 16.), 2.);
    assert_eq!(normal.next().height(512, 16.), 4.);
    assert_eq!(normal.next().next().height(512, 16.), 8.);
    assert_eq!(normal.next().next().height(32768, 16.), 16.);
    assert_eq!(normal.next().next().height(0, 16.), 0.);
  }

  #[test]
  fn repeated_placements_share_the_selected_and_visible_audio_read() {
    let mut placements = tape::Placements::default();
    let first = placements.push(0, Some("wide".into()));
    let second = placements.push(0, Some("close".into()));
    assert_ne!(first, second);
    let mut cache = Waveforms::default();
    assert_eq!(
      cache.next_source(&placements, second, vec![first], |_| true),
      Some(0)
    );
    cache.clips.insert(0, Audio::Absent);
    assert_eq!(
      cache.next_source(&placements, first, vec![second], |_| true),
      None
    );
    assert_eq!(
      cache.next_source(&placements, second, vec![first, 1], |_| true),
      Some(1)
    );
    cache.clips.insert(1, Audio::Absent);
    cache.clips.remove(&0);
    assert_eq!(
      cache.next_source(&placements, 1, vec![second], |_| true),
      Some(0)
    );
  }

  #[test]
  fn selecting_a_still_reads_only_visible_video_and_cancels_on_a_photo_only_view() {
    let mut placements = tape::Placements::default();
    let photo = placements.push(0, Some("title".into()));
    let other = placements.push(0, Some("end".into()));
    let video = placements.push(1, Some("middle".into()));
    let mut cache = Waveforms::default();
    let is_video = |source| source == 1;
    assert_eq!(
      cache.next_source(&placements, photo, vec![other, video], is_video),
      Some(1)
    );
    let cancelled = Arc::new(AtomicBool::new(false));
    cache.job = Some(Job {
      target: Target::Clip(1),
      cancelled: cancelled.clone(),
    });
    assert_eq!(
      cache.next_source(&placements, photo, vec![other], is_video),
      None
    );
    assert!(cancelled.load(Ordering::Relaxed));
  }

  #[test]
  fn selection_preempts_a_tape_read_without_starting_a_second_job() {
    let mut cache = Waveforms::default();
    assert_eq!(cache.next(2, &[0, 1, 2]), Some(2));
    cache.clips.insert(2, Audio::Absent);
    assert_eq!(cache.next(2, &[0, 1, 2]), Some(0));
    let cancelled = Arc::new(AtomicBool::new(false));
    cache.job = Some(Job {
      target: Target::Clip(0),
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
      target: Target::Clip(2),
      cancelled: cancelled.clone(),
    });
    cache.clear();
    assert!(cancelled.load(Ordering::Relaxed));
    assert!(cache.clips.is_empty());
  }
}
