//! Decoder samples stay immutable until the queue has copied their planes.
//! A pane retains only the current output size and one staging allocation.
use crate::native::Handle;
use anyhow::{Result, ensure};
use review_core::Size;
use review_render::{Gpu, Input, VideoMatrix};
use std::ffi::c_void;
use wgpu::{TextureFormat as Format, TextureUsages as Uses};

pub(crate) fn device_bytes(gpu: &Gpu) -> Option<u64> {
  // Only requested by measurement sessions. Sum live allocations on
  // this wgpu device, excluding the GPUI atlas and idle heap capacity.
  gpu
    .device
    .generate_allocator_report()
    .map(|report| report.total_allocated_bytes)
}

pub(crate) const BGRA: u32 = 0;
pub(crate) const NV12: u32 = 1;
const VIDEO_RANGE: u32 = 2;

#[derive(Default)]
pub struct MonitorTarget {
  pub(crate) storage: Option<Storage>,
}

pub(crate) struct Storage {
  pub target: wgpu::Texture,
  pub staging: wgpu::Buffer,
  pub stride: u32,
}

impl MonitorTarget {
  pub(crate) fn acquire(&mut self, gpu: &Gpu, size: Size) -> Result<&Storage> {
    let stride = (size.width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let bytes = u64::from(stride) * u64::from(size.height);
    ensure!(
      bytes > 0 && bytes <= gpu.device.limits().max_buffer_size,
      "monitor exceeds device limits"
    );
    if self
      .storage
      .as_ref()
      .is_none_or(|s| s.target.width() != size.width || s.target.height() != size.height)
    {
      let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("BGRA monitor"),
        size: wgpu::Extent3d {
          width: size.width,
          height: size.height,
          depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: Format::Bgra8Unorm,
        usage: Uses::RENDER_ATTACHMENT | Uses::COPY_SRC,
        view_formats: &[],
      });
      let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("monitor transfer"),
        size: bytes,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
      });
      self.storage = Some(Storage {
        target,
        staging,
        stride,
      });
    }
    Ok(self.storage.as_ref().unwrap())
  }
}

pub(crate) struct Buffer(pub Vec<u8>);

/// GPUI consumes BGRA in an image frame. Move the packed allocation
/// directly into that frame on the render worker.
pub struct PreviewSurface(pub image::RgbaImage);

pub(crate) struct DecodedBuffer(pub Handle);

#[derive(Default)]
#[repr(C)]
struct Planes {
  width: u32,
  height: u32,
  format: u32,
  data: *const u8,
  bytes: usize,
}

unsafe extern "C" {
  fn rv_planes(sample: *mut c_void, out: *mut Planes);
}

impl DecodedBuffer {
  fn planes(&self) -> Planes {
    let mut planes = Planes::default();
    // SAFETY: This handle owns a decoded frame. Its packed allocation
    // remains immutable and alive for the lifetime of the borrow.
    unsafe { rv_planes(self.0.0.as_ptr(), &mut planes) };
    planes
  }

  pub fn bytes(&self) -> u64 {
    self.planes().bytes as u64
  }

  pub fn sampled_video(&self, gpu: &Gpu, matrix: u32) -> Result<Input> {
    let Planes {
      width,
      height,
      format,
      data,
      bytes,
    } = self.planes();
    let limit = gpu.device.limits().max_texture_dimension_2d;
    ensure!(
      !data.is_null() && (1..=limit).contains(&width) && (1..=limit).contains(&height),
      "video surface exceeds texture limits"
    );
    let count = width as usize * height as usize;
    ensure!(bytes <= count * 4, "invalid decoder allocation");
    // SAFETY: rv_planes reports the exact size of the owned contiguous
    // array. write_texture copies all bytes before the frame can drop.
    let pixels = unsafe { std::slice::from_raw_parts(data, bytes) };
    let upload = |format, width, height, stride, data: &[u8]| {
      let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("decoded video"),
        size: wgpu::Extent3d {
          width,
          height,
          depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: Uses::TEXTURE_BINDING | Uses::COPY_DST,
        view_formats: &[],
      });
      gpu.queue.write_texture(
        texture.as_image_copy(),
        data,
        wgpu::TexelCopyBufferLayout {
          offset: 0,
          bytes_per_row: Some(stride),
          rows_per_image: None,
        },
        texture.size(),
      );
      texture
    };
    if format == BGRA {
      return gpu.upload_bgra(Size { width, height }, pixels);
    }
    ensure!(
      matches!(format, NV12 | VIDEO_RANGE)
        && bytes == count * 3 / 2
        && width.is_multiple_of(2)
        && height.is_multiple_of(2),
      "invalid video planes"
    );
    let matrix = match matrix {
      709 => VideoMatrix::Bt709,
      601 => VideoMatrix::Bt601,
      _ => anyhow::bail!("unknown video matrix"),
    };
    let (luma, chroma) = pixels.split_at(count);
    Input::from_nv12(
      upload(Format::R8Unorm, width, height, width, luma),
      upload(Format::Rg8Unorm, width / 2, height / 2, width, chroma),
      matrix,
      format == NV12,
    )
  }
}
