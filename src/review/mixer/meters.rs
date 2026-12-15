use super::*;
use crate::{render::MeterWindow, timing::Timeline};
use std::{
  ops::Range,
  sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
  },
};

struct Input {
  timeline: Timeline,
  music: Option<music::MusicSettings>,
  root: Option<PathBuf>,
  enabled: bool,
  ready: bool,
}

impl Input {
  fn current(view: &Review) -> Self {
    Self {
      timeline: view.tape.timing().clone(),
      music: view.music.history_settings(),
      root: view.source_dir.clone(),
      enabled: view.tape.enabled,
      ready: view.music.ready_to_save(),
    }
  }

  fn matches(&self, view: &Review) -> bool {
    self.timeline.same_instance(view.tape.timing())
      && self.enabled == view.tape.enabled
      && self.root == view.source_dir
      && self.ready == view.music.ready_to_save()
      && self.music == view.music.history_settings()
  }
}

struct Job {
  range: Range<u64>,
  cancel: Arc<AtomicBool>,
}

impl Drop for Job {
  fn drop(&mut self) {
    self.cancel.store(true, Ordering::Relaxed);
  }
}

#[derive(Default)]
pub(in crate::review) struct Panel {
  pub(in crate::review) open: bool,
  input: Option<Input>,
  job: Option<Job>,
  window: Option<MeterWindow>,
  failure: Option<(Range<u64>, String)>,
  readout: Option<(u64, Faders, Peaks)>,
  held: Peaks,
}

fn covers(range: &Range<u64>, at: u64) -> bool {
  range.start <= (at + 1).saturating_sub(MeterWindow::PEAK_MS) && at < range.end
}

fn interval(at: u64, length: u64, reverse: bool) -> Range<u64> {
  let back = if reverse {
    MeterWindow::MAX_MS - 1250
  } else {
    1250
  };
  let start = at
    .saturating_sub(back)
    .min(length.saturating_sub(MeterWindow::MAX_MS));
  start..(start + MeterWindow::MAX_MS).min(length)
}

impl Panel {
  fn clear(&mut self) {
    if let Some(job) = &self.job {
      job.cancel.store(true, Ordering::Relaxed);
    }
    self.input = None;
    self.failure = None;
    self.window = None;
    self.readout = None;
    self.reset_peaks();
  }

  pub(in crate::review) fn reset_peaks(&mut self) {
    self.held = Peaks::default();
  }

  pub(in crate::review) fn pending(&self) -> bool {
    self.open && self.input.is_some() && self.job.is_some() && self.readout.is_none()
  }

  fn read(&mut self, at: u64, faders: Faders, dragging: bool) {
    if let Some(window) = &self.window {
      if !self
        .readout
        .is_some_and(|(time, values, _)| (time, values) == (at, faders))
      {
        self.readout = window
          .read(at, faders.tracks, faders.level(), faders.preview)
          .map(|v| (at, faders, v));
      }
      if !dragging && let Some((_, _, peak)) = self.readout {
        self.held.include(peak);
      }
    }
  }

  fn needs_window(&self, at: u64, length: u64, rate: f32) -> bool {
    if self
      .failure
      .as_ref()
      .is_some_and(|(range, _)| covers(range, at))
    {
      return false;
    }
    self.window.as_ref().is_none_or(|window| {
      let range = &window.range;
      !covers(range, at)
        || (rate > 0. && range.end < length && range.end - at < 1600)
        || (rate < 0. && range.start > 0 && at - range.start < 1600)
    })
  }
}

impl Review {
  pub(super) fn readings(&self) -> (Option<Peaks>, Peaks, Option<&str>) {
    let panel = &self.studio.mixer;
    if !self.mixer_visible() || !panel.input.as_ref().is_some_and(|i| i.matches(self)) {
      return (None, Peaks::default(), None);
    }
    let at = self.meter_time();
    let peak = panel
      .readout
      .filter(|&(time, faders, _)| time == at && faders == self.faders())
      .map(|(_, _, peak)| peak);
    let failure = panel
      .failure
      .as_ref()
      .filter(|(r, _)| covers(r, at))
      .map(|(_, e)| e.as_str());
    // Show overloads while dragging without polluting the kept peaks if
    // the user cancels the gesture.
    let mut held = panel.held;
    if let Some(p) = peak
      && (self.tape.mixer_drag.is_some() || self.faders().preview.is_some())
    {
      held.include(p);
    }
    (peak, held, failure)
  }

  /// Keep at most one forward reader alive, including while rapidly scrubbing.
  /// Prefetch an overlapping window before reaching either edge during play.
  pub(in crate::review) fn request_meters(&mut self, cx: &mut Context<Self>) {
    if !self.mixer_visible() || self.loading || self.music.loading() {
      self.studio.mixer.clear();
      return;
    }
    let at = self.meter_time();
    let duration = self.tape_duration();
    let rate = self.transport_rate();
    if !self
      .studio
      .mixer
      .input
      .as_ref()
      .is_some_and(|i| i.matches(self))
    {
      self.studio.mixer.clear();
      self.studio.mixer.input = Some(Input::current(self));
    }
    let faders = self.faders();
    let panel = &mut self.studio.mixer;
    panel.read(
      at,
      faders,
      self.tape.mixer_drag.is_some() || faders.preview.is_some(),
    );
    if let Some(job) = &panel.job {
      if !covers(&job.range, at) {
        job.cancel.store(true, Ordering::Relaxed);
      }
      return;
    }
    if !panel.needs_window(at, duration, rate) {
      return;
    }

    let range = interval(at, duration, rate < 0.);
    let plan = match self.render_plan(None, true) {
      Ok(plan) => plan,
      Err(e) => {
        self.studio.mixer.failure = Some((range, e));
        return;
      }
    };
    let cancel = Arc::new(AtomicBool::new(false));
    self.studio.mixer.job = Some(Job {
      range: range.clone(),
      cancel: cancel.clone(),
    });
    let task = cx.background_spawn(async move { MeterWindow::decode(plan, range, &cancel) });
    cx.spawn(async move |view, cx| {
      let result = task.await;
      let _ = view.update(cx, |view, cx| {
        let panel = &mut view.studio.mixer;
        if let Some(job) = panel.job.take()
          && !job.cancel.load(Ordering::Relaxed)
        {
          match result {
            Ok(window) => {
              panel.window = Some(window);
              panel.failure = None;
            }
            Err(e) => panel.failure = Some((job.range.clone(), e)),
          }
        }
        view.request_meters(cx);
        cx.notify();
      });
    })
    .detach();
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn mixer_windows_cover_the_displayed_sample_in_both_directions() {
    for length in [1, 79, 1900, 6000, 6200, 87_000] {
      for at in [0, length / 2, length - 1] {
        for reverse in [true, false] {
          let r = interval(at, length, reverse);
          assert!(covers(&r, at) && r.end <= length && r.end - r.start <= MeterWindow::MAX_MS);
          assert!(r.start == 0 || at - r.start > 1600 || !reverse);
          assert!(r.end == length || r.end - at > 1600 || reverse);
        }
      }
    }
  }
}
