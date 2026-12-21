//! The only bridge from Core Video storage to wgpu resources.
use anyhow::{Context, Result, ensure};
use objc2_core_foundation::CFRetained;
use objc2_core_video::*;
use objc2_io_surface::IOSurfaceRef;
use objc2_metal::{
  MTLDevice, MTLPixelFormat, MTLStorageMode, MTLTextureDescriptor, MTLTextureType, MTLTextureUsage,
};
use review_core::Size;
use review_render::{Gpu, Input};
use std::ptr::NonNull;
use wgpu::{TextureFormat as Format, TextureUsages as Uses, hal::api::Metal};

/// Process allocations reported by this Metal device. Driver caches and
/// other users of the same device can contribute to the reading.
pub(crate) fn device_bytes(gpu: &Gpu) -> Option<u64> {
  // SAFETY: Inspect the Metal device through wgpu's read guard. Do not
  // change it, submit work or retain the borrowed handle after returning.
  let guard = unsafe { gpu.device.as_hal::<Metal>() }?;
  Some(guard.raw_device().currentAllocatedSize() as u64)
}

/// Simultaneous process values in bytes. Their accounting overlaps.
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct Memory {
  pub resident: u64,
  pub footprint: u64,
  pub compressed: u64,
}

pub fn process_memory() -> Option<Memory> {
  let mut size = Memory::default();
  // SAFETY: The helper writes three distinct u64s owned by this call.
  // It does not retain any pointers.
  let ok = unsafe {
    rv_memory(
      &mut size.resident,
      &mut size.footprint,
      &mut size.compressed,
    )
  };
  (ok != 0).then_some(size)
}

unsafe extern "C" {
  fn rv_memory(resident: *mut u64, footprint: *mut u64, compressed: *mut u64) -> i32;
  fn rv_buffer_create(width: u32, height: u32, format: u32) -> *mut CVPixelBuffer;
  fn rv_preview_pool(width: u32, height: u32) -> *mut CVPixelBufferPool;
  fn rv_preview_buffer(pool: &CVPixelBufferPool) -> *mut CVPixelBuffer;
}

pub(crate) const BGRA: u32 = kCVPixelFormatType_32BGRA;
const VIDEO_RANGE: u32 = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange;
pub(crate) const NV12: u32 = kCVPixelFormatType_420YpCbCr8BiPlanarFullRange;

/// Storage for one monitor pane on its render worker. A submitted picture
/// can outlive its pool, including across a resize or leaving comparison.
#[derive(Default)]
pub struct MonitorTarget {
  size: Option<Size>,
  pool: Option<CFRetained<CVPixelBufferPool>>,
}

impl MonitorTarget {
  fn acquire(&mut self, size: Size) -> Option<Buffer> {
    if self.size != Some(size) {
      self.size = Some(size);
      // SAFETY: The helper accepts validated dimensions and returns
      // a new pool at +1 or null. The worker owns that retain.
      self.pool = unsafe {
        NonNull::new(rv_preview_pool(size.width, size.height)).map(|ptr| CFRetained::from_raw(ptr))
      };
    }
    let pool = self.pool.as_deref()?;
    // SAFETY: The pool is live for this call. The result is a new
    // retain on an available buffer or null if both are still busy.
    unsafe { NonNull::new(rv_preview_buffer(pool)).map(|ptr| Buffer(CFRetained::from_raw(ptr))) }
  }
}

#[derive(Clone)]
pub(crate) struct Buffer(pub(crate) CFRetained<CVPixelBuffer>);

// SAFETY: This wrapper owns one Core Video retain. No base address is ever
// exposed. Decoder outputs are immutable. A new output has one producer,
// and consumers only receive it after the GPU finishes all writes. The
// texture's lifetime guard can release a retain from any thread.
unsafe impl Send for Buffer {}
unsafe impl Sync for Buffer {}

impl Buffer {
  fn validate(size: Size, format: u32) -> Result<()> {
    ensure!(size.width > 0 && size.height > 0, "empty pixel buffer");
    if format == NV12 {
      ensure!(
        size.width.is_multiple_of(2) && size.height.is_multiple_of(2),
        "a 4:2:0 surface requires even dimensions"
      );
    }
    Ok(())
  }

  pub(crate) fn monitor(size: Size, target: &mut MonitorTarget) -> Result<(Self, bool)> {
    Self::validate(size, NV12)?;
    if let Some(buffer) = target.acquire(size) {
      return Ok((buffer, true));
    }
    // A retained texture or a queued picture may still need either
    // surface. Keep drawing without waiting or enlarging the pool.
    Ok((Self::allocate(size, NV12)?, false))
  }

  pub(crate) fn create(size: Size, format: u32) -> Result<Self> {
    Self::validate(size, format)?;
    Self::allocate(size, format)
  }

  fn allocate(size: Size, format: u32) -> Result<Self> {
    // SAFETY: The helper accepts scalar dimensions and returns an owned
    // pixel buffer or null. Core Video also validates format and size.
    let ptr = unsafe { rv_buffer_create(size.width, size.height, format) };
    let ptr = NonNull::new(ptr).context("could not create a Core Video surface")?;
    Ok(Self(unsafe { CFRetained::from_raw(ptr) }))
  }

