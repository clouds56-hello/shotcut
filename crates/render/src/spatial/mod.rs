//! Spatial filming is lazy. A flat edit never creates these pipelines,
//! vertex buffers or depth attachments.
mod peel;
mod shape;
use crate::observer::picking::{self, LayerTarget};
use crate::{
  Gpu, Input,
  fullscreen::Fullscreen,
  gpu::LINEAR,
  graph::spatial::{StagePass, Surface},
  pool::Pool,
};
use anyhow::{Result, bail, ensure};
use review_core::{Emitter, LightContribution, MAX_LIGHTS, Size};
use wgpu::{TextureFormat as Format, TextureUsages as Uses, util::DeviceExt};

const DEPTH: Format = Format::Depth32Float;
const PUPIL_SAMPLES: u32 = 16;

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Lamp {
  source: [f32; 4],
  energy: [f32; 4],
}

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Params {
  world: [[f32; 4]; 4],
  normals: [[f32; 4]; 4],
  clip: [[f32; 4]; 4],
  tint: [f32; 4],
  orientation: [f32; 4],
  video: [f32; 4],
  flags: [f32; 4],
  lens: [f32; 4],
  ambient: [f32; 4],
  eye: [f32; 4],
  specular: [f32; 4],
  lamps: [Lamp; MAX_LIGHTS],
  primitive: [u32; 2],
  pixel: [f32; 2],
}

struct Item {
  group: wgpu::BindGroup,
  shape: shape::Shape,
  opaque: bool,
  fractional: bool,
}

struct Attachments {
  size: Size,
  samples: u32,
  depth: wgpu::TextureView,
  color: Option<wgpu::TextureView>,
}

struct Pipelines {
  opaque: wgpu::RenderPipeline,
  fractional: wgpu::RenderPipeline,
}

struct Raster<'a> {
  gpu: &'a Gpu,
  shader: &'a wgpu::ShaderModule,
  layout: &'a wgpu::PipelineLayout,
  count: u32,
  vertex: &'static str,
}
impl Raster<'_> {
  fn pipeline(&self, entry: &str, write: bool, order: bool) -> wgpu::RenderPipeline {
    self.with_format(entry, write, order, LINEAR)
  }

  fn with_format(
    &self,
    entry: &str,
    write: bool,
    order: bool,
    format: Format,
  ) -> wgpu::RenderPipeline {
    let targets = [
      Some(wgpu::ColorTargetState {
        format,
        blend: (!write).then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        write_mask: wgpu::ColorWrites::ALL,
      }),
      order.then_some(wgpu::ColorTargetState {
        format: peel::ORDER,
        blend: None,
        write_mask: wgpu::ColorWrites::ALL,
      }),
    ];
    self
      .gpu
      .device
      .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(entry),
        layout: Some(self.layout),
        vertex: wgpu::VertexState {
          module: self.shader,
          entry_point: Some(self.vertex),
          compilation_options: Default::default(),
          buffers: &[Some(shape::Shape::layout())],
        },
        // Y points down in scene coordinates.
        primitive: wgpu::PrimitiveState {
          front_face: wgpu::FrontFace::Cw,
          ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
          format: DEPTH,
          depth_write_enabled: Some(write),
          depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
          stencil: Default::default(),
          bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
          count: self.count,
          ..Default::default()
        },
        fragment: Some(wgpu::FragmentState {
          module: self.shader,
          entry_point: Some(entry),
          compilation_options: Default::default(),
          targets: if order { &targets } else { &targets[..1] },
        }),
        multiview_mask: None,
        cache: None,
      })
  }
}

impl Pipelines {
  fn new(
    gpu: &Gpu,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    count: u32,
  ) -> Self {
    let raster = Raster {
      gpu,
      shader,
      layout,
      count,
      vertex: "vertex",
    };
    Self {
      opaque: raster.pipeline("solid", true, false),
      fractional: raster.pipeline("coverage", false, false),
    }
  }

