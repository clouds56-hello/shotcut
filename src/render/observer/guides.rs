//! Overlay coordinates are fractions of the displayed observer picture.
//! Keep all line work on the same sample and projection as the textures.
use super::{
  Camera, Lens, Perspective, ShotSpace,
  geometry::{self, ASPECT, Clip, Space, gate, line, position, xy},
};
use crate::scene::Projection;
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ink {
  Grid,
  GridMajor,
  FloorX,
  FloorZ,
  Source,
  Frame,
  Camera,
  Ray,
  Focus,
  Motion,
  Start,
  End,
  Plane(usize, bool),
  Link(usize),
}

#[derive(Clone, Copy)]
pub(crate) struct Line {
  pub from: [f32; 2],
  pub to: [f32; 2],
  pub ink: Ink,
}

#[derive(Serialize)]
pub(crate) struct Layer {
  pub track: usize,
  pub world: bool,
  pub projection: Projection,
  pub inspection_offset: [f32; 2],
}

#[derive(Serialize)]
pub(crate) struct Drawing {
  pub at_ms: u64,
  pub lens: Lens,
  pub camera: Camera,
  pub flat: bool,
  pub layers: Vec<Layer>,
  pub camera_point: Option<[f32; 2]>,
  pub gate: [Option<[f32; 2]>; 4],
  pub focus_distance: f32,
  pub path_samples: usize,
  #[serde(skip)]
  pub lines: Vec<Line>,
}

impl Drawing {
  pub(super) fn new(space: &Space, shot: &ShotSpace) -> Self {
    let camera = space.taking;
    let scene = space.lens.perspective == Perspective::Scene;
    let project = |p| space.point(p);
    let picture = gate(camera, 1.).map(project);
    let eye = project(position(camera));
    let focus_distance = (camera.z - camera.focus_z).max(0.01);
    let mut d = Self {
      at_ms: shot.at,
      lens: space.lens,
      camera,
      flat: space.flat,
      layers: Vec::new(),
      camera_point: if scene { xy(eye) } else { None },
      gate: picture.map(xy),
      focus_distance,
      path_samples: shot.path.len(),
      lines: Vec::with_capacity(134),
    };
    if scene {
      // World grid under the neutral 16:9 plate. One major step is one
      // canvas height. The origin is stable while the shot plays.
      for i in -16..=16 {
        let x = 0.5 + i as f32 * 0.25 / ASPECT;
        let z = i as f32 * 0.25;
        let ink = if i % 4 == 0 {
          Ink::GridMajor
        } else {
          Ink::Grid
        };
        d.edge(
          if i == 0 { Ink::FloorX } else { ink },
          project([-2., 1., z]),
          project([3., 1., z]),
        );
        d.edge(
          if i == 0 { Ink::FloorZ } else { ink },
          project([x, 1., -4.]),
          project([x, 1., 4.]),
        );
      }
      // Render the body, lens hood, top notch and rays in the taking
      // camera's basis. Zoom should change the rays, not the body's size.
      let body = Camera { zoom: 1., ..camera };
      let scale = (eye[3] / 3.5).clamp(0.7, 8.);
      let film = |w: f32, h: f32, z: f32| {
        geometry::GATE.map(|p| {
          project(body.world_point(
            [p[0] * w / ASPECT, p[1] * h, 0., z].map(|v| v * scale),
            ASPECT,
          ))
        })
      };
      let back = film(0.14, 0.1, -0.18);
      let front = film(0.14, 0.1, -0.055);
      let lens = film(0.07, 0.058, -0.046);
      let hood = film(0.12, 0.08, 0.);
      for i in 0..4 {
        d.edge(Ink::Ray, eye, picture[i]);
        d.edge(Ink::Camera, back[i], front[i]);
        d.edge(Ink::Camera, lens[i], hood[i]);
      }
      d.quad(Ink::Camera, back);
      d.quad(Ink::Camera, front);
      d.quad(Ink::Camera, hood);
      let notch = project(body.world_point([0., 0.19 * scale, 0., -0.18 * scale], ASPECT));
      d.edge(Ink::Camera, back[0], notch);
      d.edge(Ink::Camera, back[1], notch);
      if !shot.flat && camera.aperture > 0. && (focus_distance - 1.).abs() > 0.001 {
        let focus = gate(camera, focus_distance).map(project);
        d.quad(Ink::Focus, focus);
        if focus_distance > 1. {
          for (a, b) in picture.into_iter().zip(focus) {
            d.edge(Ink::Ray, a, b)
          }
        }
      }
    } else {
      for i in -20..=20 {
        let v = i as f32 * 0.1;
        let ink = if i % 5 == 0 {
          Ink::GridMajor
        } else {
          Ink::Grid
        };
        let pt = |x: f32, y: f32| {
          [
            2. * x * space.lens.zoom * 0.73 + space.lens.pan[0] * 2.,
            -2. * y * space.lens.zoom * 0.73 - space.lens.pan[1] * 2.,
            0.01,
            1.,
          ]
        };
        d.edge(ink, pt(v, -3.), pt(v, 3.));
        d.edge(ink, pt(-3., v * ASPECT), pt(3., v * ASPECT));
      }
    }
    if shot.flat && shot.reveal {
      d.quad(Ink::Source, space.source(shot.aspect).corners);
    }
    // A spatial camera path belongs to Scene. Projecting its future rays
    // back into the taking camera gives a spurious line across the picture
    // when the eye crosses those rays. A flat crop has a true 2D path.
    if (scene || shot.flat) && shot.path.len() > 1 {
      for p in shot.path.windows(2) {
        d.edge(
          Ink::Motion,
          project(position(p[0])),
          project(position(p[1])),
        );
      }
      // Zoom and roll can leave the optical center completely still. Show
      // short corner marks from the same path, without masking the current frame.
      let start = gate(shot.path[0], 1.).map(project);
      let end = gate(shot.path[shot.path.len() - 1], 1.).map(project);
      if distinct(&start, &picture) {
        d.brackets(Ink::Start, start);
      }
      if distinct(&end, &picture) && distinct(&end, &start) {
        d.brackets(Ink::End, end);
      }
    }
    d.quad(Ink::Frame, picture);
    d
  }

