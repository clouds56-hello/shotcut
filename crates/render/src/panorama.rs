//! Taking and inspection views taken directly from two calibrated sensors.
//! Only the final gate is rasterized. No intermediate panorama is needed.
mod level;
mod readout;
use crate::{Gpu, Input, fullscreen::Fullscreen};
use anyhow::{Context, Result, ensure};
use euclid::{
  Angle,
  default::{Rotation3D, Vector3D},
};
pub use level::HeadingFilter;
pub use readout::RowOrientations;
use review_core::{
  Camera, Horizon, Panorama, PanoramaMapping, PanoramaView, Stitch, WaterCalibration, WaterLens,
};
use std::sync::Arc;
use wgpu::util::DeviceExt;

/// Coordinates are fractions of sensor width/height. The optical rotation
/// maps the calibration frame to image right, down and lens forward.
#[derive(Clone, Copy, Debug)]
pub struct Fisheye {
  pub focal: [f32; 2],
  pub center: [f32; 2],
  pub radial: [f32; 5],
  pub tangential: [f32; 2],
  pub rotation: [f32; 4],
}

/// Both rotations are body to world, scalar first, in forward/right/down axes.
#[derive(Clone, Copy, Debug)]
pub struct Capture {
  pub rear: Fisheye,
  pub front: Fisheye,
  pub initial: [f32; 4],
  pub current: [f32; 4],
  /// Radians on the source clock. Only the level view follows this correction.
  pub level_offset: f32,
}

pub(crate) struct Eyes {
  front: wgpu::Texture,
  pub(super) capture: Capture,
  rows: Option<RowOrientations>,
}

type R = Rotation3D<f64>;
type V = Vector3D<f64>;

fn rotation(q: [f32; 4]) -> Result<R> {
  let [w, x, y, z] = q.map(f64::from);
  let norm = w * w + x * x + y * y + z * z;
  ensure!((0.8..1.2).contains(&norm), "invalid panorama orientation");
  Ok(R::quaternion(x, y, z, w).normalize())
}

impl Fisheye {
  pub fn validate(self) -> Result<()> {
    ensure!(
      self.focal.into_iter().all(|f| (0.05..=1.).contains(&f))
        && self.center.into_iter().all(|c| (0.1..=0.9).contains(&c))
        && self.radial.into_iter().all(|k| k.abs() <= 1.)
        && self.tangential.into_iter().all(|p| p.abs() <= 0.1),
      "invalid fisheye calibration"
    );
    rotation(self.rotation)?;
    Ok(())
  }
}

impl Input {
  /// Absolute bearing of the level camera in locked coordinates, in radians.
  pub fn level_bearing(&self) -> Result<f64> {
    let capture = self.eyes.as_ref().context("expected a panorama")?.capture;
    Ok(
      level::heading(rotation(capture.current)?) + capture.level_offset as f64
        - level::heading(rotation(capture.initial)?),
    )
  }

  /// Retain both sampled decoder textures. No copy is required when the
  /// platform has imported their backing surfaces on this device.
  pub fn dual_fisheye(rear: Self, front: Self, capture: Capture) -> Result<Self> {
    Self::dual_fisheye_with_readout(rear, front, capture, None)
  }

  pub fn dual_fisheye_with_readout(
    mut rear: Self,
    front: Self,
    capture: Capture,
    rows: Option<RowOrientations>,
  ) -> Result<Self> {
    for eye in [&rear, &front] {
      ensure!(
        eye.straight
          && eye.chroma.is_none()
          && eye.eyes.is_none()
          && eye.cube.is_none()
          && eye.orientation == [1., 0., 0., 1.]
          && eye.texture.width() == eye.texture.height()
          && eye.texture.width() == rear.texture.width(),
        "expected two matching square RGB lenses"
      );
    }
    capture.rear.validate()?;
    capture.front.validate()?;
    rotation(capture.initial)?;
    rotation(capture.current)?;
    ensure!(capture.level_offset.is_finite(), "invalid panorama heading");
    rear.eyes = Some(Arc::new(Eyes {
      front: front.texture,
      capture,
      rows,
    }));
    Ok(rear)
  }
}

