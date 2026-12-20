use crate::{Gpu, Input, fullscreen::Fullscreen};
use wgpu::util::DeviceExt;

pub(super) struct Blur {
  pipeline: Fullscreen,
  sampler: wgpu::Sampler,
}

// Pair adjacent samples using linear filtering. A wide blur first steps
// down in resolution so each axis needs at most sixteen pairs per side.
fn weights(sigma: f64, horizontal: bool) -> [[f32; 4]; 17] {
  let radius = (3. * sigma).ceil().min(32.) as usize;
  let count = radius.div_ceil(2);
  let mut data = [[0.; 4]; 17];
  let gaussian = |i: usize| (-0.5 * (i as f64 / sigma).powi(2)).exp();
  let mut sum = 1.;
  for (pair, tap) in data[1..=count].iter_mut().enumerate() {
    let i = 2 * pair + 1;
    let a = gaussian(i);
    let b = if i < radius { gaussian(i + 1) } else { 0. };
    let weight = a + b;
    sum += 2. * weight;
    tap[0] = (i as f64 + b / weight) as f32;
    tap[1] = weight as f32;
  }
  let [x, y] = if horizontal { [1., 0.] } else { [0., 1.] };
  data[0] = [x, y, 1. / sum as f32, count as f32];
  data
}

impl Blur {
  pub fn new(gpu: &Gpu) -> Self {
    Self {
      pipeline: Fullscreen::new(gpu, "Gaussian blur", wgpu::include_wgsl!("blur.wgsl")),
      sampler: gpu.device.create_sampler(&wgpu::SamplerDescriptor {
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
      }),
    }
  }

  pub fn draw(
    &self,
    gpu: &Gpu,
    encoder: &mut wgpu::CommandEncoder,
    output: &wgpu::Texture,
    input: &Input,
    sigma: f64,
    horizontal: bool,
  ) {
    let taps = weights(sigma, horizontal);
    let params = gpu
      .device
      .create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Gaussian taps"),
        contents: bytemuck::cast_slice(&taps),
        usage: wgpu::BufferUsages::UNIFORM,
      });
    let view = input.texture.create_view(&Default::default());
    let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
      label: Some("blur input"),
      layout: &self.pipeline.layout(),
      entries: &[
        wgpu::BindGroupEntry {
          binding: 0,
          resource: wgpu::BindingResource::TextureView(&view),
        },
        wgpu::BindGroupEntry {
          binding: 1,
          resource: wgpu::BindingResource::Sampler(&self.sampler),
        },
        wgpu::BindGroupEntry {
          binding: 2,
          resource: params.as_entire_binding(),
        },
      ],
    });
    self.pipeline.draw(encoder, output, &group);
  }
}
