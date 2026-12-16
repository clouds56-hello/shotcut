//! One source-to-screen transform and image pipeline for viewer and delivery.
mod lut;
mod metal;

use crate::timing::TransitionKind;
pub use lut::lut_path;
pub(crate) use lut::validate_name as validate_lut_name;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Camera {
  pub center_x: f64,
  pub center_y: f64,
  pub zoom: f64,
  pub roll_deg: f64,
}

impl Default for Camera {
  fn default() -> Self {
    Self {
      center_x: 0.5,
      center_y: 0.5,
      zoom: 1.,
      roll_deg: 0.,
    }
  }
}

impl Camera {
  /// Source coordinates of the output corners, starting at the top left.
  /// Positive roll turns the picture clockwise, so the sampling rectangle
  /// turns the other way. Rotate in physical pixels, not normalized units.
  pub fn corners(&self, aspect: f64) -> [[f64; 2]; 4] {
    let [xx, xy, yx, yy] = self.basis(aspect);
    [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]].map(|[x, y]| {
      [
        self.center_x + xx * x + xy * y,
        self.center_y + yx * x + yy * y,
      ]
    })
  }

  fn basis(&self, aspect: f64) -> [f64; 4] {
    let (s, c) = self.roll_deg.to_radians().sin_cos();
    [c, s / aspect, -s * aspect, c].map(|v| v / self.zoom)
  }

  pub fn validate(&self) -> Result<(), String> {
    self.validate_for_aspect(16. / 9.)
  }

  pub fn validate_for_aspect(&self, aspect: f64) -> Result<(), String> {
    if !aspect.is_finite()
      || aspect <= 0.
      || !(1.0..=8.0).contains(&self.zoom)
      || !(-360.0..=360.0).contains(&self.roll_deg)
    {
      return Err("Use zoom 1–8 and rotation within one full turn.".into());
    }
    if self
      .corners(aspect)
      .into_iter()
      .flatten()
      .any(|v| !(-1e-8..=1.00000001).contains(&v))
    {
      return Err(
        "The rotated camera extends beyond the source. Zoom in or move toward the center.".into(),
      );
    }
    Ok(())
  }

  /// Apply after interpolation. Even valid endpoints can cross a source edge
  /// between keys as rotation changes. Keep scale before moving the center.
  #[must_use]
  pub fn constrained(mut self, aspect: f64) -> Self {
    let (s, c) = self.roll_deg.to_radians().sin_cos();
    let width = c.abs() + s.abs() / aspect;
    let height = c.abs() + s.abs() * aspect;
    self.zoom = self.zoom.max(width).max(height).clamp(1., 8.);
    let rx = (width * 0.5 / self.zoom).min(0.5);
    let ry = (height * 0.5 / self.zoom).min(0.5);
    self.center_x = self.center_x.clamp(rx, 1. - rx);
    self.center_y = self.center_y.clamp(ry, 1. - ry);
    self
  }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Color {
  pub exposure: f64,
  pub temperature: f64,
  pub tint: f64,
  pub contrast: f64,
  pub highlights: f64,
  pub shadows: f64,
  pub saturation: f64,
}

