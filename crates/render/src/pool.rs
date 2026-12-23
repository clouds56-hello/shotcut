//! Intermediates can be reused as soon as their last consuming pass has been
//! encoded on the same queue. A retained output keeps its own texture leased.
use crate::{Gpu, Input, gpu::LINEAR};
use anyhow::{Result, ensure};
use review_core::Size;
use std::sync::{Arc, Mutex};
use wgpu::{Texture, TextureUsages as Uses};

const LIMIT: u64 = 512 * 1024 * 1024;

#[derive(Default)]
struct Storage {
  idle: Vec<Texture>,
  bytes: u64,
  allocations: usize,
}

#[derive(Default, Clone)]
pub(crate) struct Pool(Arc<Mutex<Storage>>);

pub(crate) struct Image {
  pub input: Input,
  owner: Option<Pool>,
}

impl Image {
  pub fn external(input: Input) -> Self {
    Self { input, owner: None }
  }
}

impl Drop for Image {
  fn drop(&mut self) {
    if let Some(owner) = &self.owner {
      owner
        .0
        .lock()
        .unwrap()
        .idle
        .push(self.input.texture.clone());
    }
  }
}

impl Pool {
  pub fn allocations(&self) -> usize {
    self.0.lock().unwrap().allocations
  }

  pub fn take(&self, gpu: &Gpu, size: Size) -> Result<Image> {
    let pixels = u64::from(size.width) * u64::from(size.height);
    ensure!(
      pixels > 0 && pixels <= LIMIT / 8,
      "unsupported intermediate texture size"
    );
    let mut storage = self.0.lock().unwrap();
    let texture = if let Some(i) = storage
      .idle
      .iter()
      .position(|t| t.width() == size.width && t.height() == size.height)
    {
      storage.idle.swap_remove(i)
    } else {
      while storage.bytes + pixels * 8 > LIMIT {
        let Some(old) = storage.idle.pop() else {
          anyhow::bail!("frame exceeds the intermediate texture budget")
        };
        storage.bytes -= u64::from(old.width()) * u64::from(old.height()) * 8;
      }
      let texture = gpu.texture(
        size,
        LINEAR,
        Uses::RENDER_ATTACHMENT | Uses::TEXTURE_BINDING,
      )?;
      storage.bytes += pixels * 8;
      storage.allocations += 1;
      texture
    };
    Ok(Image {
      input: Input {
        texture,
        cube: None,
        straight: false,
        eyes: None,
        chroma: None,
        orientation: [1., 0., 0., 1.],
      },
      owner: Some(self.clone()),
    })
  }
}
