//! A part can move without a deformation parameter. Plot the authored
//! transforms separately so cueing a pose can never change a strength.
use super::*;
use crate::mesh::{Layer, PartPose};

#[derive(Clone, Copy, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Axis {
  X,
  Y,
  Rotation,
  Scale,
  Opacity,
}

impl Axis {
  pub(super) fn label(self) -> &'static str {
    match self {
      Self::X => "X",
      Self::Y => "Y",
      Self::Rotation => "Rotation",
      Self::Scale => "Scale",
      Self::Opacity => "Opacity",
    }
  }

  pub(super) fn format(self, value: f32) -> String {
    match self {
      Self::X | Self::Y => format!("{value:.1} px"),
      Self::Rotation => format!("{value:.1}°"),
      Self::Scale => format!("{value:.2}×"),
      Self::Opacity => format!("{:.0}%", value * 100.),
    }
  }

  fn position(self) -> bool {
    matches!(self, Self::X | Self::Y)
  }

  fn read(self, pose: &PartPose) -> f32 {
    match self {
      Self::X => pose.position[0],
      Self::Y => pose.position[1],
      Self::Rotation => pose.degrees,
      Self::Scale => pose.scale,
      Self::Opacity => pose.opacity,
    }
  }
}

#[derive(serde::Serialize)]
pub(super) struct Curve {
  pub(super) axis: Axis,
  pub(super) min: f32,
  pub(super) max: f32,
  #[serde(skip)]
  pub(super) samples: Arc<[f32]>,
}

impl Curve {
  pub(super) fn span(&self, curves: &[Self]) -> f32 {
    let span = self.max - self.min;
    if self.axis.position() {
      curves
        .iter()
        .filter(|c| c.axis.position())
        .map(|c| c.max - c.min)
        .fold(span, f32::max)
    } else {
      span
    }
  }

  pub(super) fn for_layer(layer: &Layer, frames: usize) -> Vec<Self> {
    [Axis::X, Axis::Y, Axis::Rotation, Axis::Scale, Axis::Opacity]
      .into_iter()
      .filter_map(|axis| {
        let samples: Arc<[f32]> = (0..frames).map(|i| axis.read(&layer.pose(i))).collect();
        let (min, max) = samples
          .iter()
          .fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), &x| {
            (l.min(x), h.max(x))
          });
        (min < max).then_some(Self {
          axis,
          min,
          max,
          samples,
        })
      })
      .collect()
  }
}
