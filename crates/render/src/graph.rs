//! Compile visible inputs into producer-before-consumer passes. Scene instances
//! retain their space. A nested filmed picture gets its own render target.
mod optics;
pub(crate) mod spatial;
use crate::{GuideLayer, GuideLink, Guides, Observer, observer::Orbit};
use anyhow::{Result, ensure};
use review_core::{
  Blend, BlendMode, Camera, Content, Effect, Frame, Id, Mesh, Outgoing, Picture, ResolvedEffect,
  Sample, Size, Time,
};
use std::collections::BTreeMap;

/// Size of the shot gate inside a delivery or preview surface. Keep
/// monitor guides aligned with the rounded intermediate image.
pub fn fitted_gate(size: Size, target: Size) -> Result<Size> {
  ensure!(
    target.width > 0 && target.height > 0 && size.width > 0 && size.height > 0,
    "empty canvas"
  );
  let scale =
    (target.width as f64 / size.width as f64).min(target.height as f64 / size.height as f64);
  Ok(Size {
    width: (size.width as f64 * scale).round().max(1.) as u32,
    height: (size.height as f64 * scale).round().max(1.) as u32,
  })
}

#[derive(Clone, Copy, Debug)]
struct Space {
  // The root instance selected by a hit inside a nested drawing.
  slot: u32,
  blend_space: review_core::BlendSpace,
  center: [f64; 2],
  x: [f64; 2],
  y: [f64; 2],
  z: f64,
  display_z: f64,
  opacity: f64,
  blend: BlendMode,
}

impl Space {
  const ROOT: Self = Self {
    slot: 0,
    blend_space: review_core::BlendSpace::Linear,
    center: [0., 0.],
    x: [1., 0.],
    y: [0., 1.],
    z: 0.,
    display_z: 0.,
    opacity: 1.,
    blend: BlendMode::Normal,
  };

  fn vector(self, x: f64, y: f64) -> [f64; 2] {
    std::array::from_fn(|i| self.x[i] * x + self.y[i] * y)
  }

  fn point(self, [x, y, z]: [f64; 3]) -> [f64; 3] {
    let [u, v] = self.vector(x, y);
    [
      self.center[0] + u,
      self.center[1] + v,
      self.z + z + self.display_z,
    ]
  }

