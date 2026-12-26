//! Indexed shapes retain their triangle order, texture coordinates and
//! authored shading. Only an active placement needs its own vertices.
use super::LayerPose;
use crate::{Geometry, Vertex};
use euclid::default::Vector3D;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VertexTarget {
  pub offsets: Arc<[[f32; 3]]>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Blend {
  pub weight: f64,
  pub offsets: Arc<[[f32; 3]]>,
}

type Vector = Vector3D<f64>;

impl LayerPose {
  pub(crate) fn deform(&self, model: &Geometry) -> Option<Geometry> {
    if self.vertex_blends.is_empty() {
      return None;
    }
    let Geometry::Indexed {
      vertices,
      triangles,
    } = model
    else {
      unreachable!("validated indexed morph")
    };
    let mut posed = vertices.to_vec();
    for (i, vertex) in posed.iter_mut().enumerate() {
      let mut point = Vector::from(vertex.position.map(f64::from));
      for blend in &self.vertex_blends {
        point += Vector::from(blend.offsets[i].map(f64::from)) * blend.weight;
      }
      vertex.position = point.to_array().map(|x| x as f32);
    }
    if vertices.iter().any(|v| v.normal.is_some()) {
      follow_surface(vertices, &mut posed, triangles);
    }
    Some(Geometry::Indexed {
      vertices: posed.into(),
      triangles: triangles.clone(),
    })
  }
}

fn area(vertices: &[Vertex], indices: [u32; 3]) -> Vector {
  let [a, b, c] = indices.map(|i| Vector::from(vertices[i as usize].position.map(f64::from)));
  (b - a).cross(c - a)
}

fn follow_surface(rest: &[Vertex], posed: &mut [Vertex], triangles: &[[u32; 3]]) {
  let mut sums = vec![[Vector::zero(); 2]; rest.len()];
  for &tri in triangles {
    let before = area(rest, tri);
    let after = area(posed, tri);
    for i in tri {
      sums[i as usize][0] += before;
      sums[i as usize][1] += after;
    }
  }
  for (vertex, [from, to]) in posed.iter_mut().zip(sums) {
    let Some(normal) = vertex.normal else {
      continue;
    };
    let (Some(a), Some(b)) = (from.try_normalize(), to.try_normalize()) else {
      // An isolated corner or collapsed fan has no new orientation.
      continue;
    };
    // Shortest rotation from the rest fan to the deformed fan. Preserve
    // the artist's deviation from the geometric normal at a smooth edge.
    let n = Vector::from(normal.map(f64::from));
    let cosine = a.dot(b);
    let rotated = if cosine < -1. + 1e-10 {
      -n
    } else {
      let axis = a.cross(b);
      n + axis.cross(n) + axis.cross(axis.cross(n)) / (1. + cosine)
    };
    vertex.normal = Some(rotated.to_array().map(|x| x as f32));
  }
}
