//! Frame posed drawing bounds without a GPU readback. A filmed layer can
//! be mostly empty even when its output gate covers the whole scene.
use super::{Observer, Orbit};
use review_core::{Camera, Content, Effect, Picture, Plane, Size, Transform};

#[derive(Clone, Copy)]
struct Rect {
  min: [f64; 2],
  max: [f64; 2],
}

impl Rect {
  const EMPTY: Self = Self {
    min: [f64::INFINITY; 2],
    max: [f64::NEG_INFINITY; 2],
  };
  const FULL: Self = Self {
    min: [0.; 2],
    max: [1.; 2],
  };

  fn include(&mut self, point: [f64; 2]) {
    for (i, v) in point.into_iter().enumerate() {
      self.min[i] = self.min[i].min(v);
      self.max[i] = self.max[i].max(v);
    }
  }

  fn pad(&mut self, gate: Size, pixels: f64) {
    for (i, n) in [gate.width, gate.height].into_iter().enumerate() {
      let radius = pixels / f64::from(n);
      self.min[i] = (self.min[i] - radius).max(0.);
      self.max[i] = (self.max[i] + radius).min(1.);
    }
  }

  fn visible(&self) -> bool {
    (0..2).all(|i| self.max[i] > self.min[i])
  }

  fn placed(self, t: Transform) -> Transform {
    let center = |i: usize| (self.min[i] + self.max[i]) * 0.5;
    let [x, y, z] = t.point3([center(0), center(1), 0.5]);
    Transform {
      x,
      y,
      z,
      width: t.width * (self.max[0] - self.min[0]),
      height: t.height * (self.max[1] - self.min[1]),
      ..t
    }
  }

  // Project each child separately. Clipping a union would let a fully
  // off-camera part drag the observed center all the way to the edge.
  fn add(&mut self, layer: &Plane, camera: Camera, source: Size, gate: Size) {
    if layer.opacity <= 0. {
      return;
    }
    let t = Observer::artwork_bounds(layer);
    let mut part = Self::EMPTY;
    let mut radius = 0.0_f64;
    let mut behind = false;
    for w in [0., 1.] {
      for [u, v] in [[0., 0.], [1., 0.], [1., 1.], [0., 1.]] {
        let world = t.point3([u, v, w]);
        if let Some(uv) = camera.project(world, source, gate) {
          part.include(uv);
          radius = radius.max(camera.defocus(camera.local(world)[2], camera.fit(source, gate)));
        } else {
          behind = true;
        }
      }
      if t.depth == 0. {
        break;
      }
    }
    if behind {
      // A volume crossing the eye can fill the gate even when all
      // projectable vertices are outside. A fully hidden one contributes nothing.
      if part.min[0].is_finite() {
        *self = Self::FULL;
      }
      return;
    }
    part.pad(gate, 1.5 * radius);
    if part.visible() {
      self.include(part.min);
      self.include(part.max);
    }
  }

  fn filmed(picture: &Picture) -> Option<Self> {
    let Content::Scene { layers, size, .. } = &picture.content else {
      return None;
    };
    let gate = picture.size;
    let mut area = Self::EMPTY;
    for layer in layers {
      area.add(layer, picture.camera, *size, gate);
    }
    for effect in &picture.post {
      match effect {
        Effect::Overlay { layer } => area.add(layer, Camera::default(), gate, gate),
        Effect::Blur { sigma } => area.pad(gate, 3. * sigma),
        _ => {}
      }
    }
    area.visible().then_some(area)
  }
}

impl Observer {
  /// Conservative, geometry-based coverage for the selected occurrence.
  /// A deformed outer grid has its own posed boundary. Never remap the
  /// underlying UVs or use this estimate for sorting or rendering the shot.
  pub fn artwork_bounds(layer: &Plane) -> Transform {
    Self::filmed_bounds(layer).unwrap_or_else(|| layer.inspection_box())
  }

  pub(crate) fn filmed_bounds(layer: &Plane) -> Option<Transform> {
    let Content::Filmed { picture, .. } = &layer.content else {
      return None;
    };
    if layer.mesh.is_some() {
      return None;
    }
    Rect::filmed(picture).map(|area| area.placed(layer.transform))
  }
}

impl Orbit {
  /// Use a stable scale as a limb turns. Larger sheets can use the long
  /// side of the viewport, bounded by the actual projected dimensions.
  pub(super) fn detail_scale(
    &self,
    part: Transform,
    overview: f64,
    canvas: f64,
    [width, height]: [f64; 2],
  ) -> f64 {
    let minimum = canvas * 0.025;
    let diagonal = part.width.hypot(part.height).hypot(part.depth).max(minimum);
    let steady = 0.68 * width.min(height) / diagonal;
    let axes = part.axes();
    let projected = |axis| {
      axes
        .iter()
        .map(|v| super::dot(*v, axis).abs())
        .sum::<f64>()
        .max(minimum)
    };
    let fit = 0.82 * (width / projected(self.right)).min(height / projected(self.down));
    steady.max(1.32 * overview).min(fit)
  }
}
