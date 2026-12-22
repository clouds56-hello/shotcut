//! Reusable solid assets and local lights. Geometry is expressed in model
//! coordinates. The layer owns its scale, orientation and material.
mod axes;
mod bounds;
use crate::{Error, Id, Stage, invalid};
pub use bounds::Bounds3;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, sync::Arc};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scene3D {
  #[serde(flatten)]
  pub stage: Stage,
  #[serde(default)]
  pub lighting: Lighting,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case", deny_unknown_fields)]
pub enum Geometry {
  Panel,
  Box,
  Sphere,
  Cylinder,
  Indexed {
    vertices: Arc<[Vertex]>,
    triangles: Arc<[[u32; 3]]>,
  },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vertex {
  pub position: [f32; 3],
  #[serde(default)]
  pub uv: [f32; 2],
  /// An omitted normal requests flat shading for this corner.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub normal: Option<[f32; 3]>,
}

/// The front of a triangle faces its geometric normal, independently
/// of any optional vertex normals used for smooth shading.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Faces {
  #[default]
  Both,
  Front,
  Back,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Material {
  pub faces: Faces,
  pub albedo: [f32; 3],
  pub unlit: bool,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub texture: Option<Id>,
}

impl Default for Material {
  fn default() -> Self {
    Self {
      albedo: [1.; 3],
      faces: Faces::Both,
      unlit: false,
      texture: None,
    }
  }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lighting {
  /// When placed inside a stage the instance can use the environment
  /// there. Its own lights still apply when filmed independently.
  #[serde(default)]
  pub use_parent: bool,
  #[serde(default)]
  pub ambient: [f32; 3],
  #[serde(default)]
  pub lights: Vec<Light>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Light {
  pub id: Id,
  /// Display RGB has already been converted to linear scene light.
  pub color: [f32; 3],
  #[serde(default = "unit")]
  pub intensity: f32,
  pub source: Emitter,
}

fn unit() -> f32 {
  1.
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Emitter {
  /// Direction from the subject to the light.
  Directional { toward: [f64; 3] },
  /// Distance at which intensity falls to one half.
  Point { position: [f64; 3], radius: f64 },
}

impl Default for Lighting {
  fn default() -> Self {
    Self {
      use_parent: false,
      ambient: [0.24, 0.25, 0.28],
      lights: vec![Light {
        id: "key".parse().expect("built-in light"),
        color: [1., 0.97, 0.9],
        intensity: 0.94,
        source: Emitter::Directional {
          toward: [-0.5, -0.6, 0.8],
        },
      }],
    }
  }
}

pub const MAX_LIGHTS: usize = 8;

fn tint(rgb: [f32; 3], max: f32) -> bool {
  rgb.into_iter().all(|v| (0.0..=max).contains(&v))
}

impl Geometry {
  pub fn label(&self) -> &'static str {
    match self {
      Self::Box => "Box",
      Self::Panel => "Panel",
      Self::Sphere => "Sphere",
      Self::Cylinder => "Cylinder",
      Self::Indexed { .. } => "Indexed mesh",
    }
  }
  pub fn triangle_count(&self) -> usize {
    match self {
      Self::Panel => 2,
      Self::Box => 12,
      Self::Sphere => 2 * Self::SEGMENTS * (Self::RINGS - 1),
      Self::Cylinder => 4 * Self::SEGMENTS,
      Self::Indexed { triangles, .. } => triangles.len(),
    }
  }
  pub const RINGS: usize = 20;
  pub const SEGMENTS: usize = 40;
  pub(crate) fn validate(&self, id: &Id) -> Result<(), Error> {
    let Self::Indexed {
      vertices,
      triangles,
    } = self
    else {
      return Ok(());
    };
    if !(3..=150_000).contains(&vertices.len()) || !(1..=200_000).contains(&triangles.len()) {
      return Err(invalid(id, "invalid vertex or triangle count"));
    }
    for v in vertices.iter() {
      if !v.position.into_iter().all(|x| x.abs() <= 1e4)
        || !v.uv.into_iter().all(|x| x.abs() <= 1e4)
        || v.normal.is_some_and(|n| {
          !n.into_iter().all(|x| x.abs() <= 1e6)
            || n.into_iter().map(|v| v * v).sum::<f32>() < 1e-12
        })
      {
        return Err(invalid(id, "invalid position, UV or normal"));
      }
    }
    for tri in triangles.iter() {
      if tri.iter().any(|&i| i as usize >= vertices.len()) {
        return Err(invalid(id, "triangle index outside vertex buffer"));
      }
      let [a, b, c] =
        tri.map(|i| euclid::default::Vector3D::from(vertices[i as usize].position.map(f64::from)));
      if (b - a).cross(c - a).square_length() <= 1e-24 {
        return Err(invalid(id, "degenerate triangle"));
      }
    }
    Ok(())
  }
}

impl Material {
  pub(crate) fn validate(&self, id: &Id) -> Result<(), Error> {
    if !tint(self.albedo, 1.) {
      return Err(invalid(id, "expected linear albedo components in [0, 1]"));
    }
    Ok(())
  }
}

impl Lighting {
  pub(crate) fn validate(&self, id: &Id) -> Result<(), Error> {
    let mut ids = BTreeSet::new();
    if !tint(self.ambient, 16.) || self.lights.len() > MAX_LIGHTS {
      return Err(invalid(id, "invalid ambient light or too many lights"));
    }
    for l in &self.lights {
      if !ids.insert(&l.id) {
        return Err(invalid(id, format!("duplicate light '{}'", l.id)));
      }
      let valid = match l.source {
        Emitter::Directional { toward } => {
          toward.into_iter().all(|e| e.abs() <= 1e7)
            && toward.into_iter().map(|x| x * x).sum::<f64>() >= 1e-12
        }
        Emitter::Point { position, radius } => {
          position.into_iter().all(|e| e.abs() <= 1e7) && (0.001..=1e7).contains(&radius)
        }
      };
      if !valid || !tint(l.color, 1.) || !(0.0..=64.).contains(&l.intensity) {
        return Err(invalid(id, format!("invalid light '{}'", l.id)));
      }
    }
    Ok(())
  }
}

impl Geometry {
  pub fn bounds(&self) -> Bounds3 {
    let Self::Indexed { vertices, .. } = self else {
      let half = if matches!(self, Self::Panel) { 0. } else { 0.5 };
      return Bounds3 {
        low: [-0.5, -0.5, -half],
        high: [0.5, 0.5, half],
      };
    };
    let (mut low, mut high) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for v in vertices.iter() {
      for (i, s) in v.position.map(f64::from).into_iter().enumerate() {
        low[i] = low[i].min(s);
        high[i] = high[i].max(s);
      }
    }
    Bounds3 { low, high }
  }

  /// A temporary neutral studio is only used to inspect a standalone asset.
  /// Fitting its bounds leaves the authored origin of every instance intact.
  pub(crate) fn preview(
    self: &Arc<Self>,
    id: &Id,
    at: crate::Time,
    bounds: Bounds3,
  ) -> crate::Content {
    use crate::{Content, Plane, Size, Transform};
    let Bounds3 {
      low: min,
      high: max,
    } = bounds;
    let diagonal = euclid::default::Vector3D::from(max) - euclid::default::Vector3D::from(min);
    let extent = 700. / diagonal.length().max(1e-8);
    let mut transform = Transform {
      width: extent,
      height: extent,
      depth: extent,
      ..Default::default()
    };
    let center = std::array::from_fn::<_, 3, _>(|i| 0.5 * (min[i] + max[i]) * extent);
    let offset = transform.orientation().transform_vector3d(center.into());
    transform.x = -offset.x;
    transform.y = -offset.y;
    transform.z = -offset.z;
    Content::Scene {
      scene: id.clone(),
      at,
      size: Size {
        width: 768,
        height: 768,
      },
      links: vec![],
      lighting: Some(Lighting::default()),
      layers: vec![Plane {
        blend: Default::default(),
        blend_space: Default::default(),
        layer: id.clone(),
        mesh: None,
        transform,
        opacity: 1.,
        content: Content::Geometry {
          asset: id.clone(),
          geometry: self.clone(),
          bounds,
          material: Material::default(),
          texture: None,
        },
      }],
    }
  }
}
