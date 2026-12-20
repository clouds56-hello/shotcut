//! An optional reduction of the same linear surface used for presentation.
//! The CPU receives 4 KiB of counters irrespective of the picture size.
use crate::{Gpu, Rendered, Renderer};
use anyhow::{Result, bail, ensure};
use review_core::Size;
use serde::Serialize;
use wgpu::BufferUsages as Uses;

const COUNTERS: u64 = 4 * 256 + 9;
const BYTES: u64 = COUNTERS * 4;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Histogram {
  pub red: Vec<u32>,
  pub green: Vec<u32>,
  pub blue: Vec<u32>,
  pub luma: Vec<u32>,
}

/// Count the union as well as individual channels. A pixel can exceed
/// white in red and fall below black in blue at the same time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Excursions {
  pub pixels: u32,
  pub rgb: [u32; 3],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ColorReport {
  pub size: Size,
  pub samples: u32,
  pub transparent: u32,
  pub below: Excursions,
  pub above: Excursions,
  pub histogram: Histogram,
}

impl ColorReport {
  fn parse(size: Size, bytes: &[u8]) -> Result<Self> {
    let counts: &[u32] = bytemuck::cast_slice(bytes);
    ensure!(
      counts.len() == COUNTERS as usize,
      "invalid scope buffer length"
    );
    let samples = size.width * size.height;
    for channel in counts[..1024].as_chunks::<256>().0 {
      ensure!(
        channel.iter().copied().map(u64::from).sum::<u64>() == u64::from(samples),
        "incomplete color histogram"
      );
    }
    let excursions = |i: usize| Excursions {
      pixels: counts[i],
      rgb: [counts[i + 1], counts[i + 2], counts[i + 3]],
    };
    Ok(Self {
      size,
      samples,
      transparent: counts[1032],
      below: excursions(1024),
      above: excursions(1028),
      histogram: Histogram {
        red: counts[0..256].to_vec(),
        green: counts[256..512].to_vec(),
        blue: counts[512..768].to_vec(),
        luma: counts[768..1024].to_vec(),
      },
    })
  }
}

pub(super) struct Meter {
  pipeline: wgpu::ComputePipeline,
  bins: wgpu::Buffer,
  output: wgpu::Buffer,
}

impl Meter {
  fn new(gpu: &Gpu) -> Result<Self> {
    let d = &gpu.device;
    let errors = d.push_error_scope(wgpu::ErrorFilter::Validation);
    let module = d.create_shader_module(wgpu::include_wgsl!("scopes.wgsl"));
    let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
      label: Some("SDR histogram"),
      layout: None,
      module: &module,
      entry_point: Some("measure"),
      compilation_options: Default::default(),
      cache: None,
    });
    let buffer = |label, usage| {
      d.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: BYTES,
        usage,
        mapped_at_creation: false,
      })
    };
    let bins = buffer(
      "Color counts",
      Uses::STORAGE | Uses::COPY_SRC | Uses::COPY_DST,
    );
    let output = buffer("Color readback", Uses::MAP_READ | Uses::COPY_DST);
    if let Some(error) = pollster::block_on(errors.pop()) {
      bail!("color scopes unavailable: {error}");
    }
    Ok(Self {
      pipeline,
      bins,
      output,
    })
  }

  fn measure<T>(
    &mut self,
    gpu: &Gpu,
    frame: &Rendered,
    present: impl FnOnce(&Gpu) -> T,
  ) -> (T, Result<ColorReport>) {
    let view = frame.linear_view();
    let binding = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
      label: Some("Picture and counters"),
      layout: &self.pipeline.get_bind_group_layout(0),
      entries: &[
        wgpu::BindGroupEntry {
          binding: 0,
          resource: wgpu::BindingResource::TextureView(&view),
        },
        wgpu::BindGroupEntry {
          binding: 1,
          resource: self.bins.as_entire_binding(),
        },
      ],
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.clear_buffer(&self.bins, 0, None);
    let size = frame.size;
    {
      let mut compute = encoder.begin_compute_pass(&Default::default());
      compute.set_pipeline(&self.pipeline);
      compute.set_bind_group(0, &binding, &[]);
      compute.dispatch_workgroups(size.width.div_ceil(64), size.height.div_ceil(64), 1);
    }
    encoder.copy_buffer_to_buffer(&self.bins, 0, &self.output, 0, BYTES);
    let transfer = gpu.download(encoder, &self.output);
    let output = present(gpu);
    (
      output,
      transfer.read(|bytes| ColorReport::parse(size, bytes)),
    )
  }
}

impl Renderer {
  /// Enqueue before presentation, then collect the report once the display
  /// submission has completed. A failed meter cannot take the picture down.
  pub fn measure_during<T>(
    &mut self,
    frame: &Rendered,
    present: impl FnOnce(&Gpu) -> T,
  ) -> (T, Result<ColorReport>) {
    let meter = match &mut self.meter {
      Some(meter) => meter,
      None => match Meter::new(&self.gpu) {
        Ok(meter) => self.meter.insert(meter),
        Err(err) => return (present(&self.gpu), Err(err)),
      },
    };
    meter.measure(&self.gpu, frame, present)
  }

  pub fn measure_color(&mut self, frame: &Rendered) -> Result<ColorReport> {
    self.measure_during(frame, |_| ()).1
  }
}
