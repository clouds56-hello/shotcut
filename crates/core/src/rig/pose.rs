//! Signed local offsets applied after the authored animation and before attachment.
use super::*;
use crate::{Property, validate::SPACE_LIMIT};

/// One unit of control weight. Angles are additive Euler offsets in degrees.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PoseTarget {
  #[serde(skip_serializing_if = "crate::model::zero")]
  pub x: f64,
  #[serde(skip_serializing_if = "crate::model::zero")]
  pub y: f64,
  #[serde(skip_serializing_if = "crate::model::zero")]
  pub z: f64,
  #[serde(skip_serializing_if = "crate::model::zero")]
  pub rotation: f64,
  #[serde(skip_serializing_if = "crate::model::zero")]
  pub yaw: f64,
  #[serde(skip_serializing_if = "crate::model::zero")]
  pub pitch: f64,
}

impl PoseTarget {
  pub fn channels(self) -> impl Iterator<Item = (Property, f64)> {
    [
      (Property::X, self.x),
      (Property::Y, self.y),
      (Property::Z, self.z),
      (Property::Rotation, self.rotation),
      (Property::Yaw, self.yaw),
      (Property::Pitch, self.pitch),
    ]
    .into_iter()
    .filter(|&(_, value)| value != 0.)
  }

  pub(super) fn apply(self, t: &mut Transform, weight: f64) {
    t.x += weight * self.x;
    t.y += weight * self.y;
    t.z += weight * self.z;
    t.rotation += weight * self.rotation;
    t.yaw += weight * self.yaw;
    t.pitch += weight * self.pitch;
  }
}

impl Plan {
  pub(super) fn compile_pose(
    &mut self,
    owner: &Id,
    spatial: bool,
    index: usize,
    morph: &Morph,
    peak: f64,
    bounds: &mut BTreeMap<(usize, Property), f64>,
  ) -> Result<(), Error> {
    for (layer, &target) in &morph.pose_targets {
      let i = self.index(owner, layer)?;
      let issue = |detail| {
        invalid(
          owner,
          format!("pose target '{layer}' for morph '{}': {detail}", morph.id),
        )
      };
      if target == PoseTarget::default() {
        return Err(issue("expected a nonzero offset"));
      }
      for (axis, amount) in target.channels() {
        if !spatial && axis.needs_space(false) {
          return Err(issue("pitch and yaw require a 3D scene"));
        }
        let bound = bounds.entry((i, axis)).or_default();
        *bound += amount.abs() * peak;
        if !(0.0..=SPACE_LIMIT).contains(&amount.abs()) || *bound > SPACE_LIMIT {
          return Err(issue("combined displacement exceeds the scene limit"));
        }
      }
      self.poses.entry(i).or_default().push((index, target));
    }
    Ok(())
  }
}
