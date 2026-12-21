use crate::{Gpu, Input, fullscreen::Fullscreen};
use review_core::{Blend, Direction};
use wgpu::util::DeviceExt;

pub(super) struct Transition(Fullscreen);

impl Transition {
  pub fn new(gpu: &Gpu) -> Self {
    Self(Fullscreen::with_transfer(
      gpu,
      "film transition",
      include_str!("transition.wgsl"),
    ))
  }

  pub fn draw(
    &self,
    gpu: &Gpu,
    encoder: &mut wgpu::CommandEncoder,
    target: &wgpu::Texture,
    inputs: [&Input; 2],
    blend: Blend,
    progress: f32,
  ) {
    // A zero axis marks a dissolve. Only wipes need feathering, so
    // the fourth component can select the transfer on a dissolve.
    let tail = match blend {
      Blend::Dissolve => [0., 0., 0.],
      Blend::DisplayDissolve => [0., 0., 1.],
      Blend::Wipe { direction, feather } => {
        let [x, y] = match direction {
          Direction::Left => [-1., 0.],
          Direction::Right => [1., 0.],
          Direction::Up => [0., -1.],
          Direction::Down => [0., 1.],
        };
        [x, y, feather as f32]
      }
    };
    let params = gpu
      .device
      .create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("transition parameters"),
        contents: bytemuck::cast_slice(&[progress, tail[0], tail[1], tail[2]]),
        usage: wgpu::BufferUsages::UNIFORM,
      });
    let views = inputs.map(|input| input.texture.create_view(&Default::default()));
    let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
      label: Some("transition inputs"),
      layout: &self.0.layout(),
      entries: &[
        wgpu::BindGroupEntry {
          binding: 0,
          resource: wgpu::BindingResource::TextureView(&views[0]),
        },
        wgpu::BindGroupEntry {
          binding: 1,
          resource: wgpu::BindingResource::TextureView(&views[1]),
        },
        wgpu::BindGroupEntry {
          binding: 2,
          resource: params.as_entire_binding(),
        },
      ],
    });
    self.0.draw(encoder, target, &group);
  }
}
