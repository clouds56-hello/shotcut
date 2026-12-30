use anyhow::{Context, Result, ensure};
use review_core::Size;
use std::{sync::mpsc, time::Duration};
use wgpu::{Texture, TextureFormat as Format, TextureUsages as Uses};

pub(crate) const LINEAR: Format = Format::Rgba16Float;
pub(crate) const SRGB: Format = Format::Rgba8UnormSrgb;

#[derive(Clone, Debug)]
pub struct Gpu {
  pub device: wgpu::Device,
  pub queue: wgpu::Queue,
  #[cfg(windows)]
  upload: std::sync::Arc<std::sync::Mutex<Option<wgpu::Buffer>>>,
}

/// Straight-alpha sRGB inputs are converted once at sampling. Internal
/// targets use premultiplied floating-point linear color throughout.
#[derive(Clone)]
pub struct Input {
  pub(crate) texture: Texture,
  pub(crate) eyes: Option<std::sync::Arc<crate::panorama::Eyes>>,
  pub(crate) chroma: Option<crate::video::Chroma>,
  pub(crate) cube: Option<review_core::CubeInfo>,
  pub(crate) straight: bool,
  pub(crate) orientation: [f32; 4],
}

impl Input {
  pub fn bytes(&self) -> u64 {
    if self.chroma.is_some() {
      return u64::from(self.texture.width()) * u64::from(self.texture.height()) * 3 / 2;
    }
    let bpp = if self.straight { 4 } else { 8 };
    u64::from(self.texture.width())
      * u64::from(self.texture.height())
      * u64::from(self.texture.depth_or_array_layers())
      * bpp
      * if self.eyes.is_some() { 2 } else { 1 }
  }

  /// An imported, single-plane opaque or straight-alpha sRGB texture.
  pub fn from_srgb(texture: Texture) -> Result<Self> {
    ensure!(
      matches!(
        texture.format(),
        Format::Rgba8UnormSrgb | Format::Bgra8UnormSrgb
      ) && texture.usage().contains(Uses::TEXTURE_BINDING)
        && texture.dimension() == wgpu::TextureDimension::D2
        && texture.depth_or_array_layers() == 1
        && texture.sample_count() == 1,
      "unsupported sampled sRGB texture"
    );
    Ok(Self {
      texture,
      eyes: None,
      chroma: None,
      cube: None,
      straight: true,
      orientation: [1., 0., 0., 1.],
    })
  }

  /// Inverse display transform around the center for rotated or mirrored originals.
  pub fn oriented(mut self, axes: [f32; 4]) -> Self {
    self.orientation = axes;
    self
  }
}

pub struct Pixels {
  pub size: Size,
  pub rgba: Vec<u8>,
}

impl Pixels {
  pub fn pixel(&self, x: u32, y: u32) -> &[u8] {
    assert!(x < self.size.width && y < self.size.height);
    let i = ((y * self.size.width + x) as usize) * 4;
    &self.rgba[i..i + 4]
  }
}

