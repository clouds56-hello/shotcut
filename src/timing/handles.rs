//! The retained part of a shot keeps its own speed curve and key times.
//! A fixed cut uses only the available media on either side of that trim.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Alignment {
  /// Original timing. Both retained ranges play together for the duration.
  #[default]
  Overlap,
  Start,
  Center,
  End,
}

impl Alignment {
  pub fn requirement(self) -> &'static str {
    match self {
      Self::Overlap => "Leave room inside both trims.",
      Self::Start => "Leave media after the outgoing out point.",
      Self::End => "Leave media before the incoming in point.",
      Self::Center => "Leave media on both sides of the cut.",
    }
  }

  pub fn is_overlap(&self) -> bool {
    *self == Self::Overlap
  }
}

impl Transition {
  pub fn ripple_ms(self) -> u64 {
    if self.alignment.is_overlap() {
      self.duration_ms
    } else {
      0
    }
  }

  /// How long the incoming source plays before its retained in point.
  pub fn head_ms(self) -> u64 {
    match self.alignment {
      Alignment::Overlap | Alignment::Start => 0,
      Alignment::Center => self.duration_ms.div_ceil(2),
      Alignment::End => self.duration_ms,
    }
  }

  /// How long the outgoing source plays beyond its retained out point.
  pub fn tail_ms(self) -> u64 {
    match self.alignment {
      Alignment::Overlap | Alignment::End => 0,
      Alignment::Center => self.duration_ms / 2,
      Alignment::Start => self.duration_ms,
    }
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Media {
  Video { start: u64, end: u64 },
  Still,
  // The manifest can be inspected before its clip folder is available.
  // Binding a timeline to clips always rechecks the actual media bounds.
  Unlinked,
}

impl Media {
  fn capacity(available: u64, rate: f64) -> u64 {
    if rate == 1. {
      return available;
    }
    let duration = (available as f64 / rate).floor() as u64;
    // Guard the last sample against rounding across the source boundary.
    if duration as f64 * rate > available as f64 {
      duration.saturating_sub(1)
    } else {
      duration
    }
  }

  pub(super) fn head(self, source: &Range<u64>, speed: &Speed) -> u64 {
    match self {
      Self::Video { start, .. } => Self::capacity(
        source.start.saturating_sub(start),
        speed.rate_at(source.start),
      ),
      _ => u64::MAX,
    }
  }

  pub(super) fn tail(self, source: &Range<u64>, speed: &Speed) -> u64 {
    match self {
      Self::Video { end, .. } => {
        Self::capacity(end.saturating_sub(source.end), speed.rate_at(source.end))
      }
      _ => u64::MAX,
    }
  }
}

impl ShotTime {
  // Continue at the edge rate. A freeze or change of speed that was trimmed
  // away must not silently reappear when the user resizes a transition.
  pub(super) fn handle_source(&self, t: f64) -> Option<f64> {
    let head = t < self.body.start as f64;
    if !(head && self.start_ms < self.body.start
      || t >= self.body.end as f64 && self.end_ms > self.body.end)
    {
      return None;
    }
    if self.media == Media::Still {
      return Some(if head {
        self.source.start
      } else {
        self.source.end - 1
      } as f64);
    }
    let (edge, time) = if head {
      (self.source.start, self.body.start)
    } else {
      (self.source.end, self.body.end)
    };
    let elapsed = t.clamp(self.start_ms as f64, self.end_ms as f64) - time as f64;
    let source = edge as f64 + elapsed * self.speed.rate_at(edge);
    Some(match self.media {
      Media::Video { start, end } => {
        let exclusive = if t < self.end_ms as f64 {
          (end as f64).next_down()
        } else {
          end as f64
        };
        source.clamp(start as f64, exclusive)
      }
      _ => source.max(0.),
    })
  }

  pub(super) fn handle_position(&self, ms: u64) -> Option<u64> {
    if self.media == Media::Still {
      return None;
    }
    if ms < self.source.start && self.start_ms < self.body.start {
      let offset = (self.source.start - ms) as f64 / self.speed.rate_at(self.source.start);
      return Some(
        self
          .body
          .start
          .saturating_sub(offset.round() as u64)
          .max(self.start_ms),
      );
    }
    if ms > self.source.end && self.end_ms > self.body.end {
      let offset = (ms - self.source.end) as f64 / self.speed.rate_at(self.source.end);
      return Some(
        self
          .body
          .end
          .saturating_add(offset.round() as u64)
          .min(self.end_ms),
      );
    }
    None
  }
}

impl Timeline {
  /// Source trim on the output clock, excluding additional transition frames.
  pub(crate) fn body(&self, row: usize) -> Range<u64> {
    self.rows[row].body.clone()
  }

  pub(crate) fn shot_ms(&self, row: usize, at: u64) -> u64 {
    let body = &self.rows[row].body;
    at.min(body.end).saturating_sub(body.start)
  }

  pub(crate) fn body_duration(&self, row: usize) -> u64 {
    let body = &self.rows[row].body;
    body.end - body.start
  }

  pub(crate) fn used_source(&self, row: usize) -> Range<u64> {
    let shot = &self.rows[row];
    let mut range = shot.source.clone();
    if shot.start_ms < shot.body.start {
      range.start = shot.source_ms(shot.start_ms);
    }
    if shot.end_ms > shot.body.end {
      range.end = shot
        .source_ms(shot.end_ms - 1)
        .saturating_add(1)
        .max(range.end);
    }
    range
  }

  pub(crate) fn placement_range(&self, row: usize) -> Range<u64> {
    let end = if row + 1 < self.rows.len() {
      self.cut_ms(row + 1)
    } else {
      self.duration_ms()
    };
    self.cut_ms(row)..end
  }

  /// The musical cut may differ from the visual midpoint of the transition.
  pub(crate) fn cut_ms(&self, incoming: usize) -> u64 {
    if incoming > 0 && !self.outgoing(incoming - 1).alignment.is_overlap() {
      self.rows[incoming].body.start
    } else {
      self.join_ms(incoming)
    }
  }
}
