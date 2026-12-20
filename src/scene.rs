//! Sequence-local spatial editing. Time is in output milliseconds. The primary
//! track retains its edit points and audio clock. Additional tracks sample
//! independent sources and can share the same output interval.
pub(crate) mod assets;
mod evaluate;
pub(crate) use evaluate::Projection;
mod picking;
#[cfg(test)]
mod tests;
mod validate;

use crate::effects::Recipe;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Stage {
  pub camera: Camera,
  pub camera_keys: Vec<CameraKey>,
  pub primary: Surface,
  pub tracks: Vec<Track>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Track {
  pub id: String,
  #[serde(default)]
  pub name: String,
  #[serde(default)]
  pub hidden: bool,
  pub placements: Vec<Placement>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
  pub id: String,
  pub start_ms: u64,
  pub end_ms: u64,
  pub source: Source,
  #[serde(default)]
  pub time: Playback,
  #[serde(default)]
  pub surface: Surface,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Playback {
  pub in_ms: u64,
  pub out_ms: Option<u64>,
  pub rate: f64,
  pub repeat: bool,
  pub keys: Vec<TimeKey>,
}

impl Default for Playback {
  fn default() -> Self {
    Self {
      in_ms: 0,
      out_ms: None,
      rate: 1.,
      repeat: false,
      keys: vec![],
    }
  }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimeKey {
  pub time_ms: u64,
  pub source_ms: u64,
}

/// A nested source carries its picture edit at a specific revision. The
/// document keeps the referenced media, so reopening a parent never needs
/// an open child tab or a mutable lookup of the child's current branch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
  pub content_id: String,
  pub sequence_id: String,
  pub revision: u64,
  pub shots: Vec<Shot>,
  pub effects: Recipe,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shot {
  pub shot_id: String,
  pub clip_id: String,
  pub start_ms: u64,
  pub end_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Animation {
  pub id: String,
  pub label: String,
  pub manifest: String,
  pub images: Vec<String>,
  pub frames: usize,
  pub fps: usize,
  #[serde(default)]
  pub strengths: BTreeMap<String, f32>,
  #[serde(default)]
  pub hidden: Vec<String>,
  #[serde(default)]
  pub solo: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Source {
  Clip {
    clip_id: String,
  },
  Sequence {
    snapshot: Box<Snapshot>,
  },
  Animation {
    animation: Animation,
  },
  Frames {
    files: Vec<String>,
    fps: u32,
  },
  Text {
    text: String,
    #[serde(default = "font_size")]
    size: f32,
    #[serde(default = "white")]
    color: [f32; 4],
    #[serde(default)]
    font: Option<String>,
  },
  Solid {
    color: [f32; 4],
  },
  Light {
    color: [f32; 4],
  },
}

/// Direct input identity within a single cut. Borrow even the longest
/// image sequence. Retiming, layer poses and animation controls are local.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LayerAsset<'a> {
  Clip(&'a str),
  Frames(&'a [String]),
  Pin(&'a str, u64, &'a str),
  Motion(&'a str, &'a str, &'a [String]),
}

impl Source {
  pub(crate) fn asset(&self) -> Option<LayerAsset<'_>> {
    Some(match self {
      Self::Clip { clip_id } => LayerAsset::Clip(clip_id),
      Self::Frames { files, .. } => LayerAsset::Frames(files),
      Self::Sequence { snapshot: s } => LayerAsset::Pin(&s.sequence_id, s.revision, &s.content_id),
      Self::Animation { animation: a } => LayerAsset::Motion(&a.id, &a.manifest, &a.images),
      Self::Text { .. } | Self::Light { .. } | Self::Solid { .. } => return None,
    })
  }
}

impl Stage {
  pub(crate) fn use_count(&self, asset: LayerAsset<'_>) -> usize {
    self
      .entries()
      .filter(|p| p.source.asset() == Some(asset))
      .count()
  }

  pub(crate) fn placed_asset(&self, id: &str) -> Result<LayerAsset<'_>, String> {
    self
      .entries()
      .find(|p| p.id == id)
      .ok_or("Unknown layer placement.")?
      .source
      .asset()
      .ok_or_else(|| "Select a clip, PNG, animation or pinned sequence.".into())
  }
}

fn white() -> [f32; 4] {
  [1.; 4]
}
fn font_size() -> f32 {
  64.
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Blend {
  #[default]
  Normal,
  Screen,
  Add,
  Multiply,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
  #[default]
  Contain,
  Cover,
  Stretch,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
  #[default]
  Rectangle,
  Ellipse,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Mask {
  pub shape: Shape,
  pub rect: [f32; 4],
  pub feather: f32,
  pub invert: bool,
}

impl Default for Mask {
  fn default() -> Self {
    Self {
      shape: Shape::Rectangle,
      rect: [0., 0., 1., 1.],
      feather: 0.,
      invert: false,
    }
  }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Surface {
  pub hidden: bool,
  pub world: bool,
  pub fit: Fit,
  pub blend: Blend,
  pub mask: Option<Mask>,
  pub pose: Pose,
  pub keys: Vec<PoseKey>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoseKey {
  pub time_ms: u64,
  pub pose: Pose,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Pose {
  pub x: f32,
  pub y: f32,
  pub z: f32,
  pub width: f32,
  pub height: f32,
  pub rotation: [f32; 3],
  pub opacity: f32,
  pub exposure: f32,
  pub saturation: f32,
  pub glow: f32,
  pub blur: f32,
  pub crop: [f32; 4],
}

impl Default for Pose {
  fn default() -> Self {
    Self {
      x: 0.5,
      y: 0.5,
      z: 0.,
      width: 1.,
      height: 1.,
      rotation: [0.; 3],
      opacity: 1.,
      exposure: 0.,
      saturation: 1.,
      glow: 0.,
      blur: 0.,
      crop: [0., 0., 1., 1.],
    }
  }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraKey {
  pub time_ms: u64,
  pub camera: Camera,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Camera {
  pub x: f32,
  pub y: f32,
  pub z: f32,
  pub rotation: [f32; 3],
  pub zoom: f32,
  pub focus_z: f32,
  pub aperture: f32,
}

impl Default for Camera {
  fn default() -> Self {
    Self {
      x: 0.5,
      y: 0.5,
      z: 1.,
      rotation: [0.; 3],
      zoom: 1.,
      focus_z: 0.,
      aperture: 0.,
    }
  }
}