  fn child(self, plane: &review_core::Plane) -> Self {
    let t = plane.transform;
    let size = plane.content.size();
    let (s, c) = t.rotation.to_radians().sin_cos();
    let offset = self.vector(t.x, t.y);
    let w = t.width / f64::from(size.width);
    let h = t.height / f64::from(size.height);
    Self {
      center: std::array::from_fn(|i| self.center[i] + offset[i]),
      x: self.vector(c * w, s * w),
      y: self.vector(-s * h, c * h),
      z: self.z + t.z,
      slot: self.slot,
      display_z: self.display_z,
      opacity: self.opacity * plane.opacity,
      blend: plane.blend,
      blend_space: plane.blend_space,
    }
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Transfer {
  Identity,
  Encode,
  Decode,
}

impl From<review_core::BlendSpace> for Transfer {
  fn from(space: review_core::BlendSpace) -> Self {
    match space {
      review_core::BlendSpace::Linear => Self::Identity,
      review_core::BlendSpace::Srgb => Self::Encode,
    }
  }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Quad {
  pub transfer: Transfer,
  pub center: [f32; 2],
  pub x: [f32; 2],
  pub y: [f32; 2],
  pub opacity: f32,
  pub blend: BlendMode,
}

impl Quad {
  pub const FULL: Self = Self {
    transfer: Transfer::Identity,
    center: [0., 0.],
    x: [2., 0.],
    y: [0., -2.],
    opacity: 1.,
    blend: BlendMode::Normal,
  };
}

struct View<'a> {
  stack: Option<&'a crate::observer::Stack>,
  camera: Camera,
  orbit: Option<Orbit>,
  canvas: Size,
  scale: f64,
}

impl View<'_> {
  fn new(p: &Picture) -> Self {
    Self {
      camera: p.camera,
      orbit: None,
      stack: None,
      canvas: p.size,
      scale: p.camera.fit(p.content.size(), p.size),
    }
  }

  fn project(&self, space: Space, size: Size, mesh: Option<&Mesh>) -> Result<Option<Quad>> {
    if let Some(orbit) = self.orbit {
      let mut quad = orbit.quad(
        space.center,
        space.z + space.display_z,
        space.vector(f64::from(size.width), 0.),
        space.vector(0., f64::from(size.height)),
        space.opacity,
      );
      quad.blend = space.blend;
      quad.transfer = space.blend_space.into();
      ensure!(
        quad
          .x
          .iter()
          .chain(quad.y.iter())
          .chain(quad.center.iter())
          .all(|x| x.is_finite()),
        "observer projection out of range"
      );
      return Ok(Some(quad));
    }
    let camera = self.camera;
    let Some(depth_scale) = camera.plane_scale(space.z) else {
      return Ok(None);
    };
    let scale = self.scale * depth_scale;
    let (s, c) = camera.roll.to_radians().sin_cos();
    let project = |[x, y]: [f64; 2]| {
      [
        (2. * scale * (x * c + y * s) / f64::from(self.canvas.width)) as f32,
        (-2. * scale * (-x * s + y * c) / f64::from(self.canvas.height)) as f32,
      ]
    };
    let diameter = 3. * camera.defocus(space.z, self.scale);
    let center = project([space.center[0] - camera.x, space.center[1] - camera.y]);
    let x = project(space.vector(f64::from(size.width), 0.));
    let y = project(space.vector(0., f64::from(size.height)));
    for i in 0..2 {
      let radius = 0.5 * (x[i].abs() + y[i].abs());
      ensure!(
        radius.is_finite() && center[i].is_finite(),
        "projection out of range"
      );
      let extent = if i == 0 {
        self.canvas.width
      } else {
        self.canvas.height
      };
      if mesh.is_none()
        && f64::from(center[i].abs()) >= 1. + f64::from(radius) + diameter / f64::from(extent)
      {
        return Ok(None);
      }
    }
    Ok(Some(Quad {
      center,
      x,
      y,
      opacity: space.opacity as f32,
      blend: space.blend,
      transfer: space.blend_space.into(),
    }))
  }
}

pub(crate) struct Draw {
  pub slot: u32,
  z: f64,
  pub input: usize,
  pub quad: Quad,
  pub mesh: Option<Mesh>,
}

impl Draw {
  fn by_depth(a: &Self, b: &Self) -> std::cmp::Ordering {
    // Preserve authored order for coplanar layers, including signed zero.
    a.z.partial_cmp(&b.z).unwrap_or(std::cmp::Ordering::Equal)
  }
}

pub(crate) enum Pass {
  Source {
    input: Sample,
    table: bool,
    spherical: bool,
  },
  Panorama {
    input: usize,
    size: Size,
    camera: Camera,
    water: Option<review_core::WaterCalibration>,
  },
  Grade {
    size: Size,
    at: Time,
    input: Option<usize>,
    table: Option<usize>,
    grade: Box<review_core::Grade<Sample>>,
  },
  Spatial(Box<spatial::StagePass>),
  Transition {
    size: Size,
    inputs: [usize; 2],
    blend: Blend,
    progress: f32,
  },
  Composite {
    size: Size,
    draws: Vec<Draw>,
  },
  Post {
    size: Size,
    input: usize,
    effect: [f32; 3],
  },
  Blur {
    size: Size,
    input: usize,
    sigma: f64,
    horizontal: bool,
  },
}

#[derive(Default)]
pub(crate) struct Graph {
  pub passes: Vec<Pass>,
  sources: BTreeMap<(Id, Time, bool, bool), usize>,
  links: Vec<GuideLink>,
  layers: Vec<GuideLayer>,
  lights: Vec<crate::GuideLight>,
  filmed: BTreeMap<(Id, Time), usize>,
}

impl Graph {
  pub fn observe(
    picture: &Picture,
    size: Size,
    observer: Observer,
    project: Option<&review_core::Project>,
  ) -> Result<(Self, Guides)> {
    let mut graph = Self::default();
    let stack = crate::observer::Stack::new(picture, observer, project);
    let (orbit, mut guides) = Orbit::new(picture, size, observer, stack)?;
    if spatial::is_stage(picture) {
      graph.stage(picture, size, Some(orbit))?;
      guides.links = std::mem::take(&mut graph.links);
      guides.layers = std::mem::take(&mut graph.layers);
      guides.lights = std::mem::take(&mut graph.lights);
      // Draw only flat cards in the root. Nested model parts are
      // outlined together on selection, including their depth.
      guides.planes = guides
        .layers
        .iter()
        .filter(|l| l.back.is_none())
        .map(|l| l.outline)
        .collect();
      return Ok((graph, guides));
    }
    let view = View {
      orbit: Some(orbit),
      stack: Some(&guides.stack),
      ..View::new(picture)
    };
    let mut draws = vec![];
    graph.walk(&picture.content, None, Space::ROOT, &view, &mut draws)?;
    guides.links = std::mem::take(&mut graph.links);
    guides.layers = std::mem::take(&mut graph.layers);
    draws.sort_by(Draw::by_depth);
    guides.planes = draws.iter().map(|d| d.quad.outline()).collect();
    graph.composite(size, draws);
    Ok((graph, guides))
  }

