//! Timeline playback resolution is a local viewing preference. It is never
//! part of a render plan, a recipe or a saved sequence.
use super::*;
use std::sync::Arc;
mod view;

impl PlaybackResolution {
  pub(super) fn still_width(self) -> u32 {
    if self == Self::Auto {
      1280
    } else {
      render::DEFAULT_EXPORT_WIDTH
    }
  }

  pub(super) fn width(self, rate: f32, paired: bool) -> u32 {
    if rate == 0. {
      return self.still_width();
    }
    match self {
      Self::Auto if paired || rate < 0. => 640,
      Self::Auto | Self::Half => render::DEFAULT_EXPORT_WIDTH / 2,
      Self::Full => render::DEFAULT_EXPORT_WIDTH,
      Self::Quarter => render::DEFAULT_EXPORT_WIDTH / 4,
    }
  }
}

// Keep a short loop, streamed queue and reverse decode block bounded in
// bytes. A full-resolution comparison costs eight times a 960-wide frame.
#[derive(Clone, Copy)]
pub(super) struct FrameBudget(usize);

impl FrameBudget {
  pub(super) fn new(width: u32, paired: bool) -> Self {
    let width = width as usize;
    Self(width * (width * 9 / 16) * 4 * if paired { 2 } else { 1 })
  }

  fn capacity(self, mib: usize) -> usize {
    (mib * 1024 * 1024 / self.0).max(1)
  }

  pub(super) fn paused_pairs(self) -> usize {
    self.capacity(32).min(4)
  }

  pub(super) fn queue_len(self, streaming: bool) -> usize {
    self
      .capacity(64)
      .min(if streaming { render::FPS as usize } else { 6 })
  }

  pub(super) fn replay_spare(self, span: &Range<u64>) -> Option<usize> {
    use render::clock::frame_at;
    if span.is_empty() {
      return None;
    }
    let frames = frame_at(span.end - 1) - frame_at(span.start) + 1;
    let bytes = self.0.checked_mul(usize::try_from(frames).ok()?)?;
    (96 * 1024 * 1024_usize).checked_sub(bytes)
  }

  pub(super) fn reverse_frames(self) -> u64 {
    (self.capacity(64) as u64).min(render::FPS / 2)
  }
}

impl Review {
  fn paired_preview(&self) -> bool {
    self.paired_versions()
      || self.layer_comparison().is_some()
      || self.output_comparison().is_some()
      || self.monitor_lens(1.).is_some()
  }

  pub(super) fn timeline_resolution(&self) -> PlaybackResolution {
    if self.preview.is_some() {
      self.studio.playback_resolution
    } else {
      PlaybackResolution::Auto
    }
  }

  // Keep the exact held frame on screen while the sharper still arrives.
  // Changing the quality of a stopped image must not erase the last run.
  pub(super) fn refresh_paused_frame(&mut self, time: u64, cx: &mut Context<Self>) {
    let report = self
      .studio
      .monitor
      .as_mut()
      .map(|m| std::mem::take(&mut m.report));
    self.open_monitor(time, 0., cx);
    if let (Some(m), Some(report)) = (&mut self.studio.monitor, report)
      && report.cadence.is_some()
    {
      m.report = report;
    }
  }

  pub(in crate::review) fn set_playback_resolution(
    &mut self,
    resolution: PlaybackResolution,
    cx: &mut Context<Self>,
  ) {
    let old = self.studio.playback_resolution;
    if old == resolution || self.preview.is_none() {
      return;
    }
    let time = self.tape_position();
    let rate = if self.studio.deferred_play {
      1.
    } else {
      self.transport_rate()
    };
    self.studio.playback_resolution = resolution;
    // The trim viewer owns two native players and possibly unsaved edge
    // proposals. The timeline monitor will pick up this setting on return.
    if self.comparison.active() {
      cx.notify();
      return;
    }
    if self.use_monitor() {
      if rate == 0. {
        if self.studio.monitor.is_none() || old.still_width() != resolution.still_width() {
          self.refresh_paused_frame(time, cx);
        }
      } else if self.studio.monitor.as_ref().is_none_or(|m| {
        // A running view switch keeps the current decoder. Its real
        // size can differ from the one we would choose for a new pass.
        m.report.width != resolution.width(rate, self.paired_preview())
      }) {
        self.open_monitor(time, rate, cx);
      }
    } else if self.studio.monitor.is_some() {
      self.seek_tape(time, rate, cx);
    }
    cx.notify();
  }

