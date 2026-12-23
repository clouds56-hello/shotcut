//! A video input retains both decoder planes. The shader decodes four
//! neighboring luma samples to linear RGB before interpolating. This lets a
//! small preview avoid writing an intermediate 4K image on every frame.
use crate::Input;
use anyhow::{Result, ensure};
use wgpu::{Texture, TextureFormat as Format, TextureUsages as Uses};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoMatrix {
  Bt601,
  Bt709,
}

#[derive(Clone)]
pub(crate) struct Chroma {
  texture: Texture,
  // Red and blue luma coefficients, luma black code and chroma span.
  // A zero black code signals full range.
  params: [f32; 4],
}

impl Input {
  /// Accept one opaque, planar 8-bit 4:2:0 frame. Both textures belong to
  /// the same GPU. Unsupported media stays on the native RGBA path.
  pub fn from_nv12(
    luma: Texture,
    uv: Texture,
    matrix: VideoMatrix,
    full_range: bool,
  ) -> Result<Self> {
    for (texture, format) in [(&luma, Format::R8Unorm), (&uv, Format::Rg8Unorm)] {
      ensure!(
        texture.format() == format
          && texture.usage().contains(Uses::TEXTURE_BINDING)
          && texture.dimension() == wgpu::TextureDimension::D2
          && texture.depth_or_array_layers() == 1
          && texture.sample_count() == 1,
        "invalid sampled video plane"
      );
    }
    ensure!(
      luma.width() == 2 * uv.width() && luma.height() == 2 * uv.height(),
      "invalid video plane dimensions"
    );
    let (kr, kb) = match matrix {
      VideoMatrix::Bt601 => (0.299, 0.114),
      VideoMatrix::Bt709 => (0.2126, 0.0722),
    };
    Ok(Self {
      texture: luma,
      eyes: None,
      chroma: Some(Chroma {
        texture: uv,
        params: [
          kr,
          kb,
          if full_range { 0. } else { 16. },
          if full_range { 255. } else { 224. },
        ],
      }),
      cube: None,
      straight: false,
      orientation: [1., 0., 0., 1.],
    })
  }
  pub fn is_planar(&self) -> bool {
    self.chroma.is_some()
  }
  pub(crate) fn video_params(&self) -> [f32; 4] {
    self.chroma.as_ref().map_or([0.; 4], |c| c.params)
  }
  pub(crate) fn planes(&self) -> (wgpu::TextureView, wgpu::TextureView) {
    let main = self.texture.create_view(&Default::default());
    // Reuse the same view for the unused resource on ordinary images.
    let chroma = self.chroma.as_ref().map_or_else(
      || main.clone(),
      |c| c.texture.create_view(&Default::default()),
    );
    (main, chroma)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn validate_both_video_planes_before_binding() -> Result<()> {
    let gpu = crate::Gpu::new()?;
    let plane = |format, width, height, usage| {
      gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        dimension: wgpu::TextureDimension::D2,
        size: wgpu::Extent3d {
          width,
          height,
          depth_or_array_layers: 1,
        },
        format,
        usage,
        mip_level_count: 1,
        sample_count: 1,
        view_formats: &[],
      })
    };
    let sampled = Uses::TEXTURE_BINDING;
    let luma = plane(Format::R8Unorm, 8, 4, sampled);
    let uv = plane(Format::Rg8Unorm, 4, 2, sampled);
    let video = |luma, uv| Input::from_nv12(luma, uv, VideoMatrix::Bt709, false);
    let valid = video(luma.clone(), uv.clone())?;
    assert!(valid.is_planar());
    assert_eq!(valid.bytes(), 48);
    assert!(video(uv.clone(), luma.clone()).is_err());
    for invalid in [
      plane(Format::R8Unorm, 4, 2, sampled),
      plane(Format::Rg8Unorm, 4, 2, Uses::COPY_SRC),
      plane(Format::Rg8Unorm, 3, 2, sampled),
      plane(Format::Rg8Unorm, 4, 3, sampled),
    ] {
      assert!(video(luma.clone(), invalid).is_err());
    }
    Ok(())
  }
}