impl Color {
  pub fn validate(&self) -> Result<(), String> {
    if !(-4.0..=4.0).contains(&self.exposure) {
      return Err("Exposure must be between -4 and 4 stops.".into());
    }
    let values = [
      self.temperature,
      self.tint,
      self.contrast,
      self.highlights,
      self.shadows,
      self.saturation,
    ];
    if values.iter().any(|v| !(-1.0..=1.0).contains(v)) {
      return Err("Color adjustments must be between -1 and 1.".into());
    }
    Ok(())
  }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Filters {
  pub grain: f64,
  pub glow: f64,
  pub vignette: f64,
  pub sharpen: f64,
  pub lut: Option<String>,
  pub lut_strength: f64,
}

impl Default for Filters {
  fn default() -> Self {
    Self {
      grain: 0.,
      glow: 0.,
      vignette: 0.,
      sharpen: 0.,
      lut: None,
      lut_strength: 1.,
    }
  }
}

impl Filters {
  pub fn validate(&self) -> Result<(), String> {
    let values = [
      self.grain,
      self.glow,
      self.vignette,
      self.sharpen,
      self.lut_strength,
    ];
    if values.iter().any(|v| !(0.0..=1.0).contains(v)) {
      return Err("Filter strengths must be between 0 and 1.".into());
    }
    if let Some(name) = &self.lut {
      lut::validate_name(name)?;
    }
    Ok(())
  }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Grade {
  pub color: Color,
  pub filters: Filters,
}

impl Grade {
  pub fn validate(&self) -> Result<(), String> {
    self.color.validate()?;
    self.filters.validate()
  }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Layer {
  pub camera: Camera,
  pub grade: Grade,
  #[serde(skip_serializing_if = "fully_opaque")]
  pub opacity: f64,
}

fn fully_opaque(value: &f64) -> bool {
  *value == 1.
}

impl Default for Layer {
  fn default() -> Self {
    Self {
      camera: Camera::default(),
      grade: Grade::default(),
      opacity: 1.,
    }
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Guide {
  pub x: f64,
  pub top_y: f64,
  pub bottom_y: f64,
}

pub struct Input<'a> {
  pub width: u32,
  pub height: u32,
  pub bgra: &'a [u8],
  pub layer: &'a Layer,
}

pub struct Scene<'a> {
  pub width: u32,
  pub height: u32,
  pub time_ms: u64,
  pub first: Input<'a>,
  pub second: Option<Input<'a>>,
  pub transition: TransitionKind,
  pub progress: f64,
  pub global: &'a Grade,
  pub framing: bool,
  pub guide: Option<Guide>,
}

pub struct Compositor {
  lut_dir: PathBuf,
  luts: [Option<lut::Cube>; 3],
  gpu: metal::Device,
}

impl Compositor {
  pub fn new(lut_dir: &Path) -> Result<Self, String> {
    Ok(Self {
      lut_dir: lut_dir.to_owned(),
      luts: Default::default(),
      gpu: metal::Device::new()?,
    })
  }

  /// Consume tightly packed, top-down BGRA frames. The result is opaque BGRA
  /// with a stride of four times the requested width.
  pub fn render(&mut self, scene: Scene<'_>) -> Result<Vec<u8>, String> {
    scene.validate()?;
    for (i, grade) in [
      Some(&scene.first.layer.grade),
      scene.second.as_ref().map(|s| &s.layer.grade),
      Some(scene.global),
    ]
    .into_iter()
    .enumerate()
    {
      let Some(name) = grade
        .filter(|g| !scene.framing && g.filters.lut_strength > 0.)
        .and_then(|g| g.filters.lut.as_deref())
      else {
        continue;
      };
      let path = lut_path(&self.lut_dir, name)?;
      if !self.luts[i]
        .as_ref()
        .is_some_and(|cube| cube.current(&path))
      {
        let cube = lut::Cube::load(&self.lut_dir, name)?;
        self.gpu.upload_lut(i, &cube)?;
        self.luts[i] = Some(cube);
      }
    }
    self.gpu.draw(&scene, &self.luts)
  }
}

fn size(width: u32, height: u32) -> Result<usize, String> {
  let area = u64::from(width) * u64::from(height);
  if width == 0 || height == 0 || width > 16384 || height > 16384 || area > 4096 * 8192 {
    return Err("Invalid or oversized compositor frame.".into());
  }
  Ok(area as usize * 4)
}

impl Scene<'_> {
  fn validate(&self) -> Result<(), String> {
    size(self.width, self.height)?;
    for input in std::iter::once(&self.first).chain(&self.second) {
      if size(input.width, input.height)? != input.bgra.len() {
        return Err("Unexpected BGRA frame length.".into());
      }
      if !(0.0..=1.0).contains(&input.layer.opacity) {
        return Err("Layer opacity must be between 0 and 1.".into());
      }
      input.layer.grade.validate()?;
      input.layer.camera.validate()?;
    }
    self.global.validate()?;
    if !(0.0..=1.0).contains(&self.progress) {
      return Err("Transition progress must be between 0 and 1.".into());
    }
    if let Some(g) = self.guide
      && (!(0.0..=1.0).contains(&g.x)
        || !(0.0..=1.0).contains(&g.top_y)
        || !(g.top_y..=1.0).contains(&g.bottom_y))
    {
      return Err("Invalid source guide.".into());
    }
    Ok(())
  }
}

#[cfg(test)]
mod tests;
