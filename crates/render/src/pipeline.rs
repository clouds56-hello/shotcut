use crate::{
  Gpu, Input,
  gpu::{LINEAR, SRGB},
  graph::Quad,
};
use review_core::Effect;
use wgpu::{TextureFormat as Format, util::DeviceExt};

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Params {
  axes: [f32; 4],
  center_opacity_straight: [f32; 4],
  post: [f32; 4],
  orientation: [f32; 4],
}

pub(crate) struct Pipeline {
  pipeline: wgpu::RenderPipeline,
  sampler: wgpu::Sampler,
  output: bool,
}

impl Pipeline {
  pub fn new(gpu: &Gpu, output: bool) -> Self {
    let device = &gpu.device;
    let format: Format = if output { SRGB } else { LINEAR };
    let shader = device.create_shader_module(wgpu::include_wgsl!("picture.wgsl"));
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
      mag_filter: wgpu::FilterMode::Linear,
      min_filter: wgpu::FilterMode::Linear,
      ..Default::default()
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
      label: Some("composite"),
      layout: None,
      vertex: wgpu::VertexState {
        module: &shader,
        entry_point: Some("vertex"),
        compilation_options: Default::default(),
        buffers: &[],
      },
      primitive: wgpu::PrimitiveState {
        topology: wgpu::PrimitiveTopology::TriangleStrip,
        ..Default::default()
      },
      depth_stencil: None,
      multisample: Default::default(),
      fragment: Some(wgpu::FragmentState {
        module: &shader,
        entry_point: Some("fragment"),
        compilation_options: Default::default(),
        targets: &[Some(wgpu::ColorTargetState {
          format,
          blend: (!output).then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
          write_mask: wgpu::ColorWrites::ALL,
        })],
      }),
      multiview_mask: None,
      cache: None,
    });
    Self {
      pipeline,
      sampler,
      output,
    }
  }

  fn group(&self, gpu: &Gpu, input: &Input, q: Quad, effect: Option<Effect>) -> wgpu::BindGroup {
    let mut post = [1., 1., 1., if self.output { 1. } else { 0. }];
    match effect {
      Some(Effect::Exposure { stops }) => post[0] = stops.exp2() as f32,
      Some(Effect::Saturation { amount }) => post[1] = amount as f32,
      Some(Effect::Contrast { amount }) => post[2] = amount as f32,
      None => {}
    }
    let p = Params {
      axes: [q.x[0], q.x[1], q.y[0], q.y[1]],
      center_opacity_straight: [
        q.center[0],
        q.center[1],
        q.opacity,
        if input.straight { 1. } else { 0. },
      ],
      post,
      orientation: input.orientation,
    };
    let params = gpu
      .device
      .create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("plane parameters"),
        contents: bytemuck::bytes_of(&p),
        usage: wgpu::BufferUsages::UNIFORM,
      });
    let view = input.texture.create_view(&Default::default());
    gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
      label: None,
      layout: &self.pipeline.get_bind_group_layout(0),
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
    })
  }

  pub fn draw<'a>(
    &self,
    gpu: &Gpu,
    encoder: &mut wgpu::CommandEncoder,
    texture: &wgpu::Texture,
    items: impl IntoIterator<Item = (&'a Input, Quad, Option<Effect>)>,
  ) {
    let view = texture.create_view(&Default::default());
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
      label: Some("picture"),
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
    pass.set_pipeline(&self.pipeline);
    for (input, quad, effect) in items {
      let group = self.group(gpu, input, quad, effect);
      pass.set_bind_group(0, &group, &[]);
      pass.draw(0..4, 0..1);
    }
  }
}
