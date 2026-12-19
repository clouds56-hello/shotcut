//! A bounded, read-only inspection of the isolated input. The measurement
//! belongs to a particular binding and its clock, never to the saved scene.
mod strip;
use super::*;
use crate::render::clock::{frame_at, frame_start};
use std::{
  ops::Range,
  sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
  },
};

const MAX_FRAMES: u64 = 10 * crate::render::FPS;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Span {
  frames: Range<u64>,
  end_ms: u64,
  clipped: bool,
}

impl Span {
  fn at(start: u64, end: u64, at: u64) -> Option<Self> {
    if !(start..end).contains(&at) {
      return None;
    }
    // The first frame overlapping the placement may start *before* it.
    // Show only frames that the full Program export would sample.
    let initial = frame_at(start);
    let first = initial + u64::from(frame_start(initial) < start);
    let limit = frame_at(end - 1) + 1;
    if first >= limit {
      return None;
    }
    let count = limit - first;
    let frames = if count <= MAX_FRAMES {
      first..limit
    } else {
      // Include one neighboring sample at each seam. A one-frame dropout
      // remains bracketed even on the very first frame of a new interval.
      let pages = count.div_ceil(MAX_FRAMES - 2);
      let size = count.div_ceil(pages);
      let left = first + frame_at(at).saturating_sub(first) / size * size;
      left.saturating_sub(1).max(first)..(left + size + 1).min(limit)
    };
    Some(Self {
      end_ms: end.min(frame_start(frames.end)),
      frames,
      clipped: count > MAX_FRAMES,
    })
  }

  fn index(&self, ms: u64) -> Option<usize> {
    let n = frame_at(ms);
    self
      .frames
      .contains(&n)
      .then(|| (n - self.frames.start) as usize)
  }

  fn time(&self, index: usize) -> u64 {
    frame_start(self.frames.start + index as u64)
  }
}

struct Readings {
  values: Vec<f32>,
  gaps: Vec<Range<usize>>,
}

impl Readings {
  fn new(values: Vec<f32>) -> Self {
    // Black at either boundary may be a fade or an incomplete observation.
    // Only mark intervals bounded by a visible frame on both sides.
    let mut gaps = Vec::new();
    let mut start = None;
    for (i, &value) in values.iter().enumerate() {
      if value == 0. {
        start.get_or_insert(i);
      } else if let Some(left) = start.take()
        && left != 0
      {
        gaps.push(left..i);
      }
    }
    Self { values, gaps }
  }

  fn gap(&self, index: usize, forward: bool) -> Option<usize> {
    let range = if forward {
      self
        .gaps
        .iter()
        .find(|r| r.start > index)
        .or_else(|| self.gaps.first())
    } else {
      self
        .gaps
        .iter()
        .rev()
        .find(|r| r.end <= index)
        .or_else(|| self.gaps.last())
    };
    range.map(|r| r.start)
  }
}

struct Target {
  placement: String,
  key: Arc<str>,
  span: Span,
}

pub(in crate::review) struct AlphaScan {
  target: Target,
  cancel: Arc<AtomicBool>,
  result: Option<Result<Readings, String>>,
}

impl Drop for AlphaScan {
  fn drop(&mut self) {
    self.cancel.store(true, Ordering::Release);
  }
}

impl Review {
  fn alpha_placement(&self) -> Option<&Placement> {
    if self.mesh.is_some() || !self.show_layer_alpha() {
      return None;
    }
    let track = self.layer_comparison()?;
    let stage = self.tape.recipe.scene.as_ref()?;
    let p = stage
      .tracks
      .iter()
      .find(|t| t.id == track)?
      .at(self.scene_time())?;
    match &p.source {
      Source::Clip { .. }
        if self
          .layer_clip_row(&p.source)
          .is_none_or(|i| self.library.clips[i].image_sha256.is_none()) =>
      {
        Some(p)
      }
      Source::Frames { files, .. } if files.len() > 1 => Some(p),
      Source::Animation { animation } if animation.frames > 1 => Some(p),
      _ => None,
    }
  }

  fn alpha_target(&self) -> Option<Target> {
    let p = self.alpha_placement()?;
    let span = Span::at(
      p.start_ms,
      p.end_ms.min(self.tape.duration()),
      self.scene_time(),
    )?;
    Some(Target {
      placement: p.id.clone(),
      key: self.layer_poster_key(p),
      span,
    })
  }

  fn scan_for(&self, target: &Target) -> Option<&AlphaScan> {
    let scan = self.alpha_scan.as_ref()?;
    // Poster keys live on one selection and are replaced on refresh. Use
    // identity as well as the range so two tabs with equal IDs never mix.
    (Arc::ptr_eq(&scan.target.key, &target.key) && scan.target.span == target.span).then_some(scan)
  }

