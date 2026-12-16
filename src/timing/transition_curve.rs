//! The transition clock is linear. Only the video effect consumes this curve.
use serde::{Deserialize, Serialize};

/// Cubic Bézier with control points at one and two thirds of the duration.
/// Fixed horizontal positions let time be the parameter. A slope of 100%
/// matches linear travel, while 0% flattens that end of the transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "Shape", try_from = "Shape")]
pub struct TransitionCurve {
  start: u16,
  end: u16,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Shape {
  Linear,
  EaseIn,
  EaseOut,
  EaseInOut,
  #[serde(untagged)]
  Custom {
    start_slope_pct: u16,
    end_slope_pct: u16,
  },
}

impl Default for TransitionCurve {
  fn default() -> Self {
    Self::LINEAR
  }
}

impl TransitionCurve {
  pub const LINEAR: Self = Self {
    start: 100,
    end: 100,
  };
  pub const IN: Self = Self { start: 0, end: 200 };
  pub const OUT: Self = Self { start: 200, end: 0 };
  pub const IN_OUT: Self = Self { start: 0, end: 0 };
  pub const MAX: u16 = 300;

  pub fn is_linear(&self) -> bool {
    *self == Self::LINEAR
  }

  pub fn slope(self, start: bool) -> u16 {
    if start { self.start } else { self.end }
  }

  pub fn with_slope(mut self, start: bool, value: u16) -> Self {
    let slope = if start {
      &mut self.start
    } else {
      &mut self.end
    };
    *slope = value.min(Self::MAX);
    self
  }

  pub fn label(self) -> &'static str {
    match self {
      Self::LINEAR => "Linear",
      Self::IN => "Ease In",
      Self::OUT => "Ease Out",
      Self::IN_OUT => "Ease In & Out",
      _ => "Custom",
    }
  }

  pub fn slopes(self) -> String {
    format!("{}% / {}%", self.start, self.end)
  }

  pub fn description(self) -> String {
    if matches!(Shape::from(self), Shape::Custom { .. }) {
      self.slopes()
    } else {
      self.label().into()
    }
  }

  pub fn at(self, t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    if self.is_linear() {
      return t;
    }
    let u = 1. - t;
    let a = f64::from(self.start) / 100.;
    let b = f64::from(self.end) / 100.;
    (t * (a * u * u + t * ((3. - b) * u + t))).clamp(0., 1.)
  }
}

impl From<TransitionCurve> for Shape {
  fn from(value: TransitionCurve) -> Self {
    match value {
      TransitionCurve::LINEAR => Self::Linear,
      TransitionCurve::IN => Self::EaseIn,
      TransitionCurve::OUT => Self::EaseOut,
      TransitionCurve::IN_OUT => Self::EaseInOut,
      _ => Self::Custom {
        start_slope_pct: value.start,
        end_slope_pct: value.end,
      },
    }
  }
}

impl TryFrom<Shape> for TransitionCurve {
  type Error = &'static str;

  fn try_from(value: Shape) -> Result<Self, Self::Error> {
    Ok(match value {
      Shape::Linear => Self::LINEAR,
      Shape::EaseIn => Self::IN,
      Shape::EaseOut => Self::OUT,
      Shape::EaseInOut => Self::IN_OUT,
      Shape::Custom {
        start_slope_pct: start,
        end_slope_pct: end,
      } => {
        if start.max(end) > Self::MAX {
          return Err("Set both transition slopes between 0% and 300%.");
        }
        Self { start, end }
      }
    })
  }
}

#[cfg(test)]
mod tests {
  use super::TransitionCurve as Curve;
  use serde_json::{from_value, json};

  #[test]
  fn transition_curve_presets_and_bounds() {
    for n in 0..=100 {
      let t = f64::from(n) / 100.;
      assert_eq!(Curve::LINEAR.at(t), t);
      assert!((Curve::IN.at(t) - t * t).abs() < 1e-12);
      assert!((Curve::OUT.at(t) - t * (2. - t)).abs() < 1e-12);
      assert!((Curve::IN_OUT.at(t) - t * t * (3. - 2. * t)).abs() < 1e-12);
    }
    // The derivative is affine in each slope. Its minima on the allowed
    // rectangle occur at the corners, including the two crossed handles.
    for start in [0, 300] {
      for end in [0, 300] {
        let curve = Curve { start, end };
        assert_eq!(curve.at(0.), 0.);
        assert_eq!(curve.at(1.), 1.);
        for n in 0..100 {
          let t = f64::from(n) / 100.;
          assert!(curve.at(t) <= curve.at(t + 0.01));
        }
      }
    }
  }

  #[test]
  fn transition_curve_has_one_representation_per_shape() {
    for value in [
      json!("linear"),
      json!("ease_in"),
      json!("ease_out"),
      json!("ease_in_out"),
      json!({"start_slope_pct":41,"end_slope_pct":257}),
    ] {
      assert_eq!(json!(from_value::<Curve>(value.clone()).unwrap()), value);
    }
    let parse = |v| from_value::<Curve>(v);
    assert_eq!(
      parse(json!({"start_slope_pct":100,"end_slope_pct":100})).unwrap(),
      Curve::LINEAR
    );
    assert!(parse(json!({"start_slope_pct":301,"end_slope_pct":100})).is_err());
    assert!(parse(json!({"start_slope_pct":0,"end_slope_pct":10,"typo":12})).is_err());
    assert!(parse(json!({"start_slope_pct":1})).is_err());
  }
}
