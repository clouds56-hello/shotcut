//! Keep only the nontransparent texels of each input to a paused Program
//! frame. Workers can free the full source images before the user picks.
use super::*;
use std::collections::HashMap;

#[derive(Default)]
pub(crate) struct Coverage(HashMap<String, Texture>);

struct Texture {
  width: usize,
  height: usize,
  bits: Vec<u8>,
}

impl Coverage {
  pub(super) fn record(&mut self, id: &str, frame: &Frame) {
    let bits = frame
      .bgra
      .chunks(32)
      .map(|pixels| {
        pixels
          .as_chunks::<4>()
          .0
          .iter()
          .enumerate()
          .fold(0u8, |bits, (i, p)| bits | (u8::from(p[3] != 0) << i))
      })
      .collect();
    self.0.insert(
      id.into(),
      Texture {
        width: frame.width as usize,
        height: frame.height as usize,
        bits,
      },
    );
  }

  pub fn aspect(&self, id: &str) -> Option<f32> {
    let t = self.0.get(id)?;
    Some(t.width as f32 / t.height as f32)
  }

  pub fn covers(&self, id: &str, [u, v]: [f32; 2]) -> bool {
    let Some(t) = self.0.get(id) else { return true };
    let x = ((u * t.width as f32) as usize).min(t.width - 1);
    let y = ((v * t.height as f32) as usize).min(t.height - 1);
    let i = y * t.width + x;
    t.bits[i / 8] & (1 << (i % 8)) != 0
  }
}

impl Renderer<'_> {
  pub(crate) fn coverage(&self) -> Option<Arc<Coverage>> {
    self.stack.as_ref().map(|m| Arc::new(m.coverage()))
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn transparent_pixels_and_row_ends_keep_their_identity() {
    let mut c = Coverage::default();
    let mut f = Frame {
      width: 5,
      height: 2,
      bgra: vec![0; 40],
    };
    f.bgra[19] = 255;
    f.bgra[39] = 1;
    c.record("overlay", &f);
    assert!(c.covers("overlay", [1., 0.]));
    assert!(c.covers("overlay", [1., 1.]));
    assert!(!c.covers("overlay", [0., 0.55]));
    assert!(!c.covers("overlay", [0.79, 0.55]));
    assert!(c.covers("primary", [0.5, 0.5]));
  }
}
