//! Device-owned mesh buffers. Shared assets reuse the same upload across
//! instances and frames. Deformation grids use their sampled positions.
use super::Surface;
use crate::Gpu;
use anyhow::{Result, ensure};
use euclid::default::Vector3D;
use review_core::{Geometry, Mesh};
use std::{collections::VecDeque, sync::Arc};
use wgpu::util::DeviceExt;

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Corner {
  position: [f32; 3],
  normal: [f32; 3],
  uv: [f32; 2],
}
impl Corner {
  fn new(position: [f32; 3], normal: [f32; 3], uv: [f32; 2]) -> Self {
    Self {
      position,
      normal,
      uv,
    }
  }
}

#[derive(Clone)]
pub(super) struct Shape {
  buffer: wgpu::Buffer,
  count: u32,
}
impl Shape {
  pub fn layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRIBUTES: [wgpu::VertexAttribute; 3] =
      wgpu::vertex_attr_array![0=> Float32x3,1=>Float32x3,2=>Float32x2];
    wgpu::VertexBufferLayout {
      array_stride: std::mem::size_of::<Corner>() as u64,
      step_mode: wgpu::VertexStepMode::Vertex,
      attributes: &ATTRIBUTES,
    }
  }

  pub fn triangles(&self) -> u32 {
    self.count / 3
  }

  pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, sample: u32) {
    pass.set_vertex_buffer(0, self.buffer.slice(..));
    pass.draw(0..self.count, sample..sample + 1);
  }
}

#[derive(Default)]
pub(super) struct Cache {
  entries: VecDeque<(Arc<Geometry>, Shape)>,
  bytes: u64,
}

impl Cache {
  pub(super) fn get(&mut self, gpu: &Gpu, surface: &Surface) -> Result<Shape> {
    let geometry = &surface.geometry;
    let reusable = surface.grid.is_none();
    if reusable
      && let Some(i) = self.entries.iter().position(|(key, _)| {
        Arc::ptr_eq(geometry, key)
          || (!matches!(geometry.as_ref(), Geometry::Indexed { .. }) && geometry == key)
      })
    {
      let pair = self.entries.remove(i).unwrap();
      let out = pair.1.clone();
      self.entries.push_back(pair);
      return Ok(out);
    }
    let corners = vertices(geometry, surface.grid.as_ref())?;
    let buffer = gpu
      .device
      .create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("spatial geometry"),
        contents: bytemuck::cast_slice(&corners),
        usage: wgpu::BufferUsages::VERTEX,
      });
    let shape = Shape {
      buffer,
      count: corners.len() as u32,
    };
    if reusable {
      self.bytes += shape.buffer.size();
      self.entries.push_back((geometry.clone(), shape.clone()));
      while self.bytes > 64 * 1024 * 1024 || self.entries.len() > 128 {
        let (_, old) = self.entries.pop_front().unwrap();
        self.bytes -= old.buffer.size();
      }
    }
    Ok(shape)
  }
}