  /// Fan screen graphics apart in the observer image. Moving them only
  /// along the taking camera's rays made adjacent planes nearly coincide
  /// when viewed head-on or in a deep set. This offset leaves world depths,
  /// the source, and the actual camera unchanged.
  pub(in crate::render) fn add_layer(
    &mut self,
    slot: usize,
    world: bool,
    mut projection: Projection,
    screen_slots: &[usize],
  ) -> Projection {
    let mut inspection_offset = [0., 0.];
    if self.lens.spread
      && self.lens.perspective == Perspective::Scene
      && !world
      && slot != 0
      && let Ok(index) = screen_slots.binary_search(&slot)
    {
      let t = (index + 1) as f32 / screen_slots.len().max(4) as f32 * self.lens.zoom;
      inspection_offset = [-0.24 * t, -0.28 * t];
      let origin = projection.corners[3];
      for p in &mut projection.corners {
        p[0] += 2. * inspection_offset[0] * p[3];
        p[1] -= 2. * inspection_offset[1] * p[3];
      }
      self.edge(Ink::Link(slot + 1), origin, projection.corners[3]);
    }
    self.quad(Ink::Plane(slot + 1, world), projection.corners);
    self.layers.push(Layer {
      track: slot + 1,
      world,
      projection,
      inspection_offset,
    });
    projection
  }

  pub fn hit(&self, point: [f32; 2]) -> impl Iterator<Item = usize> + '_ {
    self
      .layers
      .iter()
      .rev()
      .filter(move |l| l.projection.local(point).is_some())
      .map(|l| l.track)
  }

  fn edge(&mut self, ink: Ink, a: Clip, b: Clip) {
    if let Some([from, to]) = line(a, b)
      && (from[0] - to[0]).abs() + (from[1] - to[1]).abs() > 0.0001
    {
      self.lines.push(Line { ink, from, to })
    }
  }

  fn quad(&mut self, ink: Ink, [a, b, c, d]: [Clip; 4]) {
    for (u, v) in [(a, b), (b, d), (d, c), (c, a)] {
      self.edge(ink, u, v)
    }
  }

  fn brackets(&mut self, ink: Ink, corners: [Clip; 4]) {
    // Across and down in the same order as the textured quad. Interpolate
    // in clip space so a corner behind the eye never produces a stray line.
    for (i, a) in corners.into_iter().enumerate() {
      for neighbor in [i ^ 1, i ^ 2] {
        let b = corners[neighbor];
        let tip = std::array::from_fn(|j| a[j] + (b[j] - a[j]) * 0.09);
        self.edge(ink, a, tip);
      }
    }
  }
}

fn distinct(a: &[Clip; 4], b: &[Clip; 4]) -> bool {
  a.iter().zip(b).any(|(&a, &b)| match (xy(a), xy(b)) {
    (Some([x, y]), Some([u, v])) => (x - u).abs() > 0.004 || (y - v).abs() > 0.007,
    (None, None) => false,
    _ => true,
  })
}
