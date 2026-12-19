//! Bounded checks of the picture on the left of the layer comparison.
//! The viewer and the agent can inspect different inputs at the same time.
mod neighbors;
mod query;
mod strip;
use super::*;
use crate::render::{
  clock::{frame_at, frame_start},
  continuity::{self, Report},
};
use std::{
  ops::Range,
  sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
  },
};

const MAX_FRAMES: u64 = 10 * crate::render::FPS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
  Alpha,
  Continuity,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Span {
  /// The graph covers a page. A few additional samples on either side
  /// let the detector judge an event that straddles two pages.
  frames: Range<u64>,
  samples: Range<u64>,
  end_ms: u64,
  clipped: bool,
  next_ms: Option<u64>,
}

impl Span {
  fn at(range: Range<u64>, at: u64, mode: Mode) -> Option<Self> {
    if !range.contains(&at) {
      return None;
    }
    let start = range.start;
    let end = range.end;
    // Sample the same instants as full-sequence export.
    let initial = frame_at(start);
    let first = initial + u64::from(frame_start(initial) < start);
    let limit = frame_at(end - 1) + 1;
    let count = limit.checked_sub(first).filter(|n| *n != 0)?;
    let clipped = count > MAX_FRAMES;
    let (frames, samples, next_ms) = if !clipped {
      (first..limit, first..limit, None)
    } else {
      let pad = if mode == Mode::Alpha {
        1
      } else {
        continuity::CONTEXT
      };
      let pages = count.div_ceil(MAX_FRAMES - pad * 2);
      let size = count.div_ceil(pages);
      let left = first + frame_at(at).saturating_sub(first) / size * size;
      let right = (left + size).min(limit);
      let samples = left.saturating_sub(pad).max(first)..(right + pad).min(limit);
      // Keep the original overlap on the alpha strip. For continuity,
      // each event belongs to the page containing its first changed frame.
      let frames = if mode == Mode::Alpha {
        samples.clone()
      } else {
        left..right
      };
      (frames, samples, (right < limit).then(|| frame_start(right)))
    };
    Some(Self {
      end_ms: end.min(frame_start(frames.end)),
      frames,
      samples,
      clipped,
      next_ms,
    })
  }

  fn visible(&self) -> Range<usize> {
    let start = self.frames.start - self.samples.start;
    start as usize..(self.frames.end - self.samples.start) as usize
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

  fn sample_time(&self, index: usize) -> u64 {
    frame_start(self.samples.start + index as u64)
  }
}

struct Readings {
  values: Vec<f32>,
  markers: Vec<Range<usize>>,
  report: Option<Report>,
}

impl Readings {
  fn alpha(values: Vec<f32>) -> Self {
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
    Self {
      values,
      markers: gaps,
      report: None,
    }
  }

  fn continuity(mut report: Report, span: &Span) -> Self {
    let visible = span.visible();
    report
      .changes
      .retain(|change| visible.contains(&change.frames.start));
    let markers = report
      .changes
      .iter()
      .map(|change| {
        (change.frames.start - visible.start)..(change.frames.end.min(visible.end) - visible.start)
      })
      .collect();
    Self {
      values: report.mean[visible].to_vec(),
      markers,
      report: Some(report),
    }
  }

  fn marker(&self, index: usize, forward: bool) -> Option<usize> {
    let range = if forward {
      self
        .markers
        .iter()
        .find(|r| r.start > index)
        .or_else(|| self.markers.first())
    } else {
      self
        .markers
        .iter()
        .rev()
        .find(|r| r.end <= index)
        .or_else(|| self.markers.last())
    };
    range.map(|r| r.start)
  }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Subject {
  Placement(String),
  Primary(String),
}

struct Target {
  subject: Subject,
  picture: Arc<()>,
  mode: Mode,
  span: Span,
}

impl Target {
  fn new(
    tape: &tape::SourceTape,
    subject: Subject,
    range: Range<u64>,
    at: u64,
    mode: Mode,
  ) -> Option<Self> {
    Some(Self {
      subject,
      picture: tape.picture_token().clone(),
      mode,
      span: Span::at(range, at, mode)?,
    })
  }

