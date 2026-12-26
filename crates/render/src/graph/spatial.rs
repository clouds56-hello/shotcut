//! Turn a posed stage into world transforms and texture dependencies.
//! Only spatial shots request a depth target.
use super::{Graph, Pass};
use crate::{GuideLayer, GuideLight, GuideLink, observer::Orbit};
use anyhow::{Context, Result, ensure};
use euclid::default::Transform3D;
use review_core::{
  Camera, Content, Emitter, Geometry, Mesh, Picture, Projection, SampledLighting, Size, Transform,
};
use std::sync::Arc;

type Matrix = Transform3D<f64>;

pub(crate) struct StagePass {
  pub size: Size,
  pub surfaces: Vec<Surface>,
  /// Gate displacement per scene unit of axial error and pupil radius.
  pub lens: [f32; 4],
}
pub(crate) struct Surface {
  pub slot: u32,
  pub input: Option<usize>,
  pub geometry: Arc<Geometry>,
  pub grid: Option<Mesh>,
  pub lighting: Arc<SampledLighting>,
  pub unlit: bool,
  pub specular: Option<review_core::Specular>,
  pub eye: [f32; 4],
  pub faces: review_core::Faces,
  pub tint: [f32; 4],
  pub world: [[f32; 4]; 4],
  pub normal: [[f32; 4]; 4],
  pub clip: [[f32; 4]; 4],
  axial: f64,
  pub depth_range: [f64; 2],
}

pub(super) fn is_stage(p: &Picture) -> bool {
  matches!(
    p.content,
    Content::Scene {
      lighting: Some(_),
      ..
    }
  )
}

struct View {
  orbit: Option<Orbit>,
  camera: Camera,
  xy: [f64; 2],
  distance: Option<f64>,
  eye: [f32; 4],
  lens: [f32; 4],
}

impl View {
  fn new(p: &Picture, orbit: Option<Orbit>) -> Self {
    let camera = p.camera;
    let distance = match (orbit, camera.projection) {
      (None, Projection::Perspective { distance }) => Some(distance),
      _ => None,
    };
    let k = 2. * camera.fit(p.content.size(), p.size) * distance.unwrap_or(1.);
    // A perspective eye is a world point. For a parallel projection the
    // view vector stays constant even when the camera moves sideways.
    let (eye, w) = if let Some(observer) = orbit {
      (observer.toward_eye(), 0.)
    } else if let Some(d) = distance {
      (camera.world([0., 0., d]), 1.)
    } else {
      (camera.axes()[2], 0.)
    };
    let [x, y, z] = eye.map(|v| v as f32);
    let xy = [k / f64::from(p.size.width), -k / f64::from(p.size.height)];
    let lens = match (distance, camera.lens) {
      (Some(_), Some(l)) if l.aperture > 0. => {
        let v = 0.5 * l.aperture / l.focus_distance;
        [
          (xy[0] * v) as f32,
          (xy[1] * v) as f32,
          l.focus_distance as f32,
          1.,
        ]
      }
      _ => [0.; 4],
    };
    Self {
      orbit,
      camera,
      xy,
      distance,
      eye: [x, y, z, w],
      lens,
    }
  }

  // The orthographic Z range is fitted once all surfaces are known.
  // Perspective uses reverse Z with an infinite far plane. W stays linear
  // in world depth through clipping and perspective interpolation.
  fn project(&self, world: [f64; 3]) -> ([f64; 4], f64) {
    if let Some(o) = self.orbit {
      let [x, y, z] = o.clip(world);
      return ([x, y, z, 1.], z);
    }
    let [x, y, z] = self.camera.local(world);
    let [d, w] = match self.distance {
      None => [z, 1.],
      Some(distance) => [distance * 1e-5, distance - z],
    };
    ([x * self.xy[0], y * self.xy[1], d, w], z)
  }
}

fn placement(t: Transform, child_size: Size, parent: &Matrix) -> Matrix {
  let [mut x, mut y, z] = t.axes();
  for v in &mut x {
    *v /= f64::from(child_size.width);
  }
  for v in &mut y {
    *v /= f64::from(child_size.height);
  }
  let v = |[a, b, c]: [f64; 3]| [a, b, c, 0.];
  Matrix::from_arrays([v(x), v(y), v(z), [t.x, t.y, t.z, 1.]]).then(parent)
}
fn point(m: &Matrix, v: [f64; 3]) -> [f64; 3] {
  let h = m.transform_point3d_homogeneous(v.into());
  [h.x, h.y, h.z]
}