  pub(crate) fn bytes(&self) -> u64 {
    CVPixelBufferGetDataSize(&self.0) as u64
  }

  pub(crate) fn sampled_video(&self, gpu: &Gpu, matrix: u32) -> Result<Input> {
    use review_render::VideoMatrix;
    let format = CVPixelBufferGetPixelFormatType(&self.0);
    if format == BGRA {
      return self.sampled(gpu);
    }
    ensure!(
      matches!(format, NV12 | VIDEO_RANGE) && CVPixelBufferGetPlaneCount(&self.0) == 2,
      "invalid video planes"
    );
    let matrix = match matrix {
      709 => VideoMatrix::Bt709,
      601 => VideoMatrix::Bt601,
      _ => anyhow::bail!("unknown video matrix"),
    };
    Input::from_nv12(
      self.texture(gpu, 0, false)?,
      self.texture(gpu, 1, false)?,
      matrix,
      format == NV12,
    )
  }

  pub(crate) fn sampled(&self, gpu: &Gpu) -> Result<Input> {
    Input::from_srgb(self.texture(gpu, 0, false)?)
  }

  pub(crate) fn target(&self, gpu: &Gpu, plane: usize) -> Result<wgpu::Texture> {
    self.texture(gpu, plane, true)
  }

  fn texture(&self, gpu: &Gpu, plane: usize, output: bool) -> Result<wgpu::Texture> {
    let surface: CFRetained<IOSurfaceRef> =
      CVPixelBufferGetIOSurface(Some(&self.0)).context("expected IOSurface-backed media")?;
    let (metal, format, width, height) = match (CVPixelBufferGetPixelFormatType(&self.0), plane) {
      (BGRA, 0) => (
        MTLPixelFormat::BGRA8Unorm_sRGB,
        Format::Bgra8UnormSrgb,
        CVPixelBufferGetWidth(&self.0),
        CVPixelBufferGetHeight(&self.0),
      ),
      (NV12 | VIDEO_RANGE, 0 | 1) => {
        let (metal, format) = if plane == 0 {
          (MTLPixelFormat::R8Unorm, Format::R8Unorm)
        } else {
          (MTLPixelFormat::RG8Unorm, Format::Rg8Unorm)
        };
        (
          metal,
          format,
          CVPixelBufferGetWidthOfPlane(&self.0, plane),
          CVPixelBufferGetHeightOfPlane(&self.0, plane),
        )
      }
      _ => anyhow::bail!("unsupported pixel buffer format or plane"),
    };
    let limit = gpu.device.limits().max_texture_dimension_2d as usize;
    ensure!(
      (1..=limit).contains(&width) && (1..=limit).contains(&height),
      "surface exceeds texture limits"
    );
    let (usage, mtl_usage, state) = if output {
      (
        Uses::RENDER_ATTACHMENT,
        MTLTextureUsage::RenderTarget,
        wgpu::TextureUses::UNINITIALIZED,
      )
    } else {
      (
        Uses::TEXTURE_BINDING,
        MTLTextureUsage::ShaderRead,
        wgpu::TextureUses::RESOURCE,
      )
    };
    let raw = objc2::rc::autoreleasepool(|_| {
      // SAFETY: The descriptor describes exactly the selected plane. The
      // borrowed Metal device remains owned by wgpu throughout this scope.
      let desc = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
          metal, width, height, false,
        )
      };
      desc.setStorageMode(MTLStorageMode::Shared);
      desc.setUsage(mtl_usage);
      let device =
        unsafe { gpu.device.as_hal::<Metal>() }.context("the media bridge needs a Metal device")?;
      device
        .raw_device()
        .newTextureWithDescriptor_iosurface_plane(&desc, &surface, plane)
        .context("Metal could not bind this IOSurface plane")
    })?;
    let size = wgpu::Extent3d {
      width: width as u32,
      height: height as u32,
      depth_or_array_layers: 1,
    };
    let desc = wgpu::TextureDescriptor {
      label: Some("Core Video plane"),
      size,
      mip_level_count: 1,
      sample_count: 1,
      dimension: wgpu::TextureDimension::D2,
      format,
      usage,
      view_formats: &[],
    };
    let guard = self.clone();
    // SAFETY: Same device, backing storage, pixel format, extent, usage,
    // sample count and single mip. Decoder samples are initialized. New
    // outputs are discarded and cleared by their first render pass. Keep
    // the buffer out of Core Video's free pool until wgpu drops the texture.
    Ok(unsafe {
      let texture = wgpu::hal::metal::Device::texture_from_raw(
        raw,
        format,
        MTLTextureType::Type2D,
        1,
        1,
        size.into(),
        Some(Box::new(move || drop(guard))),
      );
      gpu
        .device
        .create_texture_from_hal::<Metal>(texture, &desc, state)
    })
  }
}

#[derive(Clone)]
pub struct PreviewSurface(pub(crate) Buffer);

impl PreviewSurface {
  pub fn buffer(&self) -> CFRetained<CVPixelBuffer> {
    self.0.0.clone()
  }
}