impl Capture {
  fn direction(self, camera: Camera, horizon: Horizon) -> Result<R> {
    let mut direction = Panorama::rotation(camera.yaw, camera.pitch, camera.roll);
    if horizon != Horizon::Body {
      let current = rotation(self.current)?;
      let heading = if horizon == Horizon::Locked {
        level::heading(rotation(self.initial)?)
      } else {
        level::heading(current) + f64::from(self.level_offset)
      };
      direction = direction
        .then(&R::around_z(Angle::radians(heading)))
        .then(&current.inverse());
    }
    Ok(direction)
  }

  /// Gate-to-body columns. The side axes include the pixel scale.
  /// The shader supplies the forward component for each column.
  fn rays(self, camera: Camera, horizon: Horizon, slope: f64) -> Result<[V; 3]> {
    let direction = self.direction(camera, horizon)?;
    Ok(
      [
        V::new(1., 0., 0.),
        V::new(0., slope, 0.),
        V::new(0., 0., slope),
      ]
      .map(|v| direction.transform_vector3d(v)),
    )
  }
}

/// Map directions from a saved tracking pass back into the exact surface
/// that the reviewer sees. In particular, body mode includes the pole's
/// roll. The returned coordinates are normalized to the whole surface,
/// including any bars around a fitted shot.
#[derive(Clone, Copy, Debug)]
pub struct PanoramaGate {
  direction: R,
  gate: review_core::Size,
  mapping: PanoramaMapping,
  focal: [f64; 2],
  pub half_extent: [f32; 2],
}

impl PanoramaGate {
  pub fn mapping(&self) -> PanoramaMapping {
    self.mapping
  }

  pub fn angles(&self) -> review_core::PanoramaAngles {
    self.mapping.angles(self.gate)
  }

  /// Report size in the fitted picture even on a letterboxed surface.
  pub fn framing(
    &self,
    person: Option<&review_core::TrackedPerson>,
  ) -> review_core::SubjectFraming {
    review_core::SubjectFraming::measure_in(person, self.direction, self.gate, self.mapping)
  }

  pub fn project(&self, yaw: f64, pitch: f64) -> Option<[f32; 2]> {
    let plane = self.mapping.project(self.direction, yaw, pitch)?;
    Some(std::array::from_fn(|k| {
      (0.5 + plane[k] * self.focal[k]) as f32
    }))
  }
}

impl crate::Rendered {
  pub fn panorama_gate(&self, picture: &review_core::Picture) -> Option<PanoramaGate> {
    let review_core::Content::Panorama { input, .. } = &picture.content else {
      return None;
    };
    let (_, capture) = self
      .captures
      .iter()
      .find(|(s, _)| s.media == input.media && s.at == input.at)?;
    let cam = picture.camera;
    let view = cam.panorama()?;
    let locked = capture.direction(Camera::default(), Horizon::Locked).ok()?;
    let lens = capture.direction(cam, view.horizon).ok()?;
    let gate = crate::fitted_gate(picture.size, self.size).ok()?;
    let mapping = picture.panorama_mapping()?;
    let focal = 0.5 * f64::from(gate.width) / mapping.half_width();
    Some(PanoramaGate {
      direction: locked.then(&lens.inverse()),
      gate,
      mapping,
      focal: [
        focal / f64::from(self.size.width),
        focal / f64::from(self.size.height),
      ],
      half_extent: [
        0.5 * gate.width as f32 / self.size.width as f32,
        0.5 * gate.height as f32 / self.size.height as f32,
      ],
    })
  }
}

fn lens(data: Fisheye, rays: [V; 3]) -> Result<[[f32; 4]; 6]> {
  let q = rotation(data.rotation)?;
  let [axis, right, down] = rays.map(|v| {
    // Product forward, right, down -> calibration right, forward, up.
    let d = q.transform_vector3d(V::new(v.y, v.x, -v.z));
    [d.x as f32, d.y as f32, d.z as f32, 0.]
  });
  let [a, b, c, d, e] = data.radial;
  let [p1, p2] = data.tangential;
  Ok([
    axis,
    right,
    down,
    [data.focal[0], data.focal[1], data.center[0], data.center[1]],
    [a, b, c, d],
    [e, p2, p1, 0.],
  ])
}