  pub fn build(picture: &Picture, transition: Option<&Outgoing>, target: Size) -> Result<Self> {
    let mut graph = Self::default();
    match transition {
      None => {
        graph.fit(picture, target)?;
      }
      Some(t) if t.progress == 0. => {
        graph.fit(&t.picture, target)?;
      }
      Some(t) if t.progress == 1. => {
        graph.fit(picture, target)?;
      }
      Some(t) => {
        ensure!(
          (0.0..=1.0).contains(&t.progress),
          "invalid transition progress"
        );
        let outgoing = graph.fit(&t.picture, target)?;
        let incoming = graph.fit(picture, target)?;
        graph.add(Pass::Transition {
          size: target,
          inputs: [outgoing, incoming],
          blend: t.blend,
          progress: t.progress as f32,
        });
      }
    }
    Ok(graph)
  }

  pub fn frame(frame: &Frame, target: Size) -> Result<Self> {
    let mut graph = Self::build(&frame.picture, frame.transition.as_ref(), target)?;
    let picture = graph.passes.len() - 1;
    graph.finish(picture, frame.size, target, &frame.post, frame.at)?;
    Ok(graph)
  }

  fn fit(&mut self, picture: &Picture, target: Size) -> Result<usize> {
    let size = picture.size;
    let inner = fitted_gate(size, target)?;
    if u64::from(size.width) * u64::from(target.height)
      == u64::from(size.height) * u64::from(target.width)
    {
      self.picture(picture, target)
    } else {
      // Film the complete gate before fitting it to a different delivery
      // aspect. Moving a camera cannot reveal material in the letterbox.
      let input = self.picture(picture, inner)?;
      let quad = Quad {
        x: [2. * inner.width as f32 / target.width as f32, 0.],
        y: [0., -2. * inner.height as f32 / target.height as f32],
        ..Quad::FULL
      };
      Ok(self.add(Pass::Composite {
        size: target,
        draws: vec![Draw {
          slot: 0,
          z: 0.,
          input,
          quad,
          mesh: None,
        }],
      }))
    }
  }

