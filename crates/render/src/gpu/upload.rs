//! Windows decoder uploads. Textures belong to one immutable frame.
//! Only the short-lived transfer buffer can be reused by a later picture.
use super::*;
use crate::VideoMatrix;
use std::time::Instant;

#[derive(Clone, Copy)]
pub enum DecoderFormat {
  Bgra,
  Nv12 {
    matrix: VideoMatrix,
    full_range: bool,
  },
}

#[derive(Default, Clone, Copy, Debug, serde::Serialize)]
pub struct UploadCost {
  pub staged: u32,
  pub reused: u32,
  pub parallel: u32,
  pub direct: u32,
  pub allocate_us: u64,
  pub copy_us: u64,
  pub submit_us: u64,
}

// Some host-visible mappings sustain much less bandwidth from one CPU
// core. Share at most three helpers across all viewers on this process.
// The caller fills the fourth span and joins before unmapping.
fn helpers(bytes: u64) -> Option<&'static rayon::ThreadPool> {
  use std::sync::OnceLock;
  static POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
  if bytes < 16 << 20 {
    return None;
  }
  POOL
    .get_or_init(|| {
      if std::thread::available_parallelism().ok()?.get() < 8 {
        return None;
      }
      rayon::ThreadPoolBuilder::new()
        .num_threads(3)
        .thread_name(|i| format!("video upload {i}"))
        .build()
        .ok()
    })
    .as_ref()
}

fn copy_parallel(pool: &rayon::ThreadPool, buffer: &wgpu::Buffer, pixels: &[u8]) -> Result<()> {
  let span = pixels
    .len()
    .div_ceil(4)
    .next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize);
  pool.in_place_scope(|scope| {
    for (i, data) in pixels.chunks(span).enumerate().rev() {
      let offset = (i * span) as u64;
      let mut view = buffer
        .slice(offset..offset + data.len() as u64)
        .get_mapped_range_mut()?;
      if i == 0 {
        view.copy_from_slice(data);
      } else {
        scope.spawn(move |_| view.copy_from_slice(data));
      }
    }
    Ok(())
  })
}

impl Gpu {
  pub fn upload_bgra(&self, size: Size, pixels: &[u8]) -> Result<Input> {
    self.upload_video(size, pixels, DecoderFormat::Bgra, None)
  }

  pub fn upload_video(
    &self,
    size: Size,
    pixels: &[u8],
    format: DecoderFormat,
    mut cost: Option<&mut UploadCost>,
  ) -> Result<Input> {
    let start = cost.as_ref().map(|_| Instant::now());
    self.check_size(size)?;
    let Size { width, height } = size;
    let count = u64::from(width) * u64::from(height);
    let usage = Uses::COPY_DST | Uses::TEXTURE_BINDING;
    let (row, texture, chroma) = match format {
      DecoderFormat::Bgra => {
        ensure!(
          count * 4 == pixels.len() as u64,
          "unexpected BGRA byte count"
        );
        (
          width * 4,
          self.texture(size, Format::Bgra8UnormSrgb, usage)?,
          None,
        )
      }
      DecoderFormat::Nv12 { matrix, full_range } => {
        ensure!(
          width.is_multiple_of(2)
            && height.is_multiple_of(2)
            && count * 3 / 2 == pixels.len() as u64,
          "invalid video planes"
        );
        let half = Size {
          width: width / 2,
          height: height / 2,
        };
        let uv = self.texture(half, Format::Rg8Unorm, usage)?;
        (
          width,
          self.texture(size, Format::R8Unorm, usage)?,
          Some((uv, matrix, full_range)),
        )
      }
    };
    // NV12 has the same row byte count in both planes. The interleaved
    // UV rows follow the full luma plane in the decoder allocation.
    let planes = std::iter::once((&texture, 0)).chain(chroma.iter().map(|(uv, _, _)| (uv, count)));
    let layout = |offset| wgpu::TexelCopyBufferLayout {
      offset,
      bytes_per_row: Some(row),
      rows_per_image: None,
    };
    let bytes = pixels.len() as u64;
    if !row.is_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
      || !(4 << 20..=40 << 20).contains(&bytes)
      || bytes > self.device.limits().max_buffer_size
    {
      let copy = start.map(|_| Instant::now());
      for (plane, offset) in planes {
        self.queue.write_texture(
          plane.as_image_copy(),
          &pixels[offset as usize..][..row as usize * plane.height() as usize],
          layout(0),
          plane.size(),
        );
      }
      if let (Some(cost), Some(start), Some(copy)) = (cost, start, copy) {
        cost.direct += 1;
        cost.allocate_us += (copy - start).as_micros() as u64;
        cost.copy_us += copy.elapsed().as_micros() as u64;
      }
    } else {
      let slot = self.upload.lock().unwrap_or_else(|e| e.into_inner()).take();
      let ready = slot.filter(|b| b.size() == bytes);
      if let Some(cost) = &mut cost {
        cost.staged += 1;
        cost.reused += u32::from(ready.is_some());
      }
      let buffer = ready.unwrap_or_else(|| {
        self.device.create_buffer(&wgpu::BufferDescriptor {
          label: Some("decoder upload"),
          size: bytes,
          usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
          mapped_at_creation: true,
        })
      });
      let copy = start.map(|_| Instant::now());
      if let Some(pool) = helpers(bytes) {
        copy_parallel(pool, &buffer, pixels)?;
        if let Some(cost) = &mut cost {
          cost.parallel += 1;
        }
      } else {
        buffer
          .slice(..)
          .get_mapped_range_mut()?
          .copy_from_slice(pixels);
      }
      let submit = start.map(|_| Instant::now());
      buffer.unmap();
      let mut encoder = self.device.create_command_encoder(&Default::default());
      for (plane, offset) in planes {
        encoder.copy_buffer_to_texture(
          wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: layout(offset),
          },
          plane.as_image_copy(),
          plane.size(),
        );
      }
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
      if let (Some(cost), Some(start), Some(copy), Some(submit)) = (cost, start, copy, submit) {
        cost.allocate_us += (copy - start).as_micros() as u64;
        cost.copy_us += (submit - copy).as_micros() as u64;
        cost.submit_us += submit.elapsed().as_micros() as u64;
      }
    }
    match chroma {
      Some((uv, matrix, full_range)) => Input::from_nv12(texture, uv, matrix, full_range),
      None => Input::from_srgb(texture),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_split_transfer_copies_each_byte_including_the_uneven_last_range() -> Result<()> {
    let gpu = Gpu::new()?;
    let size = (16 << 20) + 256;
    let src = gpu.device.create_buffer(&wgpu::BufferDescriptor {
      label: None,
      size,
      usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
      mapped_at_creation: true,
    });
    let dst = gpu.device.create_buffer(&wgpu::BufferDescriptor {
      label: None,
      size,
      usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
      mapped_at_creation: false,
    });
    let data: Vec<_> = (0..size).map(|i| (i % 251) as u8).collect();
    let pool = rayon::ThreadPoolBuilder::new().num_threads(3).build()?;
    copy_parallel(&pool, &src, &data)?;
    src.unmap();
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(&src, 0, &dst, 0, size);
    assert!(
      gpu
        .download(encoder, &dst)
        .read(|bytes| Ok(bytes == data))?
    );
    Ok(())
  }
}