fn lights(lighting: &SampledLighting, m: &Matrix) -> Result<Arc<SampledLighting>> {
  let mut local = lighting.clone();
  for light in &mut local.lights {
    match &mut light.source {
      Emitter::Directional { toward } => {
        let v = m.transform_vector3d((*toward).into());
        ensure!(
          v.square_length() > 0. && v.square_length().is_finite(),
          "invalid light direction"
        );
        *toward = v.normalize().to_array();
      }
      Emitter::Point { position, radius } => {
        *position = point(m, *position);
        *radius *= m.determinant().abs().cbrt();
        ensure!(
          (*radius as f32).is_normal() && position.iter().all(|v| (*v as f32).is_finite()),
          "point light out of range"
        );
      }
    }
  }
  Ok(Arc::new(local))
}

struct Visit<'a> {
  graph: &'a mut Graph,
  view: View,
  surfaces: Vec<Surface>,
  extent: f64,
}

impl Graph {
  pub(super) fn stage(&mut self, p: &Picture, size: Size, orbit: Option<Orbit>) -> Result<usize> {
    let mut visit = Visit {
      graph: self,
      view: View::new(p, orbit),
      surfaces: vec![],
      extent: 1.,
    };
    visit.room(&p.content, Matrix::identity(), 1., None, None)?;
    let Visit {
      view,
      mut surfaces,
      extent,
      ..
    } = visit;
    ensure!(
      extent.is_finite() && extent <= 1e28,
      "spatial depth out of range"
    );
    if view.distance.is_none() {
      for surface in &mut surfaces {
        for row in &mut surface.clip {
          row[2] *= (0.49 / extent) as f32;
        }
        surface.clip[3][2] += 0.5;
      }
    }
    // The depth buffer resolves actual intersections. For a tie,
    // including signed zero, keep declaration order.
    surfaces.sort_by(|a, b| {
      a.axial
        .partial_cmp(&b.axial)
        .unwrap_or(std::cmp::Ordering::Equal)
    });
    Ok(self.add(Pass::Spatial(Box::new(StagePass {
      size,
      surfaces,
      lens: view.lens,
    }))))
  }
}

