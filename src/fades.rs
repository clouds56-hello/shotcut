//! Fades are timed on the output clock. A shortened placement can expose
//! less than the requested durations. Keep those requests in the recipe.
use serde::{Deserialize, Serialize};

/// Amplitude at half the fade duration, expressed as a percentage of the
/// unfaded signal. Both directions use the same scale, with silence at x=0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u8")]
pub(crate) struct FadeCurve(u8);

impl Default for FadeCurve {
  fn default() -> Self {
    Self(50)
  }
}

impl TryFrom<u8> for FadeCurve {
  type Error = &'static str;

  fn try_from(percent: u8) -> Result<Self, Self::Error> {
    if (Self::MIN..=Self::MAX).contains(&percent) {
      Ok(Self(percent))
    } else {
      Err("Set the fade midpoint between 10 and 90 percent.")
    }
  }
}

impl FadeCurve {
  pub const MIN: u8 = 10;
  pub const MAX: u8 = 90;

  pub fn linear(&self) -> bool {
    self.0 == 50
  }

  pub fn percent(self) -> u8 {
    self.0
  }

  /// This rational curve passes through (0,0), (0.5, midpoint) and (1,1).
  /// Its inverse is the complementary curve. It stays monotone and has
  /// finite slopes at both ends even at the limits of the control.
  pub fn gain(self, x: f64) -> f64 {
    if self.linear() {
      return x;
    }
    let a = x * f64::from(self.0);
    a / (a + (1. - x) * f64::from(100 - self.0))
  }

  pub fn fraction(self, gain: f64) -> f64 {
    Self(100 - self.0).gain(gain)
  }

  pub fn for_duration(self, ms: u64) -> Self {
    if ms == 0 { Self::default() } else { self }
  }

  pub fn validate(self, duration: u64) -> Result<(), String> {
    if duration == 0 && !self.linear() {
      return Err("Set a fade duration before adjusting its midpoint.".into());
    }
    Ok(())
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize)]
pub(crate) struct FadeEnvelope {
  pub start_ms: u64,
  pub end_ms: u64,
  pub fade_in_ms: u64,
  pub fade_out_ms: u64,
  #[serde(skip_serializing_if = "FadeCurve::linear")]
  pub fade_in_midpoint_pct: FadeCurve,
  #[serde(skip_serializing_if = "FadeCurve::linear")]
  pub fade_out_midpoint_pct: FadeCurve,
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
      ..Self::default()
    }
  }

  /// A playhead or handle edit starts from the fitted pair and leaves the
  /// other boundary where the editor saw it.
  pub fn with_duration(self, edge: FadeEdge, ms: u64) -> (u64, u64) {
    match edge {
      FadeEdge::In => (ms, self.fade_out_ms),
      FadeEdge::Out => (self.fade_in_ms, ms),
    }
  }

  pub fn with_curves(mut self, head: FadeCurve, tail: FadeCurve) -> Self {
    self.fade_in_midpoint_pct = head.for_duration(self.fade_in_ms);
    self.fade_out_midpoint_pct = tail.for_duration(self.fade_out_ms);
    self
  }

  pub fn curve(self, edge: FadeEdge) -> FadeCurve {
    match edge {
      FadeEdge::In => self.fade_in_midpoint_pct,
      FadeEdge::Out => self.fade_out_midpoint_pct,
    }
  }

  pub fn midpoint(self, edge: FadeEdge) -> f64 {
    match edge {
      FadeEdge::In => self.start_ms as f64 + self.fade_in_ms as f64 * 0.5,
      FadeEdge::Out => self.end_ms as f64 - self.fade_out_ms as f64 * 0.5,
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
      self
        .fade_in_midpoint_pct
        .gain(elapsed / self.fade_in_ms as f64)
    } else if remaining < self.fade_out_ms as f64 {
      self
        .fade_out_midpoint_pct
        .gain(remaining / self.fade_out_ms as f64)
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
  fn fade_curves_preserve_endpoints_and_have_an_exact_inverse_for_badge_layout() {
    for pct in FadeCurve::MIN..=FadeCurve::MAX {
      let c = FadeCurve::try_from(pct).unwrap();
      assert_eq!(c.gain(0.), 0.);
      assert_eq!(c.gain(1.), 1.);
      assert_eq!(c.gain(0.5), f64::from(pct) / 100.);
      let mut previous = -1.;
      for i in 0..=256 {
        let t = f64::from(i) / 256.;
        let g = c.gain(t);
        assert!(g > previous && (c.fraction(g) - t).abs() < 1e-12);
        previous = g;
      }
    }
    for invalid in ["0", "9", "91", "1.5", "-3", "256", "null"] {
      assert!(serde_json::from_str::<FadeCurve>(invalid).is_err());
    }
    let env = FadeEnvelope::new(100, 106, 3, 3).with_curves(
      FadeCurve::try_from(75).unwrap(),
      FadeCurve::try_from(20).unwrap(),
    );
    assert_eq!(env.gain(101.5), 0.75);
    assert_eq!(env.gain(103.), 1.);
    assert_eq!(env.gain(104.5), 0.2);
    assert_eq!(env.gain(106.), 0.);
    assert_eq!(env.midpoint(FadeEdge::Out), 104.5);
  }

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