  /// Inputs, finished pictures and downstream effects are always linear.
  /// All flat blend modes share the target within one working space.
  /// Only a color space boundary needs the accumulated backdrop.
  fn composite(&mut self, size: Size, draws: Vec<Draw>) -> usize {
    if draws.iter().all(|d| d.quad.transfer == Transfer::Identity) {
      return self.add(Pass::Composite { size, draws });
    }
    let mut layers = draws.into_iter().peekable();
    let mut last = None;
    while let Some(first) = layers.next() {
      let transfer = first.quad.transfer;
      debug_assert_ne!(transfer, Transfer::Decode);
      let mut run = Vec::new();
      if let Some(input) = last {
        let mut background = Self::full(input);
        background.quad.transfer = if transfer == Transfer::Encode {
          Transfer::Encode
        } else {
          Transfer::Decode
        };
        run.push(background);
      }
      run.push(first);
      while let Some(layer) = layers.next_if(|d| d.quad.transfer == transfer) {
        run.push(layer);
      }
      let input = self.add(Pass::Composite { size, draws: run });
      if layers.peek().is_none() && transfer == Transfer::Encode {
        let mut decode = Self::full(input);
        decode.quad.transfer = Transfer::Decode;
        return self.add(Pass::Composite {
          size,
          draws: vec![decode],
        });
      }
      last = Some(input);
    }
    last.expect("non-empty blend stack")
  }

  fn add(&mut self, pass: Pass) -> usize {
    let index = self.passes.len();
    self.passes.push(pass);
    index
  }

  fn picture(&mut self, picture: &Picture, size: Size) -> Result<usize> {
    if let Content::Panorama { input, water, .. } = &picture.content {
      let image = self.panorama(input, size, picture.camera, *water);
      return self.finish(image, picture.size, size, &picture.post, picture.at);
    }
    if spatial::is_stage(picture) {
      let input = self.stage(picture, size, None)?;
      return self.finish(input, picture.size, size, &picture.post, picture.at);
    }
    let mut draws = Vec::new();
    self.walk(
      &picture.content,
      None,
      Space::ROOT,
      &View::new(picture),
      &mut draws,
    )?;
    let input = self.expose(picture, size, draws)?;
    self.finish(input, picture.size, size, &picture.post, picture.at)
  }

  fn full(input: usize) -> Draw {
    Draw {
      slot: 0,
      z: 0.,
      input,
      quad: Quad::FULL,
      mesh: None,
    }
  }

  fn resize(&mut self, input: usize, size: Size) -> usize {
    self.add(Pass::Composite {
      size,
      draws: vec![Self::full(input)],
    })
  }

  fn blur(
    &mut self,
    mut input: usize,
    canvas: Size,
    size: Size,
    sigma: f64,
  ) -> Result<(usize, Size)> {
    ensure!((0.0..=256.).contains(&sigma), "invalid blur sigma");
    let pixels = |n: u32, reference: u32| sigma * f64::from(n) / f64::from(reference);
    let mut work = size;
    // Keep the filter footprint bounded even at full export resolution.
    // Halve with bilinear reconstruction in stages to avoid undersampling.
    while (work.width > 1 && pixels(work.width, canvas.width) > 10.)
      || (work.height > 1 && pixels(work.height, canvas.height) > 10.)
    {
      work = Size {
        width: work.width.div_ceil(2),
        height: work.height.div_ceil(2),
      };
      input = self.resize(input, work);
    }
    for (horizontal, length, extent) in [
      (true, work.width, canvas.width),
      (false, work.height, canvas.height),
    ] {
      let sigma = pixels(length, extent);
      if length > 1 && sigma >= 0.18 {
        input = self.add(Pass::Blur {
          size: work,
          input,
          sigma,
          horizontal,
        });
      }
    }
    Ok((input, work))
  }

