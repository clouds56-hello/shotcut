//! Shared output clock for editing, playback and rendering. Ranges are half-open.
//! Times are in milliseconds, measured from the start of the file or timeline.

mod boundaries;
pub(crate) use boundaries::{Boundaries, Boundary};
mod transition_curve;
pub(crate) use transition_curve::TransitionCurve;
mod edit;
mod handles;
pub(crate) use edit::Limits;
pub(crate) use edit::{EditPoint, TransitionPosition};
pub(crate) use handles::{Alignment, Media};
mod speed;
mod trim;
pub(crate) use trim::{Handles, TrimPlan};
#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};
use speed::Curve;
use std::{ops::Range, sync::Arc};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Speed {
  pub rate: f64,
  pub keyframes: Vec<SpeedKey>,
}

impl Default for Speed {
  fn default() -> Self {
    Self {
      rate: 1.,
      keyframes: Vec::new(),
    }
  }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpeedKey {
  /// Absolute timestamp in the original source file, independent of the trim.
  pub source_ms: u64,
  #[serde(default = "normal_rate")]
  pub rate: f64,
  /// Output time to hold this image before moving on.
  #[serde(default)]
  pub hold_ms: u64,
}

fn normal_rate() -> f64 {
  1.
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransitionKind {
  #[default]
  Cut,
  Dissolve,
  Fade,
  Whip,
  Blur,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transition {
  pub kind: TransitionKind,
  #[serde(default, skip_serializing_if = "Alignment::is_overlap")]
  pub alignment: Alignment,
  #[serde(default, skip_serializing_if = "TransitionCurve::is_linear")]
  pub curve: TransitionCurve,
  #[serde(default)]
  pub duration_ms: u64,
}

impl Transition {
  pub fn validate(&self) -> Result<(), String> {
    match (self.kind, self.duration_ms) {
      (TransitionKind::Cut, 0) if !self.alignment.is_overlap() => {
        Err("Choose a transition type before setting alignment.".into())
      }
      (TransitionKind::Cut, 0) if !self.curve.is_linear() => {
        Err("Choose a transition type before setting a video curve.".into())
      }
      (TransitionKind::Cut, 0) => Ok(()),
      (TransitionKind::Cut, _) => Err("A cut must have zero duration.".into()),
      (_, 0) => Err("A transition needs a positive duration_ms.".into()),
      (_, 1) if self.alignment == Alignment::Center => {
        Err("A centered transition needs at least 1 ms on each side of the cut.".into())
      }
      _ => Ok(()),
    }
  }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
  pub row: usize,
  pub source_ms: f64,
  pub frozen: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
  pub first: Point,
  pub second: Option<Point>,
  pub kind: TransitionKind,
  pub curve: TransitionCurve,
  /// Linear fraction for input selection and A1. Only video is eased.
  pub progress: f64,
}

impl Sample {
  pub fn video_progress(self) -> f64 {
    self.curve.at(self.progress)
  }
}

#[derive(Clone, Debug, Default)]
pub struct Timeline {
  rows: Arc<[ShotTime]>,
}

// Cache keys use the edit decisions, excluding derived floating-point values.
impl Serialize for Timeline {
  fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(
      self
        .rows
        .iter()
        .map(|shot| (&shot.source, &shot.speed, shot.outgoing)),
    )
  }
}

#[derive(Clone, Debug)]
struct ShotTime {
  body: Range<u64>,
  media: Media,
  start_ms: u64,
  end_ms: u64,
  join_ms: u64,
  source: Range<u64>,
  speed: Speed,
  curve: Curve,
  outgoing: Transition,
}

impl ShotTime {
  fn point(&self, row: usize, t: f64) -> Point {
    let (source_ms, frozen) = if let Some(source) = self.handle_source(t) {
      (source, false)
    } else if t >= self.body.end as f64 {
      (self.source.end as f64, false)
    } else {
      let elapsed = (t - self.body.start as f64).max(0.);
      let (offset, frozen) = self.curve.sample(elapsed);
      // Output duration is rounded only once per shot. Never deliver a frame
      // from beyond the trim during the remaining fraction of a millisecond.
      let source_ms = (self.source.start as f64 + offset).min((self.source.end as f64).next_down());
      (source_ms, frozen)
    };
    Point {
      row,
      source_ms,
      frozen,
    }
  }

  fn source_ms(&self, t: u64) -> u64 {
    if let Some(source) = self.handle_source(t as f64) {
      let ms = source.round() as u64;
      if let Media::Video { end, .. } = self.media
        && t < self.end_ms
      {
        return ms.min(end - 1);
      }
      return ms;
    }
    if t >= self.body.end {
      return self.source.end;
    }
    let elapsed = t.saturating_sub(self.body.start);
    // The integer path also keeps source offsets exact for very large files.
    let offset = self.curve.source_ms(elapsed);
    self
      .source
      .start
      .saturating_add(offset)
      .min(self.source.end - 1)
  }

  fn position(&self, source_ms: u64) -> u64 {
    if let Some(time) = self.handle_position(source_ms) {
      return time;
    }
    if source_ms >= self.source.end {
      return self.body.end;
    }
    let offset = source_ms.saturating_sub(self.source.start);
    let elapsed = self.curve.position(offset);
    let t = self.body.start.saturating_add(elapsed);
    if self.curve.is_identity() {
      t
    } else {
      t.min(self.body.end.saturating_sub(1))
    }
  }
}

impl Timeline {
  /// Rebuilding a placement map creates a fresh timeline. Clones made for
  /// background readers share the original allocation until the next edit.
  pub(crate) fn same_instance(&self, other: &Self) -> bool {
    Arc::ptr_eq(&self.rows, &other.rows)
  }

  #[cfg(test)]
  pub fn new(
    shots: impl IntoIterator<Item = (Range<u64>, Speed, Transition)>,
  ) -> Result<Self, String> {
    Self::with_media(
      shots
        .into_iter()
        .map(|(source, speed, transition)| (source, speed, transition, Media::Unlinked)),
    )
  }

  pub(crate) fn with_media(
    shots: impl IntoIterator<Item = (Range<u64>, Speed, Transition, Media)>,
  ) -> Result<Self, String> {
    let mut rows = Vec::new();
    let mut cut = 0_u64;
    let mut incoming = Transition::default();
    for (row, (source, speed, outgoing, media)) in shots.into_iter().enumerate() {
      let error = |reason: String| format!("Shot {}. {reason}", row + 1);
      if source.is_empty() {
        return Err(error("The source range is empty.".into()));
      }
      if let Media::Video { start, end } = media
        && (source.start < start || source.end > end)
      {
        return Err(error("The trim lies outside the clip.".into()));
      }
      outgoing.validate().map_err(error)?;
      let (curve, duration_ms) = Curve::compile(&source, &speed).map_err(error)?;
      // Only the parts of the transitions inside this trim use up its body.
      // No instant may belong to three shots.
      let used = (incoming.duration_ms - incoming.head_ms())
        .saturating_add(outgoing.duration_ms - outgoing.tail_ms());
      if used >= duration_ms {
        return Err(error(format!(
          "Incoming and outgoing transitions must total less than {duration_ms} ms inside the trim."
        )));
      }
      for (edge, required, available) in [
        (
          "before the in point",
          incoming.head_ms(),
          media.head(&source, &speed),
        ),
        (
          "after the out point",
          outgoing.tail_ms(),
          media.tail(&source, &speed),
        ),
      ] {
        if required > available {
          return Err(error(format!(
            "Need {required} ms {edge}, only {available} ms available."
          )));
        }
      }
      let body_end = cut
        .checked_add(duration_ms)
        .ok_or("The timeline is too long.")?;
      let start_ms = cut
        .checked_sub(incoming.head_ms())
        .ok_or("Transition starts before the timeline.")?;
      let end_ms = body_end
        .checked_add(outgoing.tail_ms())
        .ok_or("The transition ends beyond the timeline.")?;
      rows.push(ShotTime {
        start_ms,
        end_ms,
        body: cut..body_end,
        media,
        join_ms: start_ms + incoming.duration_ms.div_ceil(2),
        source,
        speed,
        curve,
        outgoing,
      });
      incoming = outgoing;
      cut = body_end - outgoing.ripple_ms();
    }
    if incoming.duration_ms != 0 {
      return Err("The final shot cannot have an outgoing transition.".into());
    }
    Ok(Self { rows: rows.into() })
  }

  /// The source browser has no effects and uses saturating duration arithmetic
  /// even when the entire library cannot fit on one clock.
  pub(crate) fn identity(sources: impl Iterator<Item = Range<u64>>) -> Self {
    let mut end_ms = 0_u64;
    let rows = sources
      .map(|source| {
        let start_ms = end_ms;
        end_ms = start_ms.saturating_add(source.end.saturating_sub(source.start));
        ShotTime {
          body: start_ms..end_ms,
          media: Media::Video {
            start: source.start,
            end: source.end,
          },
          start_ms,
          end_ms,
          join_ms: start_ms,
          source,
          speed: Speed::default(),
          curve: Curve::default(),
          outgoing: Transition::default(),
        }
      })
      .collect();
    Self { rows }
  }

  pub fn is_empty(&self) -> bool {
    self.rows.is_empty()
  }

  pub fn duration_ms(&self) -> u64 {
    self.rows.last().map_or(0, |row| row.end_ms)
  }

  pub(crate) fn output_ranges(&self) -> impl Iterator<Item = Range<u64>> + '_ {
    self.rows.iter().map(|r| r.start_ms..r.end_ms)
  }

  pub fn start_ms(&self, row: usize) -> u64 {
    self.rows[row].start_ms
  }

  pub fn end_ms(&self, row: usize) -> u64 {
    self.rows[row].end_ms
  }

  pub(crate) fn outgoing(&self, row: usize) -> Transition {
    self.rows[row].outgoing
  }

  /// First integer millisecond at which this row is dominant.
  pub fn join_ms(&self, row: usize) -> u64 {
    self.rows[row].join_ms
  }

  /// Seek inside the overlap, rounding a half millisecond the same way as
  /// the timeline. A one-millisecond transition has only its start to show.
  pub(crate) fn transition_midpoint(&self, outgoing: usize) -> u64 {
    self.join_ms(outgoing + 1).min(self.end_ms(outgoing) - 1)
  }

  /// A single-lane strip switches shots at the midpoint of each overlap.
  pub(crate) fn dominant_range(&self, row: usize) -> Range<u64> {
    let end = self
      .rows
      .get(row + 1)
      .map_or(self.end_ms(row), |next| next.join_ms);
    self.join_ms(row)..end
  }

  /// Output-time velocity, including held frames. Each side of an overlap
  /// has its own clock and can be inspected independently.
  pub(crate) fn rate_at(&self, row: usize, time: f64) -> f64 {
    let shot = &self.rows[row];
    let p = shot.point(row, time);
    if p.frozen {
      0.
    } else {
      shot
        .speed
        .rate_at((p.source_ms.round() as u64).clamp(shot.source.start, shot.source.end))
    }
  }

  pub(crate) fn retimed(&self, row: usize) -> bool {
    !self.rows[row].curve.is_identity()
  }

  pub(crate) fn source_ms(&self, row: usize, t: u64) -> u64 {
    self.rows[row].source_ms(t)
  }

  /// A held frame maps to the beginning of its hold.
  pub fn position(&self, row: usize, source_ms: u64) -> Option<u64> {
    Some(self.rows.get(row)?.position(source_ms))
  }

  /// Keep the current point in a freeze or slow passage when the viewer
  /// already shows this source time. Otherwise invert this shot's curve.
  pub(crate) fn match_time(&self, row: usize, source_ms: u64, parked: u64) -> Option<u64> {
    let shot = self.rows.get(row)?;
    if !self.used_source(row).contains(&source_ms) {
      return None;
    }
    if (shot.start_ms..shot.end_ms).contains(&parked) && shot.source_ms(parked) == source_ms {
      Some(parked)
    } else {
      Some(shot.position(source_ms))
    }
  }

  /// Preview a proposed out point using this shot's original keyframes,
  /// including those outside its saved trim. Other rows remain parked.
  pub(crate) fn outgoing_position(&self, row: usize, source_ms: u64) -> Option<u64> {
    let shot = self.rows.get(row)?;
    if source_ms <= shot.source.end {
      return Some(shot.position(source_ms));
    }
    let (_, duration) = Curve::compile(&(shot.source.start..source_ms), &shot.speed).ok()?;
    Some(shot.body.start.saturating_add(duration))
  }

  pub fn source_at(&self, row: usize, t: f64) -> Option<f64> {
    Some(self.rows.get(row)?.point(row, t).source_ms)
  }

  /// Resolve an edit or seek to the dominant shot. Ties favor the incoming shot.
  pub fn at(&self, t: u64) -> Option<(usize, u64)> {
    let row = self
      .rows
      .partition_point(|shot| shot.join_ms <= t)
      .checked_sub(1)?;
    Some((row, self.rows[row].source_ms(t)))
  }

  /// Sample a nonempty timeline at fractional output time. The terminal edge
  /// returns the last out point, matching the browser's seek convention.
  pub fn sample(&self, t: f64) -> Sample {
    assert!(!self.is_empty(), "Cannot sample an empty timeline.");
    let t = t.max(0.);
    let row = self
      .rows
      .partition_point(|shot| shot.end_ms as f64 <= t)
      .min(self.rows.len() - 1);
    let current = &self.rows[row];
    let first = current.point(row, t);
    if let Some(next) = self.rows.get(row + 1)
      && t >= next.start_ms as f64
    {
      return Sample {
        first,
        second: Some(next.point(row + 1, t)),
        kind: current.outgoing.kind,
        curve: current.outgoing.curve,
        progress: (t - next.start_ms as f64) / current.outgoing.duration_ms as f64,
      };
    }
    Sample {
      first,
      second: None,
      kind: TransitionKind::Cut,
      curve: TransitionCurve::default(),
      progress: 0.,
    }
  }
}
