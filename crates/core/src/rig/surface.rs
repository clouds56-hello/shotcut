//! Use the same two triangles per cell as both the flat image shader
//! and the spatial panel builder. Texture coordinates refer to material
//! points, even if a fold hides that part of the picture.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnchorSpace {
  #[default]
  Rigid,
  Surface,
}

impl AnchorSpace {
  pub(super) fn rigid(&self) -> bool {
    *self == Self::Rigid
  }
}

impl Mesh {
  /// Panel coordinates of one posed vertex, indexed in row-major order.
  pub fn vertex(&self, i: usize) -> Option<[f64; 2]> {
    let columns = usize::from(self.columns);
    if columns < 2 || self.rows < 2 || i >= columns * usize::from(self.rows) {
      return None;
    }
    let [dx, dy] = self.offsets.get(i)?.map(f64::from);
    Some([
      (i % columns) as f64 / f64::from(self.columns - 1) + dx * self.amount,
      (i / columns) as f64 / f64::from(self.rows - 1) + dy * self.amount,
    ])
  }

  /// Map texture coordinates to a point on this posed panel, in
  /// fractions of the original width and height. Folds may extend
  /// beyond the image. A bilinear interpolation would drift within
  /// either triangle whenever the four displacements differ.
  pub fn surface_uv(&self, [u, v]: [f64; 2]) -> Option<[f64; 2]> {
    if !(0.0..=1.).contains(&u)
      || !(0.0..=1.).contains(&v)
      || !(2..=64).contains(&self.columns)
      || !(2..=64).contains(&self.rows)
    {
      return None;
    }
    let cell = |p: f64, count: u16| {
      let next = p * f64::from(count - 1);
      let start = (next.floor() as usize).min(usize::from(count) - 2);
      (start, next - start as f64)
    };
    let (col, x) = cell(u, self.columns);
    let (row, y) = cell(v, self.rows);
    let pitch = usize::from(self.columns);
    let first = row * pitch + col;
    let offset = |i: usize| self.offsets.get(i).map(|p| p.map(f64::from));
    let tr = offset(first + 1)?;
    let bl = offset(first + pitch)?;
    let (corner, a, b, c) = if x + y <= 1. {
      (offset(first)?, 1. - x - y, x, y)
    } else {
      (offset(first + pitch + 1)?, x + y - 1., 1. - y, 1. - x)
    };
    Some(std::array::from_fn(|i| {
      [u, v][i] + self.amount * (a * corner[i] + b * tr[i] + c * bl[i])
    }))
  }
}

impl LayerPose {
  pub(super) fn anchor(&self, anchor: &Anchor) -> Result<[f64; 3], Error> {
    anchor.locate(self.world, self.mesh.as_ref())
  }
}

impl Anchor {
  /// A visible picture plane and its full layer pose use the same map.
  pub(crate) fn locate(&self, world: Transform, mesh: Option<&Mesh>) -> Result<[f64; 3], Error> {
    match self.space {
      AnchorSpace::Rigid => Ok(if self.depth == 0.5 {
        world.point(self.uv)
      } else {
        world.point3([self.uv[0], self.uv[1], self.depth])
      }),
      AnchorSpace::Surface => {
        let uv = mesh
          .filter(|_| self.depth == 0.5)
          .and_then(|m| m.surface_uv(self.uv))
          .ok_or_else(|| {
            invalid(
              &self.layer,
              "a surface anchor needs a mesh and a point on its middle plane",
            )
          })?;
        Ok(world.point(uv))
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn interpolation_obeys_the_rendered_diagonal_outer_vertices_and_amount() {
    let mut m = Mesh {
      columns: 3,
      rows: 3,
      amount: 0.5,
      offsets: vec![
        [0., 0.],
        [0., 0.],
        [0., 0.],
        [0., 0.],
        [0.5, -0.25],
        [0.25, 0.5],
        [0., 0.],
        [-0.5, 0.25],
        [0.25, 0.75],
      ]
      .into(),
    };
    // The center displacement does not influence the first triangle.
    assert_eq!(m.surface_uv([0.125, 0.125]), Some([0.125, 0.125]));
    assert_eq!(m.surface_uv([0.25, 0.25]), Some([0.25, 0.25]));
    assert_eq!(m.surface_uv([0.375, 0.375]), Some([0.5, 0.3125]));
    assert_eq!(m.surface_uv([0.625, 0.625]), Some([0.71875, 0.65625]));
    assert_eq!(m.surface_uv([0.5, 0.5]), Some([0.75, 0.375]));
    assert_eq!(m.surface_uv([1., 1.]), Some([1.125, 1.375]));
    assert_eq!(m.surface_uv([1., 0.5]), Some([1.125, 0.75]));
    assert_eq!(m.surface_uv([-0.01, 0.5]), None);
    m.amount = 0.;
    assert_eq!(m.surface_uv([0.75, 0.875]), Some([0.75, 0.875]));
  }
}
