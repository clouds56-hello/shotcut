//! Per-picture layer IDs for the observer. Retain the integer target with
//! the exact displayed guides. A click transfers one texel off the UI thread.
use super::{GuideLayer, Guides, Point};
use crate::Gpu;
use anyhow::Result;
use review_core::Size;
use std::sync::Arc;
use wgpu::{Texture, TextureFormat, TextureUsages as Uses};

pub(crate) const FORMAT: TextureFormat = TextureFormat::R32Uint;

#[derive(Debug, Clone)]
pub(crate) struct LayerMap {
  image: Arc<Texture>,
  gpu: Gpu,
}

/// A held frame keeps exclusive ownership of the contents, including
/// through a click that completes after the next picture is presented.
#[derive(Default)]
pub(crate) struct LayerTargets(Vec<Arc<Texture>>);

pub(crate) struct LayerTarget {
  pub view: wgpu::TextureView,
  load: wgpu::LoadOp<wgpu::Color>,
}

impl LayerTarget {
  pub fn attachment(&self) -> wgpu::RenderPassColorAttachment<'_> {
    wgpu::RenderPassColorAttachment {
      view: &self.view,
      depth_slice: None,
      resolve_target: None,
      ops: wgpu::Operations {
        load: self.load,
        store: wgpu::StoreOp::Store,
      },
    }
  }
}

impl LayerTargets {
  pub fn begin(&mut self, gpu: &Gpu, size: Size, guides: &mut Guides) -> Result<LayerTarget> {
    if let Some(map) = &guides.picks {
      return Ok(LayerTarget {
        view: map.image.create_view(&Default::default()),
        load: wgpu::LoadOp::Load,
      });
    }
    self
      .0
      .retain(|t| t.width() == size.width && t.height() == size.height);
    let image = if let Some(free) = self.0.iter().find(|tex| Arc::strong_count(tex) == 1) {
      free.clone()
    } else {
      let image = Arc::new(gpu.texture(size, FORMAT, Uses::RENDER_ATTACHMENT | Uses::COPY_SRC)?);
      // Skip caching surplus playback buffers. Their lifetime ends with
      // the last displayed reference. Retain at most 32 MiB for reuse.
      if self.0.len() < 4
        && (1 + self.0.len() as u64) * u64::from(size.width) * u64::from(size.height) * 4
          <= 32 * 1024 * 1024
      {
        self.0.push(image.clone())
      }
      image
    };
    let view = image.create_view(&Default::default());
    guides.picks = Some(LayerMap {
      image,
      gpu: gpu.clone(),
    });
    Ok(LayerTarget {
      view,
      load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
    })
  }
}

/// The frontmost covered layer and the center of its exact sampled pixel.
pub struct LayerHit<'a> {
  pub layer: &'a GuideLayer,
  at: Point,
}

impl LayerHit<'_> {
  /// Location on the original picture, before panel motion and mesh pose.
  /// A solid, a group or an ambiguous fold has no single panel coordinate.
  pub fn material_uv(&self) -> Option<[f64; 2]> {
    self.layer.panel_uv(self.at)
  }
}

impl Guides {
  /// Frontmost layer with visible coverage in the presented observer
  /// picture. Blocking GPU read of four bytes, for a background task.
  pub fn layer_at(&self, at: Point) -> Result<Option<&GuideLayer>> {
    Ok(self.hit_at(at)?.map(|hit| hit.layer))
  }

  /// The returned position uses the ID texture's pixel grid, including
  /// on a scaled display. Run on the same worker as the layer read.
  pub fn hit_at(&self, at: Point) -> Result<Option<LayerHit<'_>>> {
    let Some(map) = &self.picks else {
      return Ok(None);
    };
    if !at.into_iter().all(|x| (0. ..1.).contains(&x)) {
      return Ok(None);
    }
    let (slot, center) = map.read(at)?;
    Ok(
      slot
        .checked_sub(1)
        .and_then(|n| self.layers.get(n as usize))
        .map(|layer| LayerHit { layer, at: center }),
    )
  }
}

impl LayerMap {
  fn read(&self, [u, v]: Point) -> Result<(u32, Point)> {
    let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
    let mut texel = self.image.as_image_copy();
    texel.origin.x = (f64::from(u) * f64::from(self.image.width())) as u32;
    texel.origin.y = (f64::from(v) * f64::from(self.image.height())) as u32;
    let center = [
      (texel.origin.x as f32 + 0.5) / self.image.width() as f32,
      (texel.origin.y as f32 + 0.5) / self.image.height() as f32,
    ];
    let buf = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
      label: Some("scene layer under pointer"),
      size: 4,
      usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
      mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
      texel,
      wgpu::TexelCopyBufferInfo {
        buffer: &buf,
        layout: Default::default(),
      },
      wgpu::Extent3d {
        width: 1,
        height: 1,
        depth_or_array_layers: 1,
      },
    );
    self
      .gpu
      .download(encoder, &buf)
      .read(|bytes| Ok((u32::from_le_bytes(bytes.try_into()?), center)))
  }
}
