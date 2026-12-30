//! GPUI's D3D11 atlas and wgpu have independent devices. Transfer one
//! packed BGRA picture after the last pass, never intermediate layers.
use super::*;
use anyhow::Context as _;

pub(super) struct Transfer {
  picture: wgpu::RenderPipeline,
  checker: wgpu::RenderPipeline,
  warnings: wgpu::RenderPipeline,
  auxiliary: Mutex<MonitorTarget>,
}

impl Transfer {
  pub(super) fn new(pipeline: impl Fn(Format, &'static str) -> wgpu::RenderPipeline) -> Self {
    Self {
      picture: pipeline(Format::Bgra8Unorm, "picture_bgra"),
      checker: pipeline(Format::Bgra8Unorm, "checked_bgra"),
      warnings: pipeline(Format::Bgra8Unorm, "warnings_bgra"),
      auxiliary: Mutex::default(),
    }
  }
}

impl Display {
  pub fn present(
    &self,
    gpu: &Gpu,
    frame: &Rendered,
    style: MonitorStyle,
    target: Option<&mut MonitorTarget>,
  ) -> Result<PreviewSurface> {
    let pixels = self.convert(gpu, frame, style, target)?;
    let image = image::RgbaImage::from_raw(frame.size.width, frame.size.height, pixels.0)
      .context("invalid monitor byte count")?;
    Ok(PreviewSurface(image))
  }

  pub(crate) fn movie(&self, gpu: &Gpu, frame: &Rendered) -> Result<Buffer> {
    self.convert(gpu, frame, MonitorStyle::Picture, None)
  }

  fn convert(
    &self,
    gpu: &Gpu,
    frame: &Rendered,
    style: MonitorStyle,
    target: Option<&mut MonitorTarget>,
  ) -> Result<Buffer> {
    let pipeline = match style {
      MonitorStyle::Picture => &self.transfer.picture,
      MonitorStyle::Transparency => &self.transfer.checker,
      MonitorStyle::Warnings => &self.transfer.warnings,
    };
    let start = self.measuring.as_ref().map(|_| Instant::now());
    let mut auxiliary;
    let pool = match target {
      Some(t) => t,
      None => {
        auxiliary = self
          .transfer
          .auxiliary
          .lock()
          .unwrap_or_else(|e| e.into_inner());
        &mut auxiliary
      }
    };
    let storage = pool.acquire(gpu, frame.size)?;
    let acquired = start.map(|start| start.elapsed());
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
      label: None,
      layout: &pipeline.get_bind_group_layout(0),
      entries: &[wgpu::BindGroupEntry {
        binding: 0,
        resource: wgpu::BindingResource::TextureView(&frame.linear_view()),
      }],
    });
    {
      let view = storage.target.create_view(&Default::default());
      let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("monitor transfer"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
          view: &view,
          depth_slice: None,
          resolve_target: None,
          ops: wgpu::Operations {
            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            store: wgpu::StoreOp::Store,
          },
        })],
        ..Default::default()
      });
      pass.set_pipeline(pipeline);
      pass.set_bind_group(0, &group, &[]);
      pass.draw(0..3, 0..1);
    }
    encoder.copy_texture_to_buffer(
      storage.target.as_image_copy(),
      wgpu::TexelCopyBufferInfo {
        buffer: &storage.staging,
        layout: wgpu::TexelCopyBufferLayout {
          offset: 0,
          bytes_per_row: Some(storage.stride),
          rows_per_image: None,
        },
      },
      storage.target.size(),
    );
    let transfer = gpu.download(encoder, &storage.staging);
    let submitted = start.map(|_| Instant::now());
    let buffer = transfer.read(|data| {
      let width = frame.size.width as usize * 4;
      let stride = storage.stride as usize;
      if width == stride {
        return Ok(Buffer(data.to_vec()));
      }
      let mut packed = Vec::with_capacity(width * frame.size.height as usize);
      for row in data.chunks_exact(stride) {
        packed.extend_from_slice(&row[..width]);
      }
      Ok(Buffer(packed))
    })?;
    if let (Some(start), Some(acquired), Some(submitted), Some(record)) =
      (start, acquired, submitted, &self.measuring)
      && let Ok(mut cost) = record.lock()
    {
      cost.surfaces += 1;
      cost.pooled_surfaces += 1;
      cost.acquire_us += acquired.as_micros() as u64;
      cost.submit_us += submitted.duration_since(start).as_micros() as u64;
      cost.wait_us += submitted.elapsed().as_micros() as u64;
    }
    Ok(buffer)
  }
}