  // Only a paused pass has a stable target. A normal seek clears the
  // statistics, so this location cannot outlive the edit it describes.
  fn preview_gap_target(&self) -> Option<u64> {
    let m = self.studio.monitor.as_ref()?;
    if self.preview.is_none()
      || m.rate != 0.
      || m.pending
      || m.failed.is_some()
      || self.studio.deferred_play
      || self.comparison.active()
      || self.tape.dragging()
      || self.scrub.is_some()
      || self.dragged_mark().is_some()
      || self.notes.composing()
    {
      return None;
    }
    m.report
      .cadence
      .as_ref()?
      .gap_after_ms
      .filter(|&t| t < self.tape_duration())
  }

  pub(in crate::review) fn seek_playback_gap(
    &mut self,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let at = self
      .preview_gap_target()
      .ok_or("Pause an effects preview after at least two pictures to inspect its longest gap.")?;
    self.clear_monitor_audition();
    self.refresh_paused_frame(at, cx);
    Ok(())
  }

  pub(in crate::review) fn playback_preview(&self) -> Option<serde_json::Value> {
    self.preview.as_ref()?;
    let monitor = self.studio.monitor.as_ref();
    let size = |image: &Arc<gpui::RenderImage>| {
      let size = image.size(0);
      [size.width.0, size.height.0]
    };
    let resolution = self.timeline_resolution();
    let paired = self.paired_preview();
    Some(serde_json::json!({
      "kind":if self.comparison.active() { "cut" } else if monitor.is_some() { "monitor" } else { "native" },
      "resolution":resolution,
      "gap_target_ms":self.preview_gap_target(),
      "forward_width":resolution.width(1., paired),
      "reverse_width":resolution.width(-1., paired),
      "still_width":resolution.still_width(),
      "image":monitor.and_then(|m| m.image.as_ref()).map(size),
      "reference_image":monitor.and_then(|m| m.other_image.as_ref()).map(size),
    }))
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use PlaybackResolution::*;

  #[test]
  fn proxies_scale_both_dimensions_and_keep_the_same_still() {
    assert_eq!(Auto.width(0., false), 1280);
    assert_eq!(Auto.width(1., false), 960);
    assert_eq!(Auto.width(-1., false), 640);
    assert_eq!(Auto.width(1., true), 640);
    for (mode, width) in [(Full, 1920), (Half, 960), (Quarter, 480)] {
      for paired in [true, false] {
        assert_eq!(mode.width(0., paired), 1920);
        for rate in [-2., -1., 1., 4.] {
          assert_eq!(mode.width(rate, paired), width);
        }
      }
    }
  }

  #[test]
  fn paired_queues_and_short_loops_observe_the_frame_budget() {
    for width in [480, 640, 960, 1920] {
      for paired in [true, false] {
        let b = FrameBudget::new(width, paired);
        for n in [
          b.queue_len(false),
          b.queue_len(true),
          b.reverse_frames() as usize,
        ] {
          assert!(n > 0 && b.0 * n <= 64 * 1024 * 1024);
        }
      }
    }
    assert_eq!(FrameBudget::new(1280, true).paused_pairs(), 4);
    assert_eq!(FrameBudget::new(1920, true).paused_pairs(), 2);
    assert!(
      FrameBudget::new(960, false)
        .replay_spare(&(313..1813))
        .is_some()
    );
    let full = FrameBudget::new(1920, true);
    assert_eq!(full.replay_spare(&(313..1813)), None);
    assert_eq!(
      full.replay_spare(&(0..200)),
      Some(96 * 1024 * 1024 - 6 * full.0)
    );
    assert_eq!(full.replay_spare(&(1..201)), None);
    assert_eq!(full.replay_spare(&(77..77)), None);
  }
}