  // A single-pass scene honors declaration order even for coplanar
  // artwork with both solid and fractional texels.
  fn draw_ordered(&self, pass: &mut wgpu::RenderPass<'_>, items: &[Item], sample: u32) {
    let mut solid = None;
    for item in items {
      pass.set_bind_group(0, &item.group, &[]);
      if item.opaque {
        if solid != Some(true) {
          pass.set_pipeline(&self.opaque);
          solid = Some(true);
        }
        item.shape.draw(pass, sample);
      }
      if item.fractional {
        if solid != Some(false) {
          pass.set_pipeline(&self.fractional);
          solid = Some(false);
        }
        item.shape.draw(pass, sample);
      }
    }
  }

  // Beyond the exact front layers, establish the opaque depth first.
  fn draw_tail(&self, pass: &mut wgpu::RenderPass<'_>, items: &[Item], sample: u32) {
    pass.set_pipeline(&self.opaque);
    for item in items.iter().filter(|item| item.opaque) {
      pass.set_bind_group(0, &item.group, &[]);
      item.shape.draw(pass, sample);
    }
    pass.set_pipeline(&self.fractional);
    for item in items.iter().filter(|item| item.fractional) {
      pass.set_bind_group(0, &item.group, &[]);
      item.shape.draw(pass, sample);
    }
  }
}

pub(super) struct Outputs<'a> {
  pub color: &'a wgpu::Texture,
  pub layers: Option<LayerTarget>,
}

pub(super) struct Spatial {
  pick: wgpu::RenderPipeline,
  pick_depth: Option<(Size, wgpu::TextureView)>,
  layout: wgpu::BindGroupLayout,
  single: Pipelines,
  aa: Pipelines,
  integrate: Fullscreen,
  white: Input,
  sampler: wgpu::Sampler,
  buffers: shape::Cache,
  attachments: Option<Attachments>,
  peeling: peel::Peeling,
}

