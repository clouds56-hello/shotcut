use crate::observer::picking::{self, LayerTarget};
use crate::{
  Gpu, Input,
  gpu::{LINEAR, SRGB},
  graph::{Quad, Transfer},
};
use review_core::{BlendMode, Mesh};
use wgpu::{TextureFormat as Format, util::DeviceExt};

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Params {
  axes: [f32; 4],
  center_opacity_straight: [f32; 4],
  post: [f32; 4],
  orientation: [f32; 4],
  video: [f32; 4],
  grid: [f32; 4],
}

pub(crate) struct Pipeline {
  pipeline: wgpu::RenderPipeline,
  screen: Option<wgpu::RenderPipeline>,
  erase: Option<wgpu::RenderPipeline>,
  pick: std::sync::OnceLock<wgpu::RenderPipeline>,
  shader: wgpu::ShaderModule,
  sampler: wgpu::Sampler,
  output: bool,
  neutral: wgpu::Buffer,
}

fn vertices(mesh: Option<&Mesh>) -> std::ops::Range<u32> {
  let cells = mesh.map_or(1, |m| u32::from(m.columns - 1) * u32::from(m.rows - 1));
  0..6 * cells
}
impl Pipeline {
  pub fn new(gpu: &Gpu, output: bool) -> Self {
    let device = &gpu.device;
    let format: Format = if output { SRGB } else { LINEAR };
    let shader = gpu.image_shader(
      "plane shading",
      concat!(
        include_str!("transfer.wgsl"),
        "\n",
        include_str!("picture.wgsl")
      ),
    );
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
      mag_filter: wgpu::FilterMode::Linear,
      min_filter: wgpu::FilterMode::Linear,
      ..Default::default()
    });
    let build = |label, blend| Self::build(device, &shader, label, format, blend, "fragment");
    let over = wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING;
    let pipeline = build("composite", (!output).then_some(over));
    // In premultiplied linear RGB, screen is S + D * (1 - S).
    // Coverage is the ordinary union of the two alpha channels.
    let screen = (!output).then(|| {
      build(
        "screen",
        Some(wgpu::BlendState {
          color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrc,
            operation: wgpu::BlendOperation::Add,
          },
          alpha: over.alpha,
        }),
      )
    });
    // Destination-out attenuates premultiplied color and coverage equally.
    // Ignoring source RGB also keeps colored mattes out of the output.
    let erase = (!output).then(|| {
      let keep = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Zero,
        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
        operation: wgpu::BlendOperation::Add,
      };
      build(
        "erase",
        Some(wgpu::BlendState {
          color: keep,
          alpha: keep,
        }),
      )
    });
    Self {
      pipeline,
      screen,
      erase,
      pick: Default::default(),
      shader,
      sampler,
      output,
      neutral: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("flat plane"),
        contents: &[0; 32],
        usage: wgpu::BufferUsages::STORAGE,
      }),
    }
  }

  fn build(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    label: &str,
    format: Format,
    blend: Option<wgpu::BlendState>,
    entry: &str,
  ) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
      label: Some(label),
      layout: None,
      vertex: wgpu::VertexState {
        module: shader,
        entry_point: Some("vertex"),
        compilation_options: Default::default(),
        buffers: &[],
      },
      primitive: wgpu::PrimitiveState {
        topology: wgpu::PrimitiveTopology::TriangleList,
        ..Default::default()
      },
      depth_stencil: None,
      multisample: Default::default(),
      fragment: Some(wgpu::FragmentState {
        module: shader,
        entry_point: Some(entry),
        compilation_options: Default::default(),
        targets: &[Some(wgpu::ColorTargetState {
          format,
          blend,
          write_mask: wgpu::ColorWrites::ALL,
        })],
      }),
      multiview_mask: None,
      cache: None,
    })
  }

  fn for_mode(&self, mode: BlendMode) -> &wgpu::RenderPipeline {
    match mode {
      BlendMode::Normal => &self.pipeline,
      BlendMode::Screen => self.screen.as_ref().expect("blend only while compositing"),
      BlendMode::Erase => self.erase.as_ref().expect("blend only while compositing"),
    }
  }

  fn group(
    &self,
    gpu: &Gpu,
    input: &Input,
    q: Quad,
    effect: Option<[f32; 3]>,
    mesh: Option<&Mesh>,
    pipeline: &wgpu::RenderPipeline,
  ) -> wgpu::BindGroup {
    let [exposure, saturation, contrast] = effect.unwrap_or([1.; 3]);
    let post = [
      exposure,
      saturation,
      contrast,
      if self.output { 1. } else { 0. },
    ];
    let transfer = match q.transfer {
      Transfer::Identity => 0.,
      Transfer::Encode => 1.,
      Transfer::Decode => -1.,
    };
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
      video: input.video_params(),
      grid: mesh.map_or([2., 2., 0., transfer], |m| {
        [m.columns as f32, m.rows as f32, m.amount as f32, transfer]
      }),
    };
    let params = gpu
      .device
      .create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("plane parameters"),
        contents: bytemuck::bytes_of(&p),
        usage: wgpu::BufferUsages::UNIFORM,
      });
    let (view, chroma) = input.planes();
    let grid = mesh.map(|m| {
      gpu
        .device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
          label: Some("deformation offsets"),
          contents: bytemuck::cast_slice(&m.offsets),
          usage: wgpu::BufferUsages::STORAGE,
        })
    });
    gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
      label: None,
      layout: &pipeline.get_bind_group_layout(0),
      entries: &[
        wgpu::BindGroupEntry {
          binding: 0,
          resource: wgpu::BindingResource::TextureView(&view),
        },
        wgpu::BindGroupEntry {
          binding: 4,
          resource: wgpu::BindingResource::TextureView(&chroma),
        },
        wgpu::BindGroupEntry {
          binding: 1,
          resource: wgpu::BindingResource::Sampler(&self.sampler),
        },
        wgpu::BindGroupEntry {
          binding: 2,
          resource: params.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
          binding: 3,
          resource: grid.as_ref().unwrap_or(&self.neutral).as_entire_binding(),
        },
      ],
    })
  }

  /// A separate target lets coverage affect selection without changing
  /// color, blend space or the alpha of fine details in the picture.
  pub fn identify<'a>(
    &self,
    gpu: &Gpu,
    encoder: &mut wgpu::CommandEncoder,
    target: &LayerTarget,
    items: impl Iterator<Item = (&'a Input, &'a crate::graph::Draw)>,
  ) {
    let pipeline = self.pick.get_or_init(|| {
      Self::build(
        &gpu.device,
        &self.shader,
        "select artwork",
        picking::FORMAT,
        None,
        "identify",
      )
    });
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
      label: Some("visible scene layers"),
      color_attachments: &[Some(target.attachment())],
      ..Default::default()
    });
    pass.set_pipeline(pipeline);
    for (input, item) in items {
      let mesh = item.mesh.as_ref();
      let group = self.group(gpu, input, item.quad, None, mesh, pipeline);
      pass.set_bind_group(0, &group, &[]);
      pass.draw(vertices(mesh), item.slot..item.slot + 1);
    }
  }

  pub fn draw<'a>(
    &self,
    gpu: &Gpu,
    encoder: &mut wgpu::CommandEncoder,
    texture: &wgpu::Texture,
    items: impl IntoIterator<Item = (&'a Input, Quad, Option<[f32; 3]>, Option<&'a Mesh>)>,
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
    let mut current = None;
    for (input, quad, effect, mesh) in items {
      if current != Some(quad.blend) {
        pass.set_pipeline(self.for_mode(quad.blend));
        current = Some(quad.blend);
      }
      let group = self.group(gpu, input, quad, effect, mesh, self.for_mode(quad.blend));
      pass.set_bind_group(0, &group, &[]);
      pass.draw(vertices(mesh), 0..1);
    }
  }
}
