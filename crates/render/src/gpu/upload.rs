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
  pub direct: u32,
  pub allocate_us: u64,
  pub copy_us: u64,
  pub submit_us: u64,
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
      buffer
        .slice(..)
        .get_mapped_range_mut()?
        .copy_from_slice(pixels);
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
