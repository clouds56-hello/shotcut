use crate::{Gpu, Input, gpu::LINEAR};
use review_core::{Blend, Direction};
use wgpu::util::DeviceExt;

pub(super) struct Transition(wgpu::RenderPipeline);

impl Transition {
  pub fn new(gpu: &Gpu) -> Self {
    let shader = gpu
      .device
      .create_shader_module(wgpu::include_wgsl!("transition.wgsl"));
    Self(
      gpu
        .device
        .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
          label: Some("film transition"),
          layout: None,
          vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vertex"),
            compilation_options: Default::default(),
            buffers: &[],
          },
          primitive: Default::default(),
          depth_stencil: None,
          multisample: Default::default(),
          fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fragment"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
              format: LINEAR,
              blend: None,
              write_mask: wgpu::ColorWrites::ALL,
            })],
          }),
          multiview_mask: None,
          cache: None,
        }),
    )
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
    let tail = match blend {
      Blend::Dissolve => [0., 0., 0.],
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
      layout: &self.0.get_bind_group_layout(0),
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
    let view = target.create_view(&Default::default());
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
      label: Some("transition"),
      color_attachments: &[Some(wgpu::RenderPassColorAttachment {
        view: &view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations {
          load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
          store: wgpu::StoreOp::Store,
        },
      })],
      ..Default::default()
    });
    pass.set_pipeline(&self.0);
    pass.set_bind_group(0, &group, &[]);
    pass.draw(0..3, 0..1);
  }
}
