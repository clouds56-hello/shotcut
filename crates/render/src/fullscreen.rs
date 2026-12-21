use crate::{Gpu, gpu::LINEAR};

pub(super) struct Fullscreen(wgpu::RenderPipeline);

impl Fullscreen {
  pub fn new(gpu: &Gpu, label: &str, shader: wgpu::ShaderModuleDescriptor<'_>) -> Self {
    Self::with_blend(gpu, label, shader, None)
  }
  /// Use one transfer function when grading or mixing in display space.
  pub fn with_transfer(gpu: &Gpu, label: &str, pass: &str) -> Self {
    let shader = wgpu::ShaderModuleDescriptor {
      label: Some(label),
      source: wgpu::ShaderSource::Wgsl([include_str!("transfer.wgsl"), pass].concat().into()),
    };
    Self::new(gpu, label, shader)
  }

  pub fn with_blend(
    gpu: &Gpu,
    label: &str,
    shader: wgpu::ShaderModuleDescriptor<'_>,
    blend: Option<wgpu::BlendState>,
  ) -> Self {
    let shader = gpu.device.create_shader_module(shader);
    Self::compile(gpu, label, &shader, blend, 1, "fragment")
  }
  pub fn sampled(
    gpu: &Gpu,
    entry: &str,
    shader: &wgpu::ShaderModule,
    blend: Option<wgpu::BlendState>,
    count: u32,
  ) -> Self {
    Self::compile(gpu, entry, shader, blend, count, entry)
  }
  fn compile(
    gpu: &Gpu,
    label: &str,
    shader: &wgpu::ShaderModule,
    blend: Option<wgpu::BlendState>,
    count: u32,
    entry: &str,
  ) -> Self {
    Self(
      gpu
        .device
        .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
          label: Some(label),
          layout: None,
          vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vertex"),
            compilation_options: Default::default(),
            buffers: &[],
          },
          primitive: Default::default(),
          depth_stencil: None,
          multisample: wgpu::MultisampleState {
            count,
            ..Default::default()
          },
          fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
              format: LINEAR,
              blend,
              write_mask: wgpu::ColorWrites::ALL,
            })],
          }),
          multiview_mask: None,
          cache: None,
        }),
    )
  }

  pub fn layout(&self) -> wgpu::BindGroupLayout {
    self.0.get_bind_group_layout(0)
  }

  pub fn draw(
    &self,
    encoder: &mut wgpu::CommandEncoder,
    target: &wgpu::Texture,
    group: &wgpu::BindGroup,
  ) {
    self.write(
      encoder,
      target,
      group,
      wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
    );
  }
  pub fn write(
    &self,
    encoder: &mut wgpu::CommandEncoder,
    target: &wgpu::Texture,
    group: &wgpu::BindGroup,
    load: wgpu::LoadOp<wgpu::Color>,
  ) {
    let view = target.create_view(&Default::default());
    self.write_view(encoder, &view, group, load, None)
  }
  pub fn write_view(
    &self,
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    group: &wgpu::BindGroup,
    load: wgpu::LoadOp<wgpu::Color>,
    strip: Option<(u32, u32, u32)>,
  ) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
      label: Some("fullscreen"),
      color_attachments: &[Some(wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations {
          load,
          store: wgpu::StoreOp::Store,
        },
      })],
      ..Default::default()
    });
    if let Some((y, width, height)) = strip {
      pass.set_viewport(0., y as f32, width as f32, height as f32, 0., 1.);
    }
    pass.set_pipeline(&self.0);
    pass.set_bind_group(0, group, &[]);
    pass.draw(0..3, 0..1);
  }
}
