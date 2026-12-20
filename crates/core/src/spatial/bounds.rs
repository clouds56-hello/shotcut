//! Model-space bounds are computed once per asset during validation. An
//! instance's inspection box also accounts for its pivot, nested stage
//! extents and current pose. This never changes authored anchors.
use crate::{Content, Geometry, Plane, Transform};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds3 {
  pub low: [f64; 3],
  pub high: [f64; 3],
}

impl Bounds3 {
  pub fn corners(self) -> impl Iterator<Item = [f64; 3]> {
    (0..8).map(move |corner| {
      std::array::from_fn(|i| {
        if corner & (1 << i) == 0 {
          self.low[i]
        } else {
          self.high[i]
        }
      })
    })
  }

  fn include(&mut self, point: [f64; 3]) {
    for (i, v) in point.into_iter().enumerate() {
      self.low[i] = self.low[i].min(v);
      self.high[i] = self.high[i].max(v);
    }
  }

  fn scaled(self, [x, y, z]: [f64; 3]) -> Self {
    let convert = |[a, b, c]: [f64; 3]| [a * x, b * y, c * z];
    Self {
      low: convert(self.low),
      high: convert(self.high),
    }
  }

  fn from_points(points: impl Iterator<Item = [f64; 3]>) -> Self {
    let mut bounds = Self {
      low: [f64::INFINITY; 3],
      high: [f64::NEG_INFINITY; 3],
    };
    for point in points {
      bounds.include(point);
    }
    bounds
  }
}

impl Plane {
  /// In the layer's own normalized space, centered at its authored pivot.
  pub fn model_bounds(&self) -> Bounds3 {
    if let Some(mesh) = &self.mesh
      && mesh.valid()
    {
      let columns = mesh.columns as usize;
      return Bounds3::from_points(mesh.offsets.iter().enumerate().map(|(i, [a, b])| {
        let u = (i % columns) as f64 / f64::from(mesh.columns - 1);
        let v = (i / columns) as f64 / f64::from(mesh.rows - 1);
        [
          u + f64::from(*a) * mesh.amount - 0.5,
          v + f64::from(*b) * mesh.amount - 0.5,
          0.,
        ]
      }));
    }
    match &self.content {
      Content::Geometry { bounds, .. } => *bounds,
      Content::Scene { layers, size, .. } if !layers.is_empty() => {
        let bounds = Bounds3::from_points(layers.iter().flat_map(|layer| {
          layer
            .model_bounds()
            .corners()
            .map(|p| layer.transform.point3(p.map(|v| v + 0.5)))
        }));
        bounds.scaled([1. / f64::from(size.width), 1. / f64::from(size.height), 1.])
      }
      _ => Geometry::Panel.bounds(),
    }
  }

  /// An oriented box in the containing scene. A card has zero thickness.
  pub fn inspection_box(&self) -> Transform {
    let t = self.transform;
    let bounds = self.model_bounds();
    let [x, y, z] = t.point3(std::array::from_fn(|i| {
      0.5 * (1. + bounds.low[i] + bounds.high[i])
    }));
    let [width, height, depth] =
      std::array::from_fn(|i| (bounds.high[i] - bounds.low[i]) * [t.width, t.height, t.depth][i]);
    Transform {
      x,
      y,
      z,
      width,
      height,
      depth,
      ..t
    }
  }
}