  pub(in crate::review) fn request_layer_alpha(&mut self, cx: &mut Context<Self>) {
    let Some(target) = self.alpha_target() else {
      self.alpha_scan = None;
      return;
    };
    if let Some(active) = self.scan_for(&target)
      && (active.result.is_some() || !self.snapshot.playing)
    {
      return;
    }
    self.alpha_scan = None;
    // Keep an existing result on play. Start new work only when paused.
    if self.snapshot.playing {
      return;
    }
    let input = self.alpha_placement().and_then(|p| self.layer_input(p));
    let frames = target.span.frames.clone();
    let cancel = Arc::new(AtomicBool::new(false));
    self.alpha_scan = Some(AlphaScan {
      target,
      cancel: cancel.clone(),
      result: None,
    });
    let stop = cancel.clone();
    let task = cx.background_spawn(async move {
      input
        .ok_or_else(|| "Input unavailable".to_owned())?
        .alpha_coverage(frames, &stop)
        .map(Readings::new)
    });
    cx.spawn(async move |view, cx| {
      let result = task.await;
      let _ = view.update(cx, |v, cx| {
        if let Some(active) = &mut v.alpha_scan
          && Arc::ptr_eq(&cancel, &active.cancel)
        {
          active.result = Some(result);
          cx.notify();
        }
      });
    })
    .detach();
  }

  pub(in crate::review) fn layer_alpha_state(&self) -> Value {
    let Some(target) = self.alpha_target() else {
      return Value::Null;
    };
    let span = &target.span;
    let mut state = json!({
      "placement_id":target.placement,
      "start_ms":span.time(0),
      "end_ms":span.end_ms,
      "frame_count":span.frames.end-span.frames.start,
      "partial":span.clipped
    });
    match self.scan_for(&target).and_then(|s| s.result.as_ref()) {
      None => {
        state["status"] = json!(if self.snapshot.playing {
          "deferred"
        } else {
          "scanning"
        })
      }
      Some(Err(_)) => state["status"] = json!("unavailable"),
      Some(Ok(data)) => {
        let index = span.index(self.scene_time());
        state["status"] = json!("ready");
        state["sample_ms"] = json!(index.map(|i| span.time(i)));
        state["coverage"] = json!(index.map(|i| data.values[i]));
        state["fully_transparent"] = json!(data.values.iter().all(|&v| v == 0.));
        state["gaps"] = json!(
          data
            .gaps
            .iter()
            .map(|r| json!({
              "start_ms":span.time(r.start),
              "end_ms":span.time(r.end)
            }))
            .collect::<Vec<_>>()
        );
      }
    }
    state
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn sample_only_output_frames_inside_the_placement() {
    let span = Span::at(14, 244, 20).unwrap();
    assert_eq!(span.frames, 1..8);
    assert_eq!(span.end_ms, 244);
    assert_eq!(span.index(20), None);
    assert_eq!(span.index(33), Some(0));
    assert_eq!(span.index(243), Some(6));
    assert!(Span::at(14, 33, 22).is_none());
    assert!(Span::at(66, 83, 83).is_none());
    assert_eq!(Span::at(66, 83, 67).unwrap().frames, 2..3);
  }

  #[test]
  fn neighboring_frames_bracket_dropouts_even_across_scan_boundaries() {
    for total in [
      2,
      MAX_FRAMES - 1,
      MAX_FRAMES,
      MAX_FRAMES + 1,
      MAX_FRAMES * 2,
      MAX_FRAMES * 10 + 17,
    ] {
      let start = frame_start(7);
      let end = frame_start(7 + total);
      for n in 7..7 + total {
        let s = Span::at(start, end, frame_start(n)).unwrap();
        assert_eq!(s.clipped, total > MAX_FRAMES);
        assert!(s.frames.end - s.frames.start <= MAX_FRAMES);
        assert!(s.frames.start >= 7 && s.frames.end <= 7 + total);
        assert!(s.frames.contains(&n));
        if n > 7 {
          assert!(s.frames.contains(&(n - 1)))
        }
        if n + 1 < 7 + total {
          assert!(s.frames.contains(&(n + 1)))
        }
      }
    }
  }

  #[test]
  fn isolated_holes_are_distinct_from_fades_empty_inputs_and_faint_ink() {
    let a = Readings::new(vec![0.0, 0.0, 0.001, 0.1, 0.0, 0.7, 0.0, 0.0, 1.0, 0.0]);
    assert_eq!(a.gaps, [4..5, 6..8]);
    assert_eq!(a.gap(7, true), Some(4));
    assert_eq!(a.gap(7, false), Some(4));
    assert_eq!(a.gap(3, false), Some(6));
    assert_eq!(Readings::new(vec![0.; 15]).gap(0, true), None);
    assert_eq!(
      Readings::new(vec![0., 0.1, 0.5, 1., 0.005, 0.]).gap(2, false),
      None
    );
  }
}