  fn same(&self, other: &Target) -> bool {
    Arc::ptr_eq(&self.picture, &other.picture)
      && self.subject == other.subject
      && self.mode == other.mode
      && self.span == other.span
  }
}

struct Scan {
  target: Target,
  cancel: Arc<AtomicBool>,
  result: Option<Result<Readings, String>>,
}

impl Drop for Scan {
  fn drop(&mut self) {
    self.cancel.store(true, Ordering::Release);
  }
}

#[derive(Default)]
pub(in crate::review) struct Inspections {
  visible: Option<Scan>,
  agent: Option<Scan>,
}

impl Review {
  fn input_target(&self) -> Option<Target> {
    if self.mesh.is_some()
      || self.tape.layers.pin_preview.is_some()
      || self.tape.layers.contribution
    {
      return None;
    }
    let mode = if self.tape.layers.continuity {
      Mode::Continuity
    } else if self.show_layer_alpha() {
      Mode::Alpha
    } else {
      return None;
    };
    let track = self.layer_comparison()?;
    let at = self.scene_time();
    if track == "primary" {
      let timing = self.tape.timing();
      let (row, _) = timing.at(at)?;
      let id = self.shot_id(*self.visible.get(row)?);
      return Target::new(
        &self.tape,
        Subject::Primary(id.into()),
        timing.dominant_range(row),
        at,
        mode,
      );
    }
    let p = self
      .tape
      .recipe
      .scene
      .as_ref()?
      .tracks
      .iter()
      .find(|t| t.id == track)?
      .at(at)?;
    if !self.moving_input(p, mode) {
      return None;
    }
    Target::new(
      &self.tape,
      Subject::Placement(p.id.clone()),
      p.start_ms..p.end_ms.min(self.tape.duration()),
      at,
      mode,
    )
  }

  fn moving_input(&self, p: &Placement, mode: Mode) -> bool {
    match &p.source {
      Source::Clip { .. } => self
        .layer_clip_row(&p.source)
        .is_none_or(|i| self.library.clips[i].image_sha256.is_none()),
      Source::Frames { files, .. } => files.len() > 1,
      Source::Animation { animation } => animation.frames > 1,
      Source::Sequence { .. } => mode == Mode::Continuity,
      _ => false,
    }
  }

  fn scan_for(&self, target: &Target) -> Option<&Scan> {
    self
      .inspections
      .visible
      .as_ref()
      .filter(|s| s.target.same(target))
  }

  pub(in crate::review) fn request_input_scan(&mut self, cx: &mut Context<Self>) {
    let Some(target) = self.input_target() else {
      self.inspections.visible = None;
      return;
    };
    if let Some(active) = self.scan_for(&target)
      && (active.result.is_some() || !self.snapshot.playing)
    {
      return;
    }
    self.inspections.visible = None;
    // A completed plot can stay visible. Release a busy decoder on play.
    if self.snapshot.playing {
      return;
    }
    self.launch_scan(target, None, false, cx)
  }

  fn launch_scan(
    &mut self,
    target: Target,
    parked: Option<&str>,
    agent: bool,
    cx: &mut Context<Self>,
  ) {
    let tape = self.edit_view(parked).tape;
    let input = match &target.subject {
      Subject::Placement(id) => tape
        .recipe
        .scene
        .as_deref()
        .and_then(|stage| stage.entries().find(|p| p.id == *id))
        .and_then(|p| self.bound_input(tape, p))
        .map(|i| Input::Layer(Box::new(i)))
        .ok_or_else(|| "Input unavailable".to_owned()),
      Subject::Primary(_) => self
        .render_plan(parked, false)
        .map(|p| Input::Primary(Box::new(p))),
    };
    let span = target.span.clone();
    let mode = target.mode;
    let cancel = Arc::new(AtomicBool::new(false));
    let scan = Some(Scan {
      target,
      cancel: cancel.clone(),
      result: None,
    });
    if agent {
      self.inspections.agent = scan
    } else {
      self.inspections.visible = scan
    }
    let stop = cancel.clone();
    let task = cx.background_spawn(async move {
      let mut result = input?.read(mode, span, &stop)?;
      // Only the visible strip can use neighboring pictures after analysis.
      if agent && let Some(report) = &mut result.report {
        report.pictures.clear();
      }
      Ok(result)
    });
    cx.spawn(async move |view, cx| {
      let result = task.await;
      let _ = view.update(cx, |v, cx| {
        let slot = if agent {
          &mut v.inspections.agent
        } else {
          &mut v.inspections.visible
        };
        if let Some(active) = slot
          && Arc::ptr_eq(&cancel, &active.cancel)
        {
          active.result = Some(result);
          if !agent {
            cx.notify();
          }
        }
      });
    })
    .detach();
  }
}

enum Input {
  Primary(Box<crate::render::Plan>),
  Layer(Box<crate::render::LayerInput>),
}

impl Input {
  fn read(self, mode: Mode, span: Span, stop: &AtomicBool) -> Result<Readings, String> {
    let frames = span.samples.clone();
    let report = match self {
      Input::Layer(input) if mode == Mode::Alpha => {
        return input.alpha_coverage(frames, stop).map(Readings::alpha);
      }
      Input::Layer(input) => Report::layer(*input, frames, stop)?,
      Input::Primary(plan) => Report::primary(*plan, frames, stop)?,
    };
    Ok(Readings::continuity(report, &span))
  }
}

#[cfg(test)]
mod tests;
