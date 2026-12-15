//! Fades are timed on the output clock. A shortened placement can expose
//! less than the requested durations. Keep those requests in the recipe.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize)]
pub(crate) struct FadeEnvelope {
  pub start_ms: u64,
  pub end_ms: u64,
  pub fade_in_ms: u64,
  pub fade_out_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FadeEdge {
  In,
  Out,
}

impl FadeEnvelope {
  pub fn new(start_ms: u64, end_ms: u64, mut fade_in_ms: u64, mut fade_out_ms: u64) -> Self {
    let duration = end_ms - start_ms;
    let head = u128::from(fade_in_ms);
    let total = head + u128::from(fade_out_ms);
    if total > u128::from(duration) {
      fade_in_ms = ((u128::from(duration) * head + total / 2) / total) as u64;
      fade_out_ms = duration - fade_in_ms;
    }
    Self {
      start_ms,
      end_ms,
      fade_in_ms,
      fade_out_ms,
    }
  }

  pub fn active(self) -> bool {
    self.fade_in_ms != 0 || self.fade_out_ms != 0
  }

  pub fn gain(self, tape_ms: f64) -> f64 {
    let elapsed = tape_ms - self.start_ms as f64;
    let remaining = self.end_ms as f64 - tape_ms;
    if elapsed < 0. || remaining <= 0. {
      0.
    } else if elapsed < self.fade_in_ms as f64 {
      elapsed / self.fade_in_ms as f64
    } else if remaining < self.fade_out_ms as f64 {
      remaining / self.fade_out_ms as f64
    } else {
      1.
    }
  }

  pub fn duration(self, edge: FadeEdge) -> u64 {
    match edge {
      FadeEdge::In => self.fade_in_ms,
      FadeEdge::Out => self.fade_out_ms,
    }
  }

  pub fn time(self, edge: FadeEdge) -> u64 {
    match edge {
      FadeEdge::In => self.start_ms + self.fade_in_ms,
      FadeEdge::Out => self.end_ms - self.fade_out_ms,
    }
  }

  pub fn limits(self, edge: FadeEdge) -> (u64, u64) {
    match edge {
      FadeEdge::In => (self.start_ms, self.time(FadeEdge::Out)),
      FadeEdge::Out => (self.time(FadeEdge::In), self.end_ms),
    }
  }

  pub fn max_duration(self, edge: FadeEdge) -> u64 {
    let (start, end) = self.limits(edge);
    end - start
  }

  pub fn duration_at(self, edge: FadeEdge, time: u64) -> Option<u64> {
    let (start, end) = self.limits(edge);
    (start..=end).contains(&time).then(|| match edge {
      FadeEdge::In => time - self.start_ms,
      FadeEdge::Out => self.end_ms - time,
    })
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn clip_fades_fit_proportionally_even_for_a_single_millisecond() {
    let span = FadeEnvelope::new(120, 320, 400, 100);
    assert_eq!((span.fade_in_ms, span.fade_out_ms), (160, 40));
    assert_eq!(span.time(FadeEdge::In), 280);
    assert_eq!(span.time(FadeEdge::Out), 280);
    assert_eq!(span.duration_at(FadeEdge::In, 281), None);
    assert_eq!(span.duration_at(FadeEdge::Out, 279), None);
    assert_eq!(span.gain(119.), 0.);
    assert_eq!(span.gain(200.), 0.5);
    assert_eq!(span.gain(280.), 1.);
    assert_eq!(span.gain(300.), 0.5);
    assert_eq!(span.gain(320.), 0.);
    let tiny = FadeEnvelope::new(9, 10, 100, 100);
    assert_eq!(tiny.fade_in_ms + tiny.fade_out_ms, 1);
    assert_eq!(tiny.gain(9.5), 0.5);
  }
}
