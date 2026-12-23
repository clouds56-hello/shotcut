//! Small GPU reductions share a submission pattern. Each workgroup reads
//! a 64 by 64 region of the linear picture. Transfer only the counters
//! and let normal presentation finish them while it converts the frame.
use crate::{Gpu, Rendered};
use anyhow::{Result, bail};
use review_core::Size;
use wgpu::BufferUsages as Uses;

pub(super) struct Meter<R> {
  label: &'static str,
  shader: fn() -> wgpu::ShaderModuleDescriptor<'static>,
  bytes: u64,
  parse: fn(Size, &[u8]) -> Result<R>,
  pass: Option<Counters>,
}

impl<R> Meter<R> {
  pub(super) fn new(
    label: &'static str,
    shader: fn() -> wgpu::ShaderModuleDescriptor<'static>,
    bytes: u64,
    parse: fn(Size, &[u8]) -> Result<R>,
  ) -> Self {
    Self {
      label,
      shader,
      bytes,
      parse,
      pass: None,
    }
  }

  pub(super) fn measure<T>(
    &mut self,
    gpu: &Gpu,
    frame: &Rendered,
    present: impl FnOnce(&Gpu) -> T,
  ) -> (T, Result<R>) {
    let pass = match &mut self.pass {
      Some(pass) => pass,
      None => match Counters::new(gpu, self.label, (self.shader)(), self.bytes) {
        Ok(pass) => self.pass.insert(pass),
        Err(err) => return (present(gpu), Err(err)),
      },
    };
    let view = frame.linear_view();
    let binding = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
      label: Some("Picture and counters"),
      layout: &pass.pipeline.get_bind_group_layout(0),
      entries: &[
        wgpu::BindGroupEntry {
          binding: 0,
          resource: wgpu::BindingResource::TextureView(&view),
        },
        wgpu::BindGroupEntry {
          binding: 1,
          resource: pass.bins.as_entire_binding(),
        },
      ],
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.clear_buffer(&pass.bins, 0, None);
    let size = frame.size;
    {
      let mut compute = encoder.begin_compute_pass(&Default::default());
      compute.set_pipeline(&pass.pipeline);
      compute.set_bind_group(0, &binding, &[]);
      compute.dispatch_workgroups(size.width.div_ceil(64), size.height.div_ceil(64), 1);
    }
    encoder.copy_buffer_to_buffer(&pass.bins, 0, &pass.output, 0, self.bytes);
    let transfer = gpu.download(encoder, &pass.output);
    let output = present(gpu);
    (output, transfer.read(|bytes| (self.parse)(size, bytes)))
  }
}

struct Counters {
  pipeline: wgpu::ComputePipeline,
  bins: wgpu::Buffer,
  output: wgpu::Buffer,
}

impl Counters {
  fn new(
    gpu: &Gpu,
    label: &'static str,
    shader: wgpu::ShaderModuleDescriptor<'static>,
    bytes: u64,
  ) -> Result<Self> {
    let d = &gpu.device;
    let errors = d.push_error_scope(wgpu::ErrorFilter::Validation);
    let module = d.create_shader_module(shader);
    let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
      label: Some(label),
      layout: None,
      module: &module,
      entry_point: Some("measure"),
      compilation_options: Default::default(),
      cache: None,
    });
    let buffer = |label, usage| {
      d.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes,
        usage,
        mapped_at_creation: false,
      })
    };
    let bins = buffer(label, Uses::STORAGE | Uses::COPY_SRC | Uses::COPY_DST);
    let output = buffer("Counter readback", Uses::MAP_READ | Uses::COPY_DST);
    if let Some(error) = pollster::block_on(errors.pop()) {
      bail!("{label} unavailable: {error}");
    }
    Ok(Self {
      pipeline,
      bins,
      output,
    })
  }
}