  fn finish(
    &mut self,
    mut input: usize,
    canvas: Size,
    size: Size,
    effects: &[ResolvedEffect],
    at: Time,
  ) -> Result<usize> {
    ensure!(canvas.width > 0 && canvas.height > 0, "empty post canvas");
    let screen = View {
      camera: Camera::default(),
      orbit: None,
      stack: None,
      canvas,
      scale: 1.,
    };
    let mut effects = effects.iter().peekable();
    while let Some(effect) = effects.next() {
      let color = match *effect {
        Effect::Grade { ref grade, .. } => {
          if !grade.neutral() {
            let table = grade.active_table().map(|l| self.source(&l.source, true));
            input = self.add(Pass::Grade {
              size,
              at,
              input: Some(input),
              table,
              grade: grade.clone(),
            });
          }
          continue;
        }
        Effect::Exposure { stops } => [stops.exp2() as f32, 1., 1.],
        Effect::Saturation { amount } => [1., amount as f32, 1.],
        Effect::Contrast { amount } => [1., 1., amount as f32],
        Effect::Blur { sigma } => {
          let (blurred, work) = self.blur(input, canvas, size, sigma)?;
          input = if work == size {
            blurred
          } else {
            self.resize(blurred, size)
          };
          continue;
        }
        Effect::Overlay { ref layer } => {
          // Consecutive overlays share a pass, including their source
          // lookups. Only a later image effect needs the composite result.
          let mut draws = vec![Self::full(input)];
          let mut plane = layer.as_ref();
          loop {
            let space = Space::ROOT.child(plane);
            self.walk(
              &plane.content,
              plane.mesh.as_ref(),
              space,
              &screen,
              &mut draws,
            )?;
            let Some(next) = effects.next_if(|e| e.overlay().is_some()) else {
              break;
            };
            plane = next.overlay().unwrap();
          }
          if draws.len() > 1 {
            input = self.composite(size, draws);
          }
          continue;
        }
      };
      input = self.add(Pass::Post {
        size,
        input,
        effect: color,
      });
    }
    Ok(input)
  }

  fn source(&mut self, input: &Sample, table: bool) -> usize {
    self.recording(input, table, false)
  }

  fn panorama(
    &mut self,
    input: &Sample,
    size: Size,
    camera: Camera,
    water: Option<review_core::WaterCalibration>,
  ) -> usize {
    let input = self.recording(input, false, true);
    self.add(Pass::Panorama {
      input,
      size,
      camera,
      water,
    })
  }

  fn recording(&mut self, input: &Sample, table: bool, spherical: bool) -> usize {
    let key = (input.media.clone(), input.at, table, spherical);
    if let Some(&index) = self.sources.get(&key) {
      return index;
    }
    let index = self.add(Pass::Source {
      input: input.clone(),
      table,
      spherical,
    });
    self.sources.insert(key, index);
    index
  }

  fn flat_input(&mut self, content: &Content) -> Result<usize> {
    Ok(match content {
      Content::Transparent { size } => self.composite(*size, Vec::new()),
      Content::Media { input, .. } => self.source(input, false),
      Content::Panorama { input, water, .. } => self.panorama(
        input,
        content.size(),
        // An unfilmed layer has no lens of its own. Keep the original
        // input plane stable across historical scene compositions.
        Camera::default().recorded_panorama(water.is_some()),
        *water,
      ),
      Content::Chart { input, space } => {
        let table = self.source(input, true);
        let grade = Box::new(review_core::Grade {
          lut: Some(review_core::Lookup {
            source: input.clone(),
            space: *space,
            amount: 1.,
          }),
          ..Default::default()
        });
        self.add(Pass::Grade {
          size: content.size(),
          at: Time::ZERO,
          input: None,
          table: Some(table),
          grade,
        })
      }
      Content::Filmed { picture, .. } => {
        let key = (picture.shot.clone(), picture.at);
        if let Some(&index) = self.filmed.get(&key) {
          index
        } else {
          let index = self.picture(picture, picture.size)?;
          self.filmed.insert(key, index);
          index
        }
      }
      Content::Scene { .. } | Content::Geometry { .. } => {
        anyhow::bail!("expected a flat texture input")
      }
    })
  }

