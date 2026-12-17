//! Both the Inspector and scene.apply edit evaluated values on the output
//! clock. Placement keys remain local to the placement, even on a hold.
mod entry;
mod movement;
use super::*;
use crate::scene::{Camera, Pose, PoseKey};
pub(in crate::review) use entry::Entry;
pub(super) use movement::Plane;
pub(in crate::review) use movement::Slide;
use std::collections::BTreeMap;

pub(super) type Fields = BTreeMap<Field, f32>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum Field {
  X,
  Y,
  Z,
  Width,
  Height,
  RotationX,
  RotationY,
  RotationZ,
  Zoom,
  FocusZ,
  Aperture,
  Opacity,
  Exposure,
  Saturation,
  Glow,
  Blur,
  CropLeft,
  CropTop,
  CropRight,
  CropBottom,
}

use Field::*;
const CAMERA: &[Field] = &[
  X, Y, Z, Zoom, FocusZ, Aperture, RotationX, RotationY, RotationZ,
];
const POSE: &[Field] = &[
  X, Y, Z, Width, Height, RotationX, RotationY, RotationZ, Opacity, Exposure, Saturation, Glow,
  Blur, CropLeft, CropTop, CropRight, CropBottom,
];

pub(in crate::review) fn adjust_fields() -> Value {
  json!({"camera":CAMERA,"pose":POSE})
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::review) enum Sample {
  Pose(Pose),
  Camera(Camera),
}

impl Sample {
  fn slot(&mut self, field: Field) -> Option<&mut f32> {
    Some(match self {
      Self::Camera(c) => match field {
        X => &mut c.x,
        Y => &mut c.y,
        Z => &mut c.z,
        RotationX => &mut c.rotation[0],
        RotationY => &mut c.rotation[1],
        RotationZ => &mut c.rotation[2],
        Zoom => &mut c.zoom,
        FocusZ => &mut c.focus_z,
        Aperture => &mut c.aperture,
        _ => return None,
      },
      Self::Pose(p) => match field {
        X => &mut p.x,
        Y => &mut p.y,
        Z => &mut p.z,
        Width => &mut p.width,
        Height => &mut p.height,
        RotationX => &mut p.rotation[0],
        RotationY => &mut p.rotation[1],
        RotationZ => &mut p.rotation[2],
        Opacity => &mut p.opacity,
        Exposure => &mut p.exposure,
        Saturation => &mut p.saturation,
        Glow => &mut p.glow,
        Blur => &mut p.blur,
        CropLeft => &mut p.crop[0],
        CropTop => &mut p.crop[1],
        CropRight => &mut p.crop[2],
        CropBottom => &mut p.crop[3],
        _ => return None,
      },
    })
  }

  pub(in crate::review) fn differences(
    mut self,
    mut other: Self,
  ) -> impl Iterator<Item = (Field, f32, f32)> {
    let fields = match self {
      Self::Camera(_) => CAMERA,
      Self::Pose(_) => POSE,
    };
    fields.iter().copied().filter_map(move |field| {
      let from = *self.slot(field)?;
      let to = *other.slot(field)?;
      (from != to).then_some((field, from, to))
    })
  }

  fn valid(self) -> bool {
    match self {
      Self::Camera(c) => c.valid(),
      Self::Pose(p) => p.valid(),
    }
  }
}

/// A single in-progress gesture. Only the preview worker owns the
/// temporary scene. History, sample requests and export use the recipe.
#[derive(Clone, PartialEq)]
pub(in crate::review) struct Trial {
  generation: u64,
  id: String,
  time_ms: u64,
  pub(in crate::review) frame_ms: u64,
  values: Fields,
}

impl Trial {
  pub(in crate::review) fn same_gesture(&self, other: &Self) -> bool {
    self.generation == other.generation
      && self.id == other.id
      && self.frame_ms == other.frame_ms
      && self.time_ms == other.time_ms
      && self.values.keys().eq(other.values.keys())
  }