impl Visit<'_> {
  fn room(
    &mut self,
    content: &Content,
    world: Matrix,
    opacity: f64,
    parent: Option<&Arc<SampledLighting>>,
    sheet: Option<(&Matrix, f64)>,
  ) -> Result<()> {
    let Content::Scene {
      scene,
      size,
      lighting: environment,
      layers,
      links,
      ..
    } = content
    else {
      anyhow::bail!("expected a spatial stage");
    };
    let lighting = match environment {
      Some(local) if !local.use_parent || parent.is_none() => lights(local, &world)?,
      Some(_) => parent.context("missing parent light")?.clone(),
      None => parent.context("missing stage lighting")?.clone(),
    };
    if let Some(orbit) = self.view.orbit {
      if environment
        .as_ref()
        .is_some_and(|l| !l.use_parent || parent.is_none())
      {
        let origin = point(&world, [0.; 3]);
        let reach = f64::from(size.width.min(size.height)) * world.determinant().abs().cbrt();
        self
          .graph
          .lights
          .extend(lighting.lights.iter().map(|light| {
            let (center, tip) = match light.source {
              Emitter::Point { position, .. } => (orbit.point(position), None),
              Emitter::Directional { toward } => {
                let at =
                  |k: f64| orbit.point(std::array::from_fn(|i| origin[i] + k * reach * toward[i]));
                (at(0.46), Some(at(0.33)))
              }
            };
            GuideLight {
              id: light.id.clone(),
              color: light.color,
              center,
              tip,
            }
          }));
      }
      self.graph.links.extend(links.iter().map(|link| GuideLink {
        scene: scene.clone(),
        layer: link.layer.clone(),
        kind: link.kind,
        from: orbit.point(point(&world, link.from)),
        to: orbit.point(point(&world, link.to)),
      }));
    }
    // Anchor the paint order to the first 2D parent. Nesting a flat
    // group only changes its local Z offset, never the normal. Artwork
    // at the same depth stays together even if the group's center is
    // closer to the eye than the drawing it overlaps.
    let sheet = environment.is_none().then(|| sheet.unwrap_or((&world, 0.)));
    for layer in layers {
      let nested = matches!(layer.content, Content::Scene { .. });
      let t = layer.transform;
      let model = placement(
        t,
        if nested {
          layer.content.size()
        } else {
          Size {
            width: 1,
            height: 1,
          }
        },
        &world,
      );
      let alpha = opacity * layer.opacity;
      if let Some(orbit) = self.view.orbit
        && parent.is_none()
      {
        let volume = layer.inspection_box();
        let face = |w: f64| {
          [[0., 0.], [1., 0.], [1., 1.], [0., 1.]]
            .map(|[u, v]| orbit.point(volume.point3([u, v, w])))
        };
        self.graph.layers.push(GuideLayer {
          root_center: Some(layer.transform.position()),
          panel: match &layer.content {
            Content::Scene { .. } => false,
            Content::Geometry { geometry, .. } => matches!(geometry.as_ref(), Geometry::Panel),
            _ => true,
          },
          scene: scene.clone(),
          layer: layer.layer.clone(),
          artwork: crate::Observer::filmed_bounds(layer).map(|bounds| {
            [[0., 0.], [1., 0.], [1., 1.], [0., 1.]].map(|uv| orbit.point(bounds.point(uv)))
          }),
          outline: if layer.mesh.is_some() {
            [[0., 0.], [1., 0.], [1., 1.], [0., 1.]]
              .map(|uv| orbit.point(layer.transform.point(uv)))
          } else {
            face(1.)
          },
          mesh: layer.mesh.clone(),
          back: (volume.depth > 1e-8).then(|| face(0.)),
        });
      }
      let plane = sheet.map(|(root, z)| (root, z + t.z));
      if nested {
        self.room(&layer.content, model, alpha, Some(&lighting), plane)?;
      } else {
        // Only the ordering key changes. Occlusion keeps the full
        // projected vertices and per-pixel depth.
        let depth = plane.map(|(root, z)| self.view.project(point(root, [0., 0., z])).1);
        self.surface(layer, model, alpha, lighting.clone(), depth)?;
      }
    }
    Ok(())
  }

  fn surface(
    &mut self,
    layer: &review_core::Plane,
    model: Matrix,
    opacity: f64,
    lighting: Arc<SampledLighting>,
    plane_depth: Option<f64>,
  ) -> Result<()> {
    let content = &layer.content;
    let grid = layer.mesh.as_ref();
    let (geometry, texture, color, unlit, faces, specular) = match content {
      Content::Geometry {
        geometry,
        material,
        texture,
        ..
      } => (
        geometry.clone(),
        texture.as_deref(),
        material.albedo,
        material.unlit,
        material.faces,
        material.specular,
      ),
      _ => (
        Arc::new(Geometry::Panel),
        Some(content),
        [1.; 3],
        true,
        review_core::Faces::Both,
        None,
      ),
    };
    ensure!(grid.is_none_or(Mesh::valid), "invalid deformation grid");
    // Bounds include the posed grid. A displaced vertex can be farther
    // along the observer axis than any corner of the undeformed panel.
    let bounds = layer.model_bounds();
    let mut outside = [true; 5];
    let mut depth_range = [f64::INFINITY, f64::NEG_INFINITY];
    for v in bounds.corners() {
      let ([x, y, z, w], axial) = self.view.project(point(&model, v));
      ensure!(
        [x, y, z, w, axial].iter().all(|v| v.is_finite()),
        "projection out of range"
      );
      self.extent = self.extent.max(axial.abs());
      depth_range = [depth_range[0].min(axial), depth_range[1].max(axial)];
      let [kx, ky, f, _] = self.view.lens.map(f64::from);
      let dx = (kx * (w - f)).abs();
      let dy = (ky * (w - f)).abs();
      let excluded = [
        x + dx < -w,
        x - dx > w,
        y + dy < -w,
        y - dy > w,
        self.view.distance.is_some() && w < z,
      ];
      for (a, b) in outside.iter_mut().zip(excluded) {
        *a &= b;
      }
    }
    if outside.into_iter().any(|x| x) {
      return Ok(());
    }
    let (origin, axial) = self.view.project(point(&model, [0.; 3]));
    let clip = std::array::from_fn(|i| {
      if i == 3 {
        return origin.map(|v| v as f32);
      }
      let mut p = [0.; 3];
      p[i] = 1.;
      let (tip, _) = self.view.project(point(&model, p));
      std::array::from_fn(|j| (tip[j] - origin[j]) as f32)
    });
    let world = model.to_arrays().map(|v| v.map(|k| k as f32));
    let normal = model
      .inverse()
      .context("singular model matrix")?
      .to_arrays_transposed()
      .map(|v| v.map(|k| k as f32));
    ensure!(
      world
        .iter()
        .chain(&normal)
        .chain(&clip)
        .flatten()
        .all(|x| x.is_finite()),
      "model matrix out of range"
    );
    let input = texture.map(|t| self.graph.flat_input(t)).transpose()?;
    self.surfaces.push(Surface {
      // Only root layers create guides. All faces of a nested room
      // belong to the same selectable instance.
      slot: if self.view.orbit.is_some() {
        self.graph.layers.len().try_into()?
      } else {
        0
      },
      input,
      geometry,
      grid: grid.cloned(),
      lighting,
      unlit,
      specular,
      eye: self.view.eye,
      faces,
      tint: [color[0], color[1], color[2], opacity as f32],
      world,
      normal,
      clip,
      axial: plane_depth.unwrap_or(axial),
      depth_range,
    });
    Ok(())
  }
}
