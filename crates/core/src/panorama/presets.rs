//! Stateless starting points. The planner resolves these into ordinary
//! camera and motion edits, never a reference to the current monitor.
use super::{Panorama, PanoramaCorrection, PanoramaZoom, ZoomResponse};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanoramaPreset {
  SkiFollow,
  #[default]
  SkiCinematic,
  WideLandscape,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PanoramaProfile {
  pub preset: PanoramaPreset,
  pub horizontal_fov: f64,
  pub correction: PanoramaCorrection,
  pub target_height: f64,
  pub lead_room: f64,
}

impl PanoramaProfile {
  pub fn preview() -> Self {
    PanoramaPreset::SkiFollow.profile()
  }

  pub fn edit() -> Self {
    PanoramaPreset::SkiCinematic.profile()
  }

  pub fn valid(self) -> bool {
    self.correction.valid()
      && (1.0..=170.).contains(&self.horizontal_fov)
      && (0.05..=0.90).contains(&self.target_height)
      && (0.0..=0.35).contains(&self.lead_room)
  }

  pub fn zoom(self, response: ZoomResponse) -> PanoramaZoom {
    PanoramaZoom {
      target_height: self.target_height,
      response,
      ..PanoramaZoom::default()
    }
  }
}

impl PanoramaPreset {
  pub fn profile(self) -> PanoramaProfile {
    let base = PanoramaProfile {
      preset: self,
      correction: PanoramaCorrection::Auto,
      horizontal_fov: Panorama::default().horizontal_fov,
      target_height: PanoramaZoom::default().target_height,
      lead_room: 0.,
    };
    match self {
      Self::SkiFollow => base,
      Self::SkiCinematic => PanoramaProfile {
        lead_room: 0.13,
        ..base
      },
      Self::WideLandscape => PanoramaProfile {
        horizontal_fov: 125.,
        target_height: 0.14,
        ..base
      },
    }
  }
}