fn vertices(g: &Geometry, grid: Option<&Mesh>) -> Result<Vec<Corner>> {
  let mut out = vec![];
  let uv = [[0., 0.], [1., 0.], [0., 1.], [1., 1.]];
  let quad = |out: &mut Vec<Corner>, corners: [Corner; 4]| {
    out.extend([0, 1, 2, 2, 1, 3].map(|i| corners[i]));
  };
  match g {
    Geometry::Panel => {
      let nx = grid.map_or(2, |m| m.columns as usize);
      let ny = grid.map_or(2, |m| m.rows as usize);
      let corner = |x: usize, y: usize| {
        let uv = [x as f32 / (nx - 1) as f32, y as f32 / (ny - 1) as f32];
        let off = grid.map_or([0.; 2], |m| {
          m.offsets[y * nx + x].map(|d| d * m.amount as f32)
        });
        Corner::new(
          [uv[0] + off[0] - 0.5, uv[1] + off[1] - 0.5, 0.],
          [0., 0., 1.],
          uv,
        )
      };
      for y in 0..ny - 1 {
        for x in 0..nx - 1 {
          quad(
            &mut out,
            [
              corner(x, y),
              corner(x + 1, y),
              corner(x, y + 1),
              corner(x + 1, y + 1),
            ],
          );
        }
      }
    }
    Geometry::Box => {
      for (x, y, z) in [
        ([1., 0., 0.], [0., 1., 0.], [0., 0., 1.]),
        ([-1., 0., 0.], [0., 1., 0.], [0., 0., -1.]),
        ([0., 0., -1.], [0., 1., 0.], [1., 0., 0.]),
        ([0., 0., 1.], [0., 1., 0.], [-1., 0., 0.]),
        ([1., 0., 0.], [0., 0., -1.], [0., 1., 0.]),
        ([1., 0., 0.], [0., 0., 1.], [0., -1., 0.]),
      ] {
        quad(
          &mut out,
          uv.map(|[u, v]| {
            let p = std::array::from_fn(|i| (u - 0.5) * x[i] + (v - 0.5) * y[i] + 0.5 * z[i]);
            Corner::new(p, z, [u, v])
          }),
        );
      }
    }
    Geometry::Indexed {
      vertices,
      triangles,
    } => {
      ensure!(
        (1..=200_000).contains(&triangles.len()),
        "invalid triangle count"
      );
      out.reserve(triangles.len() * 3);
      for indices in triangles.iter() {
        ensure!(
          indices.iter().all(|&i| (i as usize) < vertices.len()),
          "bad triangle index"
        );
        let v = indices.map(|i| vertices[i as usize]);
        let [a, b, c] = v.map(|p| Vector3D::from(p.position));
        // A signed weight may collapse a face at an intermediate pose.
        let face = (b - a)
          .cross(c - a)
          .try_normalize()
          .map_or([0., 0., 1.], |n| n.to_array());
        out.extend(v.map(|p| Corner::new(p.position, p.normal.unwrap_or(face), p.uv)));
      }
    }

    Geometry::Sphere | Geometry::Cylinder => {
      const N: usize = Geometry::SEGMENTS;
      const R: usize = Geometry::RINGS;
      let angle = |i: usize| {
        let u = i as f32 / N as f32;
        let (s, c) = ((u - 0.5) * std::f32::consts::TAU).sin_cos();
        (s, c, u)
      };
      for i in 0..N {
        if matches!(g, Geometry::Sphere) {
          let corner = |i: usize, j: usize| {
            let (s, c, u) = angle(i);
            let v = j as f32 / R as f32;
            let (y, r) = ((v - 0.5) * std::f32::consts::PI).sin_cos();
            let n = [r * s, y, r * c];
            Corner::new(n.map(|x| x * 0.5), n, [u, v])
          };
          for j in 0..R {
            let a = corner(i, j);
            let b = corner(i + 1, j);
            let c = corner(i, j + 1);
            let d = corner(i + 1, j + 1);
            if j > 0 {
              out.extend([a, b, c]);
            }
            if j + 1 < R {
              out.extend([c, b, d]);
            }
          }
        } else {
          let side = |i: usize, y: f32| {
            let (s, c, u) = angle(i);
            Corner::new([0.5 * s, y, 0.5 * c], [s, 0., c], [u, y + 0.5])
          };
          quad(
            &mut out,
            [
              side(i, -0.5),
              side(i + 1, -0.5),
              side(i, 0.5),
              side(i + 1, 0.5),
            ],
          );
          for y in [-0.5, 0.5] {
            let n = [0., y * 2., 0.];
            let end = |i: usize| {
              let (s, c, _) = angle(i);
              Corner::new([0.5 * s, y, 0.5 * c], n, [0.5 + 0.5 * s, 0.5 - y * c])
            };
            let (a, b) = if y > 0. { (i, i + 1) } else { (i + 1, i) };
            out.extend([Corner::new([0., y, 0.], n, [0.5; 2]), end(a), end(b)]);
          }
        }
      }
    }
  }
  ensure!(
    out.iter().all(|v| v
      .position
      .iter()
      .chain(&v.normal)
      .chain(&v.uv)
      .all(|x| x.is_finite())),
    "invalid geometry data"
  );
  Ok(out)
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn generated_shapes_have_complete_triangles_and_valid_normals() {
    for g in [
      Geometry::Panel,
      Geometry::Box,
      Geometry::Sphere,
      Geometry::Cylinder,
    ] {
      let v = vertices(&g, None).unwrap();
      assert_eq!(v.len(), 3 * g.triangle_count());
      for triangle in v.as_chunks::<3>().0 {
        let p = |i: usize| Vector3D::from(triangle[i].position);
        let cross = (p(1) - p(0)).cross(p(2) - p(0));
        assert!(cross.square_length() > 1e-12);
        for vertex in triangle {
          assert!(
            cross.dot(Vector3D::from(vertex.normal)) > 0.,
            "inverted face in {g:?}"
          );
          assert!((Vector3D::from(vertex.normal).square_length() - 1.).abs() < 1e-5);
          assert!(vertex.uv.iter().all(|u| (0.0..=1.).contains(u)));
        }
      }
    }
  }
}
