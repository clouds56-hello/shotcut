use crate::surface::{BGRA, Buffer, NV12, PreviewSurface};
use anyhow::{Result, bail};
use review_render::{Gpu, Rendered};
use std::{
  sync::Mutex,
  time::{Duration, Instant},
};
use wgpu::TextureFormat as Format;

/// Worker wall time producing completed monitor surfaces for one request.
/// The final wait can include composition and earlier work on the queue.
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct PresentationCost {
  pub surfaces: u32,
  pub submit_us: u64,
  pub wait_us: u64,
}

/// Convert a finished linear picture to an IOSurface-backed video frame.
/// Keep the device and conversion on the render worker.
pub struct Display {
  measuring: Option<Mutex<PresentationCost>>,
  luma: wgpu::RenderPipeline,
  warning_luma: wgpu::RenderPipeline,
  warning_chroma: wgpu::RenderPipeline,
  chroma: wgpu::RenderPipeline,
  movie: wgpu::RenderPipeline,
  inspected_luma: wgpu::RenderPipeline,
  inspected_chroma: wgpu::RenderPipeline,
}

impl Display {
  pub fn new(gpu: &Gpu) -> Result<Self> {
    let device = &gpu.device;
    let errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let shader = device.create_shader_module(wgpu::include_wgsl!("display.wgsl"));
    let pipeline = |format, name| {
      device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(name),
        layout: None,
        vertex: wgpu::VertexState {
          module: &shader,
          entry_point: Some("fullscreen"),
          compilation_options: Default::default(),
          buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
          module: &shader,
          entry_point: Some(name),
          compilation_options: Default::default(),
          targets: &[Some(wgpu::ColorTargetState {
            format,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
          })],
        }),
        multiview_mask: None,
        cache: None,
      })
    };
    let result = Self {
      measuring: None,
      luma: pipeline(Format::R8Unorm, "luma"),
      warning_luma: pipeline(Format::R8Unorm, "warning_luma"),
      warning_chroma: pipeline(Format::Rg8Unorm, "warning_chroma"),
      chroma: pipeline(Format::Rg8Unorm, "chroma"),
      inspected_luma: pipeline(Format::R8Unorm, "inspected_luma"),
      inspected_chroma: pipeline(Format::Rg8Unorm, "inspected_chroma"),
      movie: pipeline(Format::Bgra8UnormSrgb, "movie"),
    };
    if let Some(error) = pollster::block_on(errors.pop()) {
      bail!("{error}")
    }
    Ok(result)
  }

  pub(crate) fn measure(&mut self) {
    self.measuring = Some(Mutex::default());
  }

  pub(crate) fn finish_measurement(&mut self) -> Option<PresentationCost> {
    self.measuring.take()?.into_inner().ok()
  }

  pub fn preview(&self, gpu: &Gpu, frame: &Rendered) -> Result<PreviewSurface> {
    Ok(PreviewSurface(self.convert(
      gpu,
      frame,
      NV12,
      &[&self.luma, &self.chroma],
    )?))
  }

  /// Paint over-range and under-range areas on the monitor surface only.
  pub fn warnings(&self, gpu: &Gpu, frame: &Rendered) -> Result<PreviewSurface> {
    Ok(PreviewSurface(self.convert(
      gpu,
      frame,
      NV12,
      &[&self.warning_luma, &self.warning_chroma],
    )?))
  }

  /// Make transparency apparent in an asset preview. This backing is
  /// outside the render graph and cannot affect a shot or an export.
  pub fn inspect(&self, gpu: &Gpu, frame: &Rendered) -> Result<PreviewSurface> {
    Ok(PreviewSurface(self.convert(
      gpu,
      frame,
      NV12,
      &[&self.inspected_luma, &self.inspected_chroma],
    )?))
  }

  pub(crate) fn movie(&self, gpu: &Gpu, frame: &Rendered) -> Result<Buffer> {
    self.convert(gpu, frame, BGRA, &[&self.movie])
  }

  fn convert(
    &self,
    gpu: &Gpu,
    frame: &Rendered,
    format: u32,
    passes: &[&wgpu::RenderPipeline],
  ) -> Result<Buffer> {
    let start = self.measuring.as_ref().map(|_| Instant::now());
    let buffer = Buffer::create(frame.size, format)?;
    let source = frame.linear_view();
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    for (plane, pipeline) in passes.iter().enumerate() {
      let target = buffer.target(gpu, plane)?;
      let view = target.create_view(&Default::default());
      let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
          binding: 0,
          resource: wgpu::BindingResource::TextureView(&source),
        }],
      });
      let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("presentation"),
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
    let submission = gpu.queue.submit([encoder.finish()]);
    let submitted = start.map(|_| Instant::now());
    // A different Metal queue consumes the result. Wait for this submission
    // on the worker before handing over a buffer, with no pixel readback.
    gpu.device.poll(wgpu::PollType::Wait {
      submission_index: Some(submission),
      timeout: Some(Duration::from_secs(10)),
    })?;
    if let (Some(start), Some(submitted), Some(record)) = (start, submitted, &self.measuring) {
      let end = Instant::now();
      if let Ok(mut cost) = record.lock() {
        cost.surfaces += 1;
        cost.submit_us += submitted.duration_since(start).as_micros() as u64;
        cost.wait_us += end.duration_since(submitted).as_micros() as u64;
      }
    }
    Ok(buffer)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use objc2_core_video::*;
  use review_core::{Camera, Content, Picture, Sample, Size, Time};
  use review_render::Renderer;

  fn bytes(buffer: &Buffer, plane: usize, count: usize) -> Vec<u8> {
    let flags = CVPixelBufferLockFlags::ReadOnly;
    // SAFETY: Test-only readback of the first pixel of a completed surface.
    // The CPU lock stays held for the bounded slice copy.
    unsafe {
      assert_eq!(CVPixelBufferLockBaseAddress(&buffer.0, flags), 0);
      let data = if CVPixelBufferIsPlanar(&buffer.0) {
        CVPixelBufferGetBaseAddressOfPlane(&buffer.0, plane)
      } else {
        CVPixelBufferGetBaseAddress(&buffer.0)
      };
      assert!(!data.is_null());
      let bytes = std::slice::from_raw_parts(data.cast::<u8>(), count).to_vec();
      assert_eq!(CVPixelBufferUnlockBaseAddress(&buffer.0, flags), 0);
      bytes
    }
  }

  #[test]
  fn rendered_surface_is_visible_to_core_video_and_reusable_as_input() -> Result<()> {
    let mut renderer = Renderer::new()?;
    let display = Display::new(renderer.gpu())?;
    let size = Size {
      width: 64,
      height: 32,
    };
    let picture = Picture {
      shot: "first".parse().unwrap(),
      target: None,
      at: Time::ZERO,
      size,
      camera: Camera::default(),
      post: vec![],
      content: Content::Media {
        size,
        input: Sample {
          media: "art".parse().unwrap(),
          clip: None,
          at: Time::ZERO,
        },
      },
    };
    let rgb = [16u8, 112, 212, 255];
    let output = renderer.render(&picture, size, &mut |gpu, _| {
      gpu.upload(size, &rgb.repeat(64 * 32))
    })?;
    let monitor = display.preview(renderer.gpu(), &output)?;
    let movie = display.movie(renderer.gpu(), &output)?;
    let y = bytes(&monitor.0, 0, 1)[0] as f64;
    let uv = bytes(&monitor.0, 1, 2);
    let cb = f64::from(uv[0]) - 127.5;
    let cr = f64::from(uv[1]) - 127.5;
    let decoded = [
      y + 1.402 * cr,
      y - 0.3441 * cb - 0.7141 * cr,
      y + 1.772 * cb,
    ];
    for (value, expected) in decoded.into_iter().zip(rgb) {
      assert!((value - f64::from(expected)).abs() <= 2.0, "{decoded:?}");
    }
    assert_eq!(bytes(&movie, 0, 4), [212, 112, 16, 255]);
    let new = renderer.render(&picture, size, &mut |gpu, _| movie.sampled(gpu))?;
    drop(movie);
    assert_eq!(renderer.capture(&new)?.pixel(0, 0), rgb);
    let transparent = renderer.render(&picture, size, &mut |gpu, _| {
      gpu.upload(size, &[0u8; 64 * 32 * 4])
    })?;
    let raw = display.preview(renderer.gpu(), &transparent)?;
    let checked = display.inspect(renderer.gpu(), &transparent)?;
    let levels = bytes(&checked.0, 0, 16);
    assert!(levels[0] > 50 && levels[8] > levels[0]);
    assert_eq!(bytes(&raw.0, 0, 16), [0; 16]);
    assert_eq!(renderer.capture(&transparent)?.pixel(0, 0), [0; 4]);
    let clean = display.warnings(renderer.gpu(), &output)?;
    assert_eq!(bytes(&clean.0, 0, 64), bytes(&monitor.0, 0, 64));

    for (color, offset, clip) in [
      ([255, 255, 255, 255], [0.5; 3], 255),
      ([0, 0, 0, 255], [-0.1; 3], 0),
    ] {
      let mut treated = picture.clone();
      treated.post.push(review_core::Effect::Grade {
        id: "limits".parse().unwrap(),
        grade: Box::new(review_core::Grade {
          offset,
          ..Default::default()
        }),
      });
      let frame = renderer.render(&treated, size, &mut |gpu, _| {
        gpu.upload(size, &color.repeat(64 * 32))
      })?;
      let baseline = renderer.measure_color(&frame)?;
      let (screen, scope) = renderer.measure_during(&frame, |gpu| display.warnings(gpu, &frame));
      let marked = bytes(&screen?.0, 0, 15);
      assert_ne!(marked[0], clip);
      assert_eq!(marked[7], clip);
      assert_eq!(marked[14], marked[0]);
      assert_eq!(baseline, scope?);
      assert_eq!(
        bytes(&display.preview(renderer.gpu(), &frame)?.0, 0, 15),
        [clip; 15]
      );
      let movie = display.movie(renderer.gpu(), &frame)?;
      assert_eq!(bytes(&movie, 0, 4), [clip, clip, clip, 255]);
    }
    Ok(())
  }
}