  // Requests within one gesture set the same fields to absolute values
  // on the same key. Repeated previews only replace those fields.
  pub(in crate::review) fn apply(self, stage: &mut Stage, duration: u64) -> Result<(), String> {
    Edit::Adjust {
      values: self.values,
      key: false,
    }
    .apply(stage, &self.id, self.time_ms, duration)
  }
}

pub(super) enum Edit {
  Adjust { values: Fields, key: bool },
  Key(bool),
}

impl Edit {
  fn changed(&self, mut sample: Sample) -> Result<Sample, String> {
    if let Self::Adjust { values, .. } = self {
      for (&field, &value) in values {
        *sample
          .slot(field)
          .ok_or_else(|| format!("The selected target has no {field:?} control."))? = value;
      }
      if !sample.valid() {
        return Err("Check the numeric limits and keep a nonempty crop inside the picture.".into());
      }
    }
    Ok(sample)
  }

  pub(super) fn apply(
    self,
    stage: &mut Stage,
    id: &str,
    at: u64,
    duration: u64,
  ) -> Result<(), String> {
    if at > duration {
      return Err("Choose an output time inside the sequence.".into());
    }
    if id == "camera" {
      let sample = stage.camera_at(at);
      let Sample::Camera(value) = self.changed(Sample::Camera(sample))? else {
        unreachable!()
      };
      let position = stage
        .camera_keys
        .binary_search_by_key(&at, |key| key.time_ms);
      self.write(
        &mut stage.camera,
        &mut stage.camera_keys,
        position,
        sample,
        value,
        |camera| CameraKey {
          time_ms: at,
          camera,
        },
      );
    } else {
      let (surface, local) = if id == "primary" {
        (&mut stage.primary, at)
      } else {
        let p = stage.placement_mut(id)?;
        // A key at the exclusive end controls interpolation up to the last
        // visible frame. It must never select the next item on this track.
        if at < p.start_ms || at > p.end_ms || p.start_ms >= duration {
          return Err("Choose an output time inside the named placement.".into());
        }
        (&mut p.surface, at - p.start_ms)
      };
      let sample = surface.pose_at(local);
      let Sample::Pose(value) = self.changed(Sample::Pose(sample))? else {
        unreachable!()
      };
      let position = surface.keys.binary_search_by_key(&local, |key| key.time_ms);
      self.write(
        &mut surface.pose,
        &mut surface.keys,
        position,
        sample,
        value,
        |pose| PoseKey {
          time_ms: local,
          pose,
        },
      );
    }
    Ok(())
  }