pub(super) struct Projector {
  pass: Fullscreen,
  sampler: wgpu::Sampler,
}
impl Projector {
  pub fn new(gpu: &Gpu) -> Self {
    let pass = Fullscreen::new(gpu, "panorama", wgpu::include_wgsl!("panorama.wgsl"));
    let sampler = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
      label: Some("fisheye bilinear"),
      mag_filter: wgpu::FilterMode::Linear,
      min_filter: wgpu::FilterMode::Linear,
      ..Default::default()
    });
    Self { pass, sampler }
  }
  pub fn draw(
    &self,
    gpu: &Gpu,
    encoder: &mut wgpu::CommandEncoder,
    target: &wgpu::Texture,
    input: &Input,
    (camera, mode): (Camera, PanoramaView),
    water: Option<WaterCalibration>,
  ) -> Result<()> {
    let eyes = input
      .eyes
      .as_ref()
      .context("expected a pair of panorama frames")?;
    let view = camera.panorama().context("missing panorama camera")?;
    let w = target.width() as f64;
    let h = target.height() as f64;
    let mapping = mode.mapping(camera).context("missing panorama mapping")?;
    let slope = 2. * mapping.half_width() / w;
    ensure!(
      slope.is_finite() && slope > 0.,
      "invalid panorama field of view"
    );
    let capture = eyes.capture;
    let rays = capture.rays(camera, view.horizon, slope)?;
    let mut params = [[0_f32; 4]; 17 + 2 * readout::COUNT];
    params[0] = [
      w as f32 * 0.5,
      h as f32 * 0.5,
      2.5_f32.to_radians().sin(),
      0.4_f32.to_radians(),
    ];
    params[1..7].copy_from_slice(&lens(capture.rear, rays)?);
    params[7..13].copy_from_slice(&lens(capture.front, rays)?);
    if view.stitch == Stitch::Water {
      let fit = water.unwrap_or_default();
      ensure!(fit.valid(), "invalid underwater lens fit");
      let wet = |model: WaterLens| {
        let limit = (model.limit().water_degrees - fit.margin_degrees).to_radians();
        let [a, b, c] = model.coefficients();
        let quarter = std::f64::consts::FRAC_PI_2;
        [
          a as f32,
          (b / quarter.powi(2)) as f32,
          (c / quarter.powi(4)) as f32,
          limit.cos() as f32,
        ]
      };
      params[13] = wet(fit.rear);
      params[14] = wet(fit.front);
      // A circular cap can extend outside a square sensor. Keep the
      // complete bilinear footprint on both original textures.
      params[15] = [
        fit.rear.limit().sensor_degrees.to_radians() as f32,
        fit.front.limit().sensor_degrees.to_radians() as f32,
        0.5 / input.texture.width() as f32,
        0.,
      ];
    }
    params[16] = [mapping.compression() as f32, slope as f32, 0., 0.];
    if let Some(rows) = &eyes.rows {
      params[15][3] = 1.;
      readout::encode(&mut params[17..], capture, rows)?;
    }
    let buffer = gpu
      .device
      .create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("panorama projection"),
        contents: bytemuck::cast_slice(&params),
        usage: wgpu::BufferUsages::UNIFORM,
      });
    let a = input.texture.create_view(&Default::default());
    let b = eyes.front.create_view(&Default::default());
    let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
      label: Some("panorama eyes"),
      layout: &self.pass.layout(),
      entries: &[
        wgpu::BindGroupEntry {
          binding: 0,
          resource: wgpu::BindingResource::TextureView(&a),
        },
        wgpu::BindGroupEntry {
          binding: 1,
          resource: wgpu::BindingResource::TextureView(&b),
        },
        wgpu::BindGroupEntry {
          binding: 2,
          resource: wgpu::BindingResource::Sampler(&self.sampler),
        },
        wgpu::BindGroupEntry {
          binding: 3,
          resource: buffer.as_entire_binding(),
        },
      ],
    });
    self.pass.draw(encoder, target, &group);
    Ok(())
  }
}