impl Spatial {
  pub fn new(gpu: &Gpu) -> Result<Self> {
    let device = &gpu.device;
    let errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let shader = gpu.image_shader("spatial surface", include_str!("stage.wgsl"));
    let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
      binding,
      visibility,
      ty,
      count: None,
    };
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
      label: Some("spatial material"),
      entries: &[
        entry(
          0,
          wgpu::ShaderStages::FRAGMENT,
          wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
          },
        ),
        entry(
          3,
          wgpu::ShaderStages::FRAGMENT,
          wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
          },
        ),
        entry(
          1,
          wgpu::ShaderStages::FRAGMENT,
          wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        ),
        entry(
          2,
          wgpu::ShaderStages::VERTEX_FRAGMENT,
          wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
          },
        ),
      ],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
      label: Some("stage"),
      bind_group_layouts: &[Some(&layout)],
      immediate_size: 0,
    });
    let pick = Raster {
      gpu,
      shader: &shader,
      layout: &pipeline_layout,
      count: 1,
      vertex: "vertex",
    }
    .with_format("identify", true, false, picking::FORMAT);
    let single = Pipelines::new(gpu, &shader, &pipeline_layout, 1);
    let aa = Pipelines::new(gpu, &shader, &pipeline_layout, 4);
    let plus = wgpu::BlendComponent {
      src_factor: wgpu::BlendFactor::One,
      dst_factor: wgpu::BlendFactor::One,
      operation: wgpu::BlendOperation::Add,
    };
    let integrate = Fullscreen::with_blend(
      gpu,
      "integrate lens",
      wgpu::include_wgsl!("integrate.wgsl"),
      Some(wgpu::BlendState {
        color: plus,
        alpha: plus,
      }),
    );
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
      mag_filter: wgpu::FilterMode::Linear,
      min_filter: wgpu::FilterMode::Linear,
      ..Default::default()
    });
    if let Some(e) = pollster::block_on(errors.pop()) {
      bail!("{e}")
    }
    let white = gpu.upload(
      Size {
        width: 1,
        height: 1,
      },
      &[255; 4],
    )?;
    Ok(Self {
      layout,
      pick,
      pick_depth: None,
      single,
      aa,
      integrate,
      white,
      sampler,
      buffers: Default::default(),
      attachments: None,
      peeling: Default::default(),
    })
  }

  fn item(
    &mut self,
    gpu: &Gpu,
    s: &Surface,
    input: Option<&Input>,
    scene: &StagePass,
    primitive: u32,
  ) -> Result<Item> {
    ensure!(s.lighting.lights.len() <= MAX_LIGHTS, "too many lights");
    let shape = self.buffers.get(gpu, s)?;
    let textured = input.is_some();
    let input = input.unwrap_or(&self.white);
    let [r, g, b] = s.lighting.ambient;
    let mut params = Params {
      world: s.world,
      normals: s.normal,
      clip: s.clip,
      tint: s.tint,
      orientation: input.orientation,
      video: input.video_params(),
      flags: [
        u8::from(input.straight) as f32,
        u8::from(s.unlit) as f32,
        s.lighting.lights.len() as f32,
        match s.faces {
          review_core::Faces::Both => 0.,
          review_core::Faces::Front => 1.,
          review_core::Faces::Back => -1.,
        },
      ],
      lens: scene.lens,
      ambient: [r, g, b, 0.],
      eye: s.eye,
      specular: s.specular.map_or([0.; 4], |v| {
        let [r, g, b] = v.color;
        [r, g, b, v.exponent]
      }),
      primitive: [primitive, s.slot],
      pixel: [2. / scene.size.width as f32, 2. / scene.size.height as f32],
      lamps: [Lamp {
        source: [0.; 4],
        energy: [0.; 4],
      }; MAX_LIGHTS],
    };
    for (dst, src) in params.lamps.iter_mut().zip(&s.lighting.lights) {
      let (xyz, w) = match src.source {
        Emitter::Directional { toward } => (toward, 0.),
        Emitter::Point { position, radius } => (position, radius),
      };
      let [x, y, z] = xyz.map(|v| v as f32);
      let [r, g, b] = src.color.map(|x| x * src.intensity as f32);
      let mode = match src.contribution {
        LightContribution::Diffuse => -1.,
        LightContribution::Both => 0.,
        LightContribution::Specular => 1.,
      };
      *dst = Lamp {
        source: [x, y, z, w as f32],
        energy: [r, g, b, mode],
      };
    }
    let buffer = gpu
      .device
      .create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("stage uniforms"),
        contents: bytemuck::bytes_of(&params),
        usage: wgpu::BufferUsages::UNIFORM,
      });
    let (view, chroma) = input.planes();
    let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
      label: Some("stage surface"),
      layout: &self.layout,
      entries: &[
        wgpu::BindGroupEntry {
          binding: 0,
          resource: wgpu::BindingResource::TextureView(&view),
        },
        wgpu::BindGroupEntry {
          binding: 3,
          resource: wgpu::BindingResource::TextureView(&chroma),
        },
        wgpu::BindGroupEntry {
          binding: 1,
          resource: wgpu::BindingResource::Sampler(&self.sampler),
        },
        wgpu::BindGroupEntry {
          binding: 2,
          resource: buffer.as_entire_binding(),
        },
      ],
    });
    Ok(Item {
      shape,
      group,
      opaque: s.tint[3] >= 1.,
      fractional: textured || s.tint[3] < 1.,
    })
  }

  fn resize(&mut self, gpu: &Gpu, size: Size, samples: u32) -> Result<()> {
    if self
      .attachments
      .as_ref()
      .is_some_and(|a| a.size == size && a.samples == samples)
    {
      return Ok(());
    }
    let view = |format| {
      gpu
        .multisample(size, format, Uses::RENDER_ATTACHMENT, samples)
        .map(|t| t.create_view(&Default::default()))
    };
    self.attachments = Some(Attachments {
      size,
      samples,
      depth: view(DEPTH)?,
      color: (samples > 1).then(|| view(LINEAR)).transpose()?,
    });
    Ok(())
  }

  fn identify(
    &mut self,
    gpu: &Gpu,
    encoder: &mut wgpu::CommandEncoder,
    target: &LayerTarget,
    size: Size,
    items: &[Item],
  ) -> Result<()> {
    if self.pick_depth.as_ref().is_none_or(|(s, _)| *s != size) {
      let texture = gpu.texture(size, DEPTH, Uses::RENDER_ATTACHMENT)?;
      self.pick_depth = Some((size, texture.create_view(&Default::default())));
    }
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
      label: Some("visible spatial layers"),
      color_attachments: &[Some(target.attachment())],
      depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
        view: &self.pick_depth.as_ref().unwrap().1,
        depth_ops: Some(wgpu::Operations {
          load: wgpu::LoadOp::Clear(0.),
          store: wgpu::StoreOp::Discard,
        }),
        stencil_ops: None,
      }),
      ..Default::default()
    });
    pass.set_pipeline(&self.pick);
    for item in items {
      pass.set_bind_group(0, &item.group, &[]);
      item.shape.draw(&mut pass, 0);
    }
    Ok(())
  }

  pub fn draw<'a>(
    &mut self,
    gpu: &Gpu,
    encoder: &mut wgpu::CommandEncoder,
    pool: &Pool,
    outputs: Outputs<'_>,
    scene: &StagePass,
    input: impl Fn(usize) -> &'a Input,
  ) -> Result<usize> {
    let target = outputs.color;
    let lens = scene.lens[3] > 0.;
    let samples = if lens { PUPIL_SAMPLES } else { 1 };
    // Bound MSAA color and depth storage to 128 MiB. Lens samples
    // integrate the pixel footprint directly, sharing one scratch target.
    let pixels = u64::from(scene.size.width) * u64::from(scene.size.height);
    let msaa = if pixels <= 128 * 1024 * 1024 / (4 * 12) && !lens {
      4
    } else {
      1
    };
    let layers = peel::layers(scene);
    if layers > 0 {
      self.attachments = None;
      self.peeling.prepare(gpu, scene.size, msaa, &self.layout)?;
    } else {
      self.peeling.release();
      self.resize(gpu, scene.size, msaa)?;
    }
    let mut primitive = 1u32;
    let mut items = Vec::with_capacity(scene.surfaces.len());
    for surface in &scene.surfaces {
      let item = self.item(gpu, surface, surface.input.map(&input), scene, primitive)?;
      primitive = primitive
        .checked_add(item.shape.triangles())
        .ok_or_else(|| anyhow::anyhow!("too many spatial triangles"))?;
      items.push(item);
    }
    if let Some(target) = outputs.layers {
      self.identify(gpu, encoder, &target, scene.size, &items)?;
    }
    let intermediate = lens.then(|| pool.take(gpu, scene.size)).transpose()?;
    let output = intermediate
      .as_ref()
      .map_or(target, |t| &t.input.texture)
      .create_view(&Default::default());
    let integral = lens.then(|| {
      gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("pupil sample"),
        layout: &self.integrate.layout(),
        entries: &[wgpu::BindGroupEntry {
          binding: 0,
          resource: wgpu::BindingResource::TextureView(&output),
        }],
      })
    });
    let mut passes = 0;
    let pipelines = if msaa > 1 { &self.aa } else { &self.single };
    for sample in 0..samples {
      if layers > 0 {
        passes += self.peeling.draw(encoder, &output, &items, sample, layers);
      } else {
        passes += 1;
        let buffers = self.attachments.as_ref().expect("allocated attachments");
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
          label: Some("film stage"),
          color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: buffers.color.as_ref().unwrap_or(&output),
            resolve_target: buffers.color.as_ref().map(|_| &output),
            depth_slice: None,
            ops: wgpu::Operations {
              load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
              store: if msaa > 1 {
                wgpu::StoreOp::Discard
              } else {
                wgpu::StoreOp::Store
              },
            },
          })],
          depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &buffers.depth,
            depth_ops: Some(wgpu::Operations {
              load: wgpu::LoadOp::Clear(0.),
              store: wgpu::StoreOp::Discard,
            }),
            stencil_ops: None,
          }),
          ..Default::default()
        });
        pipelines.draw_ordered(&mut pass, &items, sample);
      }
      if let Some(group) = &integral {
        let load = if sample == 0 {
          wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
        } else {
          wgpu::LoadOp::Load
        };
        self.integrate.write(encoder, target, group, load);
        passes += 1;
      }
    }
    Ok(passes)
  }
}