  fn walk(
    &mut self,
    content: &Content,
    mesh: Option<&Mesh>,
    space: Space,
    view: &View,
    draws: &mut Vec<Draw>,
  ) -> Result<()> {
    if let Content::Scene {
      scene,
      layers,
      links,
      ..
    } = content
    {
      let stack = view.stack.filter(|s| s.applies(scene));
      if let Some(orbit) = view.orbit {
        self.links.extend(links.iter().map(|link| {
          let [from, to] = stack.map_or([link.from, link.to], |s| s.link(link));
          GuideLink {
            scene: scene.clone(),
            layer: link.layer.clone(),
            kind: link.kind,
            from: orbit.point(space.point(from)),
            to: orbit.point(space.point(to)),
          }
        }));
      }
      for layer in layers {
        // Shift the instance, including any nested artwork. Authored Z
        // remains the sort key, including when a moving layer crosses one.
        let mut space = space;
        if let Some(s) = stack {
          let [dx, dy, dz] = s.delta(&layer.layer);
          space.center[0] += dx;
          space.center[1] += dy;
          space.display_z += dz;
        }
        let mut child = space.child(layer);
        if let Some(orbit) = view.orbit {
          let outline = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]]
            .map(|uv| orbit.point(space.point(layer.transform.point(uv))));
          self.layers.push(GuideLayer {
            root_center: (space.slot == 0).then(|| layer.transform.position()),
            panel: space.slot == 0 && !matches!(layer.content, Content::Scene { .. }),
            scene: scene.clone(),
            layer: layer.layer.clone(),
            outline,
            artwork: Observer::filmed_bounds(layer).map(|bounds| {
              [[0., 0.], [1., 0.], [1., 1.], [0., 1.]]
                .map(|uv| orbit.point(space.point(bounds.point(uv))))
            }),
            back: None,
            mesh: layer.mesh.clone(),
          });
          if child.slot == 0 {
            child.slot = self.layers.len().try_into()?;
          }
        }
        self.walk(&layer.content, layer.mesh.as_ref(), child, view, draws)?;
      }
      return Ok(());
    }
    if matches!(content, Content::Transparent { .. }) {
      return Ok(());
    }
    ensure!(mesh.is_none_or(Mesh::valid), "invalid mesh dimensions");
    let Some(quad) = view.project(space, content.size(), mesh)? else {
      return Ok(());
    };
    let input = self.flat_input(content)?;
    draws.push(Draw {
      slot: space.slot,
      z: space.z,
      input,
      quad,
      mesh: mesh.cloned(),
    });
    Ok(())
  }
}

impl Graph {
  pub fn releases(&self) -> Vec<Vec<usize>> {
    let mut last = vec![None; self.passes.len()];
    for (i, pass) in self.passes.iter().enumerate() {
      match pass {
        Pass::Source { .. } => {}
        Pass::Grade { input, table, .. } => {
          for &key in input.iter().chain(table) {
            last[key] = Some(i);
          }
        }
        Pass::Spatial(stage) => {
          for input in stage.surfaces.iter().filter_map(|s| s.input) {
            last[input] = Some(i);
          }
        }
        Pass::Transition { inputs, .. } => {
          for input in inputs {
            last[*input] = Some(i)
          }
        }
        Pass::Composite { draws, .. } => {
          for d in draws {
            last[d.input] = Some(i)
          }
        }
        Pass::Panorama { input, .. } | Pass::Post { input, .. } | Pass::Blur { input, .. } => {
          last[*input] = Some(i)
        }
      }
    }
    let mut release = vec![vec![]; self.passes.len()];
    for (i, consumer) in last.into_iter().enumerate() {
      if let Some(at) = consumer {
        release[at].push(i)
      }
    }
    release
  }
}
