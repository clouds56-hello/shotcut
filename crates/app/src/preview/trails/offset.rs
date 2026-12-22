//! Compare a marked detail in taking-frame coordinates. A difference
//! includes the whole composition, including changes of camera or timing.
use super::{Model, Preview, Trail, Trails};
use review_core::Size;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct PointOffset {
  pub normalized: [f64; 2],
  pub size: Option<Size>,
  pub pixels: Option<[f64; 2]>,
}

impl PointOffset {
  fn between(a: [f64; 2], b: [f64; 2], left: Size, right: Size) -> Option<Self> {
    if !a.into_iter().chain(b).all(|n| (0.0..=1.).contains(&n)) {
      return None;
    }
    let normalized = [b[0] - a[0], b[1] - a[1]];
    let size = (left == right).then_some(right);
    let pixels = size.map(|s| {
      [
        normalized[0] * f64::from(s.width),
        normalized[1] * f64::from(s.height),
      ]
    });
    Some(Self {
      normalized,
      size,
      pixels,
    })
  }
}

impl Trails {
  pub fn point_offset(&self, m: &Model, p: &Preview) -> Option<PointOffset> {
    m.motion_point.as_ref()?;
    let reference = m.reference.as_ref()?;
    let a = self.get(m, p, true)?;
    let b = self.get(m, p, false)?;
    let shot = a.data.shot.as_ref()?;
    if a.data.scope != b.data.scope || b.data.shot.as_ref() != Some(shot) {
      return None;
    }
    let at = |t: &Trail| {
      let point = t.exact()?.point.as_ref()?;
      if !t.marked || !t.show_part || !point.active {
        return None;
      }
      point.gate
    };
    PointOffset::between(
      at(&a)?,
      at(&b)?,
      reference.project.shot(shot).ok()?.size,
      m.project.shot(shot).ok()?.size,
    )
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn offset_uses_current_minus_reference_and_one_common_pixel_grid() {
    let size = Size {
      width: 1280,
      height: 720,
    };
    let a = [0.125, 0.75];
    let b = [0.5, 0.25];
    let d = PointOffset::between(a, b, size, size).unwrap();
    assert_eq!(d.normalized, [0.375, -0.5]);
    assert_eq!(d.pixels, Some([480., -360.]));
    let other = PointOffset::between(
      b,
      a,
      size,
      Size {
        width: 1920,
        height: 1080,
      },
    )
    .unwrap();
    assert_eq!(other.normalized, [-0.375, 0.5]);
    assert!(other.pixels.is_none() && other.size.is_none());
    for p in [[0., -0.001], [1.01, 0.], [f64::NAN, 1.]] {
      assert!(PointOffset::between(p, a, size, size).is_none());
      assert!(PointOffset::between(b, p, size, size).is_none());
    }
  }
}
