//! CPU pixels only. Creating and using the Metal textures stays on the
//! renderer thread, including when two preview workers overlap on a seek.
use super::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

unsafe extern "C" {
  fn mesh_decode(
    png: *const u8,
    length: usize,
    w: u32,
    h: u32,
    pixels: *mut u8,
    capacity: usize,
  ) -> i32;
}

fn pixel_bytes(layer: &Layer) -> usize {
  // Shot validation bounds each dimension at 8192.
  layer.bounds.width as usize * layer.bounds.height as usize * 4
}

pub(super) fn decode(layer: &Layer) -> Result<Vec<u8>> {
  let [w, h] = [layer.bounds.width, layer.bounds.height];
  let png = read(&layer.file, 32 << 20)?;
  ensure!(
    png.starts_with(b"\x89PNG\r\n\x1a\n")
      && png.get(16..20) == Some(&w.to_be_bytes())
      && png.get(20..24) == Some(&h.to_be_bytes()),
    "Invalid PNG dimensions for {}.",
    layer.id
  );
  let mut pixels = vec![0; pixel_bytes(layer)];
  // SAFETY: both spans stay live, with the declared lengths and no aliases.
  // The bitmap context is released before the decoder returns.
  let ok = unsafe {
    mesh_decode(
      png.as_ptr(),
      png.len(),
      w,
      h,
      pixels.as_mut_ptr(),
      pixels.len(),
    )
  };
  ensure!(ok == 1, "Cannot load artwork for {}.", layer.id);
  Ok(pixels)
}

// Count the decoded bytes across all monitors, including a retiring one.
// When there is no space left, the remaining sprites decode on demand.
const LIMIT: usize = 192 << 20;
static RESERVED: AtomicUsize = AtomicUsize::new(0);

#[derive(Default)]
pub(in crate::mesh) struct Atlas {
  sprites: HashMap<PathBuf, Vec<u8>>,
  bytes: usize,
}

impl Drop for Atlas {
  fn drop(&mut self) {
    RESERVED.fetch_sub(self.bytes, Ordering::Relaxed);
  }
}

impl Atlas {
  pub(in crate::mesh) fn prepare(shot: &Shot, stop: &AtomicBool) -> Result<Self> {
    let mut atlas = Self::default();
    for layer in &shot.layers {
      ensure!(!stop.load(Ordering::Relaxed), "Cancelled.");
      if atlas.sprites.contains_key(&layer.file) {
        continue;
      }
      let bytes = pixel_bytes(layer);
      let reserved = RESERVED.try_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
        used.checked_add(bytes).filter(|&n| n <= LIMIT)
      });
      if reserved.is_ok() {
        atlas.bytes += bytes;
        atlas.sprites.insert(layer.file.clone(), decode(layer)?);
      }
    }
    Ok(atlas)
  }

  pub(super) fn take(&mut self, file: &Path) -> Option<Vec<u8>> {
    self.sprites.remove(file)
  }
}
