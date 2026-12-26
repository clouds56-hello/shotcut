//! A rig belongs to a camera-free scene. Its bindings map animation roles
//! onto local layer IDs. Constraints consume poses rather than pixels, so
//! painter order, occlusion and temporary review visibility are irrelevant.
mod compile;
mod controls;
mod morph;
mod opacity;
pub(crate) use opacity::OpacityTrack;
mod parts;
mod pose;
mod solve;
mod surface;
mod vertices;
use crate::{Error, Id, Mesh, Motion, Span, Time, Transform, invalid};
pub(crate) use compile::Plan;
pub use controls::{ControlRange, ControlSample, LayerControls, SceneOverrides};
pub use morph::{Morph, MorphSample, MorphTarget};
pub use parts::{Attachment, ScenePart, SceneParts};
pub use pose::PoseTarget;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
pub use surface::AnchorSpace;
pub use vertices::VertexTarget;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rig {
  pub bindings: Vec<Binding>,
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub morphs: Vec<Morph>,
  pub constraints: Vec<Constraint>,
}

impl Rig {
  pub fn is_empty(&self) -> bool {
    self.bindings.is_empty() && self.morphs.is_empty() && self.constraints.is_empty()
  }
}

/// A role animation runs in scene time, independently of layer trim points.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
  pub id: Id,
  pub motion: Motion,
  pub span: Span,
  #[serde(default)]
  pub offset: Time,
  #[serde(deserialize_with = "crate::model::unique_ids")]
  pub targets: BTreeMap<Id, Id>,
  #[serde(default)]
  pub mode: BindingMode,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BindingMode {
  /// Add position and rotation to the rest pose. Scale extents and opacity.
  /// Deformation always controls the absolute amount of a mesh.
  #[default]
  Relative,
  Absolute,
}
impl BindingMode {
  fn factor(self, base: f64, value: f64) -> f64 {
    match self {
      Self::Relative => base * value,
      Self::Absolute => value,
    }
  }
}

fn middle() -> f64 {
  0.5
}
fn at_middle(x: &f64) -> bool {
  *x == 0.5
}
fn center() -> [f64; 2] {
  [0.5; 2]
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anchor {
  /// A surface point follows the posed mesh. The rigid rectangle
  /// remains available on the very same layer.
  #[serde(default, skip_serializing_if = "AnchorSpace::rigid")]
  pub space: AnchorSpace,
  /// Depth within a solid. The middle plane is halfway between the back and front faces.
  #[serde(default = "middle", skip_serializing_if = "at_middle")]
  pub depth: f64,
  pub layer: Id,
  /// Coordinates on the undeformed rectangle, with the origin at top left.
  #[serde(default = "center")]
  pub uv: [f64; 2],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Bend {
  /// Positive cross product in a canvas with Y pointing down.
  #[default]
  Clockwise,
  Counterclockwise,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Constraint {
  /// A rigid attachment. Local offsets and orientation turn with the parent.
  Parent {
    layer: Id,
    target: Anchor,
    #[serde(default = "center")]
    pivot: [f64; 2],
  },
  /// Translation follows the anchor. Local offsets stay in the scene axes.
  Follow {
    layer: Id,
    target: Anchor,
    #[serde(default = "center")]
    pivot: [f64; 2],
  },
  /// The local positive X axis points at the target, plus an angular offset.
  LookAt {
    layer: Id,
    target: Anchor,
    #[serde(default)]
    offset: f64,
  },
  /// Each segment extends along its positive X axis, with its width as length.
  TwoBoneIk {
    upper: Id,
    lower: Id,
    root: Anchor,
    goal: Anchor,
    #[serde(default)]
    bend: Bend,
  },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tracking {
  pub target: Anchor,
  /// Desired normalized position inside the shot gate.
  #[serde(default = "center")]
  pub screen: [f64; 2],
}

pub(crate) fn unit_square(id: &Id, point: [f64; 2]) -> Result<(), Error> {
  if point.iter().all(|v| (0.0..=1.).contains(v)) {
    Ok(())
  } else {
    Err(invalid(
      id,
      "expected normalized coordinates between zero and one",
    ))
  }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Cue {
  pub binding: Id,
  pub target: Id,
  pub at: Time,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LayerPose {
  pub layer: Id,
  pub local: Option<Time>,
  pub visible: bool,
  pub authored: Transform,
  pub animated: Transform,
  pub world: Transform,
  pub opacity: f64,
  pub mesh: Option<Mesh>,
  /// Keep the pose reply compact. The scene exposes each sampled weight.
  #[serde(skip)]
  vertex_blends: Vec<vertices::Blend>,
  pub cues: Vec<Cue>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ScenePose {
  pub scene: Id,
  pub at: Time,
  pub layers: Vec<LayerPose>,
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub morphs: Vec<MorphSample>,
  pub links: Vec<RigLink>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
  Parent,
  Follow,
  LookAt,
  Bone,
  Unreachable,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RigLink {
  pub layer: Id,
  pub kind: LinkKind,
  pub from: [f64; 3],
  pub to: [f64; 3],
}