  fn write<V: Copy + PartialEq, K>(
    &self,
    base: &mut V,
    keys: &mut Vec<K>,
    position: Result<usize, usize>,
    sample: V,
    value: V,
    create: impl FnOnce(V) -> K,
  ) {
    match self {
      Self::Key(false) => {
        if let Ok(i) = position {
          keys.remove(i);
          if keys.is_empty() {
            *base = sample;
          }
        }
      }
      Self::Adjust { key: false, .. } if value == sample => {}
      Self::Adjust { key: false, .. } if keys.is_empty() => *base = value,
      _ => match position {
        Ok(i) => keys[i] = create(value),
        Err(i) => keys.insert(i, create(value)),
      },
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn adjust(stage: &mut Stage, id: &str, at: u64, values: Fields, key: bool) {
    Edit::Adjust { values, key }
      .apply(stage, id, at, 1200)
      .unwrap()
  }

  #[test]
  fn placement_edits_sample_the_local_clock_and_keep_adjacent_keys() {
    let mut stage:Stage=serde_json::from_value(json!({"tracks":[{"id":"v","placements":[
      {"id":"overlay","start_ms":400,"end_ms":900,"source":{"kind":"solid","color":[0,0,1,1]},
       "surface":{"keys":[{"time_ms":0,"pose":{"x":0.25,"rotation":[0,5,0]}},{"time_ms":500,"pose":{"x":0.75,"rotation":[0,15,0]}}]}}
    ]}]})).unwrap();
    let keys = |stage: &Stage| stage.tracks[0].placements[0].surface.keys.clone();
    let original = keys(&stage);
    adjust(&mut stage, "overlay", 650, Fields::from([(X, 0.5)]), false);
    assert_eq!(keys(&stage), original);
    adjust(
      &mut stage,
      "overlay",
      650,
      Fields::from([(RotationZ, -7.625), (Opacity, 0.85)]),
      false,
    );
    let added = keys(&stage);
    assert_eq!(added.len(), 3);
    assert_eq!(added[0], original[0]);
    assert_eq!(added[2], original[1]);
    assert_eq!(added[1].time_ms, 250);
    assert_eq!(added[1].pose.rotation, [0., 10., -7.625]);
    assert_eq!(added[1].pose.opacity, 0.85);
    assert_eq!(added[1].pose.x, 0.5);
    adjust(
      &mut stage,
      "overlay",
      900,
      Fields::from([(X, 0.5275)]),
      false,
    );
    let last = keys(&stage);
    assert_eq!(last.len(), 3);
    assert_eq!(last[2].time_ms, 500);
    assert_eq!(last[2].pose.x, 0.5275);
    for at in [399, 901] {
      assert!(
        Edit::Key(true)
          .apply(&mut stage, "overlay", at, 1200)
          .is_err()
      );
    }
    assert_eq!(keys(&stage), last);
  }

  #[test]
  fn static_controls_explicit_keys_and_last_key_removal_preserve_the_pose() {
    let mut stage = Stage::default();
    adjust(
      &mut stage,
      "primary",
      340,
      Fields::from([(Width, 0.58), (CropRight, 0.3)]),
      false,
    );
    assert_eq!(stage.primary.pose.width, 0.58);
    assert!(stage.primary.keys.is_empty());
    // Both bounds move in one valid edit, even though setting the left
    // bound separately would produce a negative width.
    adjust(
      &mut stage,
      "primary",
      340,
      Fields::from([(CropLeft, 0.65), (CropRight, 0.95)]),
      true,
    );
    assert_eq!(stage.primary.keys.len(), 1);
    for enabled in [true, false, false] {
      Edit::Key(enabled)
        .apply(&mut stage, "primary", 340, 1200)
        .unwrap();
    }
    assert!(stage.primary.keys.is_empty());
    assert_eq!(stage.primary.pose.crop, [0.65, 0., 0.95, 1.]);
    assert_eq!(stage.primary.pose.width, 0.58);
    adjust(
      &mut stage,
      "camera",
      1200,
      Fields::from([(Zoom, 1.125), (RotationY, 45.)]),
      true,
    );
    adjust(
      &mut stage,
      "camera",
      600,
      Fields::from([(FocusZ, 0.83), (Aperture, 3.75)]),
      false,
    );
    assert_eq!(stage.camera_keys.len(), 2);
    let camera = stage.camera_at(600);
    assert_eq!(camera.zoom, 1.0625);
    assert_eq!(camera.rotation, [0., 22.5, 0.]);
    assert_eq!((camera.aperture, camera.focus_z), (3.75, 0.83));
  }

  #[test]
  fn invalid_controls_leave_no_partial_change() {
    let original = Stage::default();
    for (id, at, field, value) in [
      ("missing", 32, X, 0.),
      ("primary", 450, Zoom, 2.),
      ("camera", 10, Opacity, 0.5),
      ("primary", 1201, X, 0.),
      ("camera", 1201, X, 0.),
      ("camera", 800, Aperture, 65.),
      ("primary", 12, CropLeft, 0.99999),
      ("primary", 0, RotationX, 36001.),
      ("primary", 120, Exposure, 8.1),
      ("camera", 120, Zoom, 0.),
      ("primary", 5, Width, 0.),
    ] {
      let mut stage = original.clone();
      let changed = Edit::Adjust {
        values: Fields::from([(Y, 0.17), (field, value)]),
        key: true,
      };
      assert!(changed.apply(&mut stage, id, at, 1200).is_err());
      assert_eq!(stage, original)
    }
  }
}
