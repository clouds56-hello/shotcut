//! Invert the observer's parallel projection at a covered pixel. A panel
//! uses one affine basis, even when it is tilted. A deformed panel also
//! needs the inverse of the two triangles actually drawn per cell.
use super::{GuideLayer, Point};
use review_core::Mesh;

type Pair = [f64; 2];

fn coordinates([x, y]: Pair, [a, b]: Pair, right: Pair, down: Pair) -> Option<Pair> {
  let [c, d] = [right[0] - a, right[1] - b];
  let [e, f] = [down[0] - a, down[1] - b];
  let det = c * f - d * e;
  // There is no reliable surface coordinate on an edge-on panel.
  if det.abs() <= (c.hypot(d) * e.hypot(f) * 1e-7).max(1e-15) {
    return None;
  }
  let result = [
    ((x - a) * f - (y - b) * e) / det,
    ((y - b) * c - (x - a) * d) / det,
  ];
  result.into_iter().all(f64::is_finite).then_some(result)
}

const EPS: f64 = 2e-6;

fn unit(p: Pair) -> Option<Pair> {
  p.into_iter()
    .all(|v| (-EPS..=1. + EPS).contains(&v))
    .then(|| p.map(|v| v.clamp(0., 1.)))
}

fn material(mesh: &Mesh, p: Pair) -> Option<Pair> {
  if !mesh.valid() {
    return None;
  }
  let cols = usize::from(mesh.columns);
  let rows = usize::from(mesh.rows);
  let mut found: Option<Pair> = None;
  for y in 0..rows - 1 {
    for x in 0..cols - 1 {
      let i = y * cols + x;
      let tr = mesh.vertex(i + 1)?;
      let bl = mesh.vertex(i + cols)?;
      for second in [false, true] {
        let corner = mesh.vertex(if second { i + cols + 1 } else { i })?;
        let Some([u, v]) = coordinates(p, corner, tr, bl) else {
          continue;
        };
        if u < -EPS || v < -EPS || u + v > 1. + EPS {
          continue;
        }
        let [s, t] = if second { [1. - v, 1. - u] } else { [u, v] };
        let uv = unit([
          (x as f64 + s) / (cols - 1) as f64,
          (y as f64 + t) / (rows - 1) as f64,
        ])?;
        // Adjacent triangles agree on their shared edge. At a fold, the
        // layer ID alone cannot identify which texel covered the pixel.
        if let Some(old) = found
          && (old[0] - uv[0]).hypot(old[1] - uv[1]) > EPS * 4.
        {
          return None;
        }
        found = Some(uv);
      }
    }
  }
  found
}

impl GuideLayer {
  pub(super) fn panel_uv(&self, at: Point) -> Option<Pair> {
    if !self.panel {
      return None;
    }
    let [a, b, _, c] = self.outline;
    let p = coordinates(
      at.map(f64::from),
      a.map(f64::from),
      b.map(f64::from),
      c.map(f64::from),
    )?;
    match &self.mesh {
      Some(mesh) => material(mesh, p),
      None => unit(p),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn both_diagonals_and_shared_vertices_round_trip() {
    let mesh = Mesh {
      columns: 3,
      rows: 3,
      amount: 0.75,
      offsets: vec![
        [0., 0.],
        [-0.2, -0.12],
        [0., 0.],
        [-0.25, 0.],
        [0.23, -0.09],
        [0.1, 0.],
        [0., 0.],
        [0.05, 0.21],
        [0., 0.],
      ]
      .into(),
    };
    for x in 0..=16 {
      for y in 0..=16 {
        let uv = [x as f64 / 16., y as f64 / 16.];
        let q = material(&mesh, mesh.surface_uv(uv).unwrap()).unwrap();
        assert!((q[0] - uv[0]).hypot(q[1] - uv[1]) < 1e-10);
      }
    }
    assert!(material(&mesh, [1.9, -0.1]).is_none());
  }

  #[test]
  fn ambiguous_folds_and_degenerate_projections_have_no_unique_coordinate() {
    let fold = Mesh {
      columns: 2,
      rows: 2,
      amount: 1.,
      offsets: vec![[0., 0.], [0., 0.], [0., 0.], [-1., -1.]].into(),
    };
    assert!(material(&fold, [0.15, 0.2]).is_none());
    assert!(coordinates([0.5, 0.5], [0.25, 0.5], [0.75, 0.5], [1., 0.5]).is_none());
    assert!(coordinates([f64::NAN, 0.5], [0., 0.], [1., 0.], [0., 1.]).is_none());
  }
}