impl Gpu {
  pub(crate) fn image_shader(&self, label: &str, source: &str) -> wgpu::ShaderModule {
    self
      .device
      .create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(
          format!("{}\n{}", source, include_str!("sample.wgsl")).into(),
        ),
      })
  }

  pub(crate) fn new() -> Result<Self> {
    let instance = wgpu::Instance::default();
    let options = wgpu::RequestAdapterOptions {
      #[cfg(windows)]
      // Previews continuously upload decoder planes and return a BGRA
      // monitor to GPUI. Prefer shared memory on hybrid Windows systems.
      power_preference: wgpu::PowerPreference::from_env()
        .unwrap_or(wgpu::PowerPreference::LowPower),
      ..Default::default()
    };
    let adapter = pollster::block_on(instance.request_adapter(&options))
      .context("no available graphics adapter")?;
    let (device, queue) =
      pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;
    Ok(Self {
      device,
      queue,
      #[cfg(windows)]
      upload: Default::default(),
    })
  }

  /// Recycle one upload allocation per Windows device after the queue
  /// has consumed it. An immutable frame can remain in the preview cache
  /// long after the next decoder sample has started uploading.
  #[cfg(windows)]
  pub fn upload_bgra(&self, size: Size, pixels: &[u8]) -> Result<Input> {
    self.check_size(size)?;
    let row = size.width * 4;
    let bytes = u64::from(row) * u64::from(size.height);
    ensure!(bytes == pixels.len() as u64, "unexpected BGRA byte count");
    let texture = self.texture(
      size,
      Format::Bgra8UnormSrgb,
      Uses::COPY_DST | Uses::TEXTURE_BINDING,
    )?;
    let layout = wgpu::TexelCopyBufferLayout {
      offset: 0,
      bytes_per_row: Some(row),
      rows_per_image: None,
    };
    if !row.is_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
      || !(4 << 20..=40 << 20).contains(&bytes)
      || bytes > self.device.limits().max_buffer_size
    {
      self
        .queue
        .write_texture(texture.as_image_copy(), pixels, layout, texture.size());
      return Input::from_srgb(texture);
    }
    let slot = self.upload.lock().unwrap_or_else(|e| e.into_inner()).take();
    let buffer = slot.filter(|b| b.size() == bytes).unwrap_or_else(|| {
      self.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("decoded BGRA upload"),
        size: bytes,
        usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: true,
      })
    });
    buffer
      .slice(..)
      .get_mapped_range_mut()?
      .copy_from_slice(pixels);
    buffer.unmap();
    let mut encoder = self.device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_texture(
      wgpu::TexelCopyBufferInfo {
        buffer: &buffer,
        layout,
      },
      texture.as_image_copy(),
      texture.size(),
    );
    self.queue.submit([encoder.finish()]);
    let slot = std::sync::Arc::downgrade(&self.upload);
    let retired = buffer.clone();
    buffer
      .slice(..)
      .map_async(wgpu::MapMode::Write, move |result| {
        if result.is_ok()
          && let Some(slot) = slot.upgrade()
        {
          *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(retired);
        }
      });
    Input::from_srgb(texture)
  }

  pub fn upload(&self, size: Size, rgba: &[u8]) -> Result<Input> {
    self.check_size(size)?;
    ensure!(
      rgba.len() == size.width as usize * size.height as usize * 4,
      "unexpected RGBA byte count"
    );
    let texture = self.texture(size, SRGB, Uses::COPY_DST | Uses::TEXTURE_BINDING)?;
    self.queue.write_texture(
      texture.as_image_copy(),
      rgba,
      wgpu::TexelCopyBufferLayout {
        offset: 0,
        bytes_per_row: Some(size.width * 4),
        rows_per_image: None,
      },
      texture.size(),
    );
    Input::from_srgb(texture)
  }

  fn check_size(&self, size: Size) -> Result<()> {
    let limit = self.device.limits().max_texture_dimension_2d;
    ensure!(
      (1..=limit).contains(&size.width) && (1..=limit).contains(&size.height),
      "unsupported texture size {} by {} (maximum {limit})",
      size.width,
      size.height
    );
    Ok(())
  }

  pub(crate) fn texture(&self, size: Size, format: Format, usage: Uses) -> Result<Texture> {
    self.multisample(size, format, usage, 1)
  }

  pub(crate) fn multisample(
    &self,
    size: Size,
    format: Format,
    usage: Uses,
    samples: u32,
  ) -> Result<Texture> {
    self.check_size(size)?;
    Ok(self.device.create_texture(&wgpu::TextureDescriptor {
      label: Some("review frame"),
      size: wgpu::Extent3d {
        width: size.width,
        height: size.height,
        depth_or_array_layers: 1,
      },
      mip_level_count: 1,
      sample_count: samples,
      dimension: wgpu::TextureDimension::D2,
      format,
      usage,
      view_formats: &[],
    }))
  }

  pub(crate) fn readback(
    &self,
    mut encoder: wgpu::CommandEncoder,
    texture: &Texture,
  ) -> Result<Pixels> {
    let size = Size {
      width: texture.width(),
      height: texture.height(),
    };
    let stride = (size.width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let bytes = u64::from(size.height) * u64::from(stride);
    ensure!(
      bytes <= self.device.limits().max_buffer_size,
      "readback exceeds device limits"
    );
    let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
      label: Some("still capture"),
      size: bytes,
      usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
      mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
      texture.as_image_copy(),
      wgpu::TexelCopyBufferInfo {
        buffer: &buffer,
        layout: wgpu::TexelCopyBufferLayout {
          offset: 0,
          bytes_per_row: Some(stride),
          rows_per_image: None,
        },
      },
      texture.size(),
    );
    self.download(encoder, &buffer).read(|mapped| {
      let mut rgba = Vec::with_capacity((size.width * size.height * 4) as usize);
      for row in mapped.chunks_exact(stride as usize) {
        rgba.extend_from_slice(&row[..(size.width * 4) as usize]);
      }
      Ok(Pixels { size, rgba })
    })
  }

  pub fn download<'a>(
    &'a self,
    encoder: wgpu::CommandEncoder,
    buffer: &'a wgpu::Buffer,
  ) -> Download<'a> {
    let submission = self.queue.submit([encoder.finish()]);
    let (send, receive) = mpsc::sync_channel(1);
    buffer
      .slice(..)
      .map_async(wgpu::MapMode::Read, move |result| {
        let _ = send.send(result);
      });
    Download {
      gpu: self,
      buffer,
      submission,
      receive,
    }
  }
}

pub struct Download<'a> {
  gpu: &'a Gpu,
  buffer: &'a wgpu::Buffer,
  submission: wgpu::SubmissionIndex,
  receive: mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
}

impl Download<'_> {
  /// Another submission (such as presentation) can complete this transfer
  /// before the caller asks for the result. Do not wait on the queue twice.
  pub fn read<T>(self, unpack: impl FnOnce(&[u8]) -> Result<T>) -> Result<T> {
    match self.receive.try_recv() {
      Ok(result) => result?,
      Err(_) => {
        self.gpu.device.poll(wgpu::PollType::Wait {
          submission_index: Some(self.submission.clone()),
          timeout: Some(Duration::from_secs(15)),
        })?;
        self.receive.recv_timeout(Duration::from_secs(1))??;
      }
    }
    let mapped = self.buffer.slice(..).get_mapped_range()?;
    unpack(&mapped)
  }
}

impl Drop for Download<'_> {
  fn drop(&mut self) {
    self.buffer.unmap();
  }
}
