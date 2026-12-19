//! Measure decoded monitor pixels off the GPUI paint loop. Tiny codec
//! differences can touch almost every pixel, even on a very close match.
use super::*;
use crate::render::Frame;

#[derive(Debug, Clone, Copy, serde::Serialize)]
pub(in crate::review) struct Difference {
  changed_pixels: u32,
  total_pixels: u32,
  mean_abs_rgb: f64,
  detail_center: Option<[f32; 2]>,
  bounds: Option<[f32; 4]>,
}

impl Difference {
  pub(super) fn between(a: &Frame, b: &Frame) -> Option<Self> {
    let (width, height) = (a.width, a.height);
    if width != b.width || height != b.height || width == 0 || height == 0 {
      return None;
    }
    let mut changed = 0;
    let mut total = 0u64;
    // Aggregate on a small grid so a lone bright speck doesn't steal
    // focus from an area where many pixels have changed.
    const TILE: usize = 32;
    let cols = (width as usize).div_ceil(TILE);
    let mut tiles = vec![0u32; cols * (height as usize).div_ceil(TILE)];
    let (mut l, mut t, mut r, mut bottom) = (width, height, 0, 0);
    let stride = width as usize * 4;
    for (y, (left, right)) in a
      .bgra
      .chunks_exact(stride)
      .zip(b.bgra.chunks_exact(stride))
      .enumerate()
    {
      if left == right {
        continue;
      }
      t = t.min(y as u32);
      bottom = y as u32 + 1;
      for (x, (p, q)) in left
        .as_chunks::<4>()
        .0
        .iter()
        .zip(right.as_chunks::<4>().0)
        .enumerate()
      {
        if p != q {
          changed += 1;
          let rgb = u32::from(p[0].abs_diff(q[0]))
            + u32::from(p[1].abs_diff(q[1]))
            + u32::from(p[2].abs_diff(q[2]));
          total += u64::from(rgb);
          tiles[y / TILE * cols + x / TILE] += rgb + u32::from(p[3].abs_diff(q[3]));
          l = l.min(x as u32);
          r = r.max(x as u32 + 1);
        }
      }
    }
    let center = |i: usize| {
      let midpoint = |n: usize, extent: u32| {
        let lo = n * TILE;
        (lo + (lo + TILE).min(extent as usize)) as f32 / (2. * extent as f32)
      };
      [midpoint(i % cols, width), midpoint(i / cols, height)]
    };
    let detail_center = (changed > 0).then(|| {
      let peak = tiles.iter().max().copied().unwrap_or_default();
      tiles
        .iter()
        .enumerate()
        .filter(|(_, sum)| **sum == peak)
        .map(|(i, _)| center(i))
        .min_by_key(|[x, y]| (((x - 0.5).powi(2) + (y - 0.5).powi(2)) * 1e6) as u32)
        .unwrap_or([0.5; 2])
    });
    Some(Self {
      changed_pixels: changed,
      mean_abs_rgb: total as f64 / (3. * f64::from(width) * f64::from(height)),
      detail_center,
      total_pixels: width * height,
      bounds: (changed > 0).then_some([
        l as f32 / width as f32,
        t as f32 / height as f32,
        r as f32 / width as f32,
        bottom as f32 / height as f32,
      ]),
    })
  }

  fn label(self) -> String {
    if self.changed_pixels == 0 {
      "Same frame".into()
    } else if self.mean_abs_rgb == 0. {
      "Alpha only".into()
    } else if self.mean_abs_rgb < 0.1 {
      "Δ <0.1/255".into()
    } else {
      format!("Δ {:.1}/255", self.mean_abs_rgb)
    }
  }
}

impl Review {
  pub(in crate::review) fn frame_difference(&self) -> Option<Difference> {
    let m = self.studio.monitor.as_ref()?;
    let paired = self.comparable_versions()
      || self.layer_comparison().is_some()
      || self
        .output_comparison()
        .is_some_and(|file| file.contains(m.time));
    if !paired
      || self.studio.video_preview.is_some()
      || m.pending
      || m.failed.is_some()
      || m.rate != 0.
      || m.other_image.is_none()
    {
      return None;
    }
    m.difference
  }

  pub(in crate::review) fn difference_button(
    &self,
    compact: bool,
    cx: &Context<Self>,
  ) -> Option<Stateful<Div>> {
    let d = self.frame_difference()?;
    let Some([l, t, r, b]) = d.bounds else {
      return Some(
        div()
          .id("same-frame")
          .flex_none()
          .text_size(px(11.))
          .text_color(rgb(MUTED))
          .child(if compact { "Same".into() } else { d.label() })
          .tooltip(hint(
            "Both pictures match at this time and preview resolution.",
          )),
      );
    };
    let area_zoom = (0.94 / (r - l).max(b - t)).min(viewer::MAX_ZOOM);
    let detail = area_zoom < 1.1;
    let (zoom, center) = if detail {
      (3., d.detail_center?)
    } else {
      (area_zoom, [(l + r) * 0.5, (t + b) * 0.5])
    };
    let current = self.active_panels().viewer;
    let fit = current.zoom == zoom && current.center == center;
    let action = if fit {
      "Fit both pictures"
    } else if detail {
      "Zoom both pictures to the area with the largest difference"
    } else {
      "Frame the changed area on both sides"
    };
    let tip = format!(
      "{} · Mean absolute RGB difference on a 0–255 scale. {} of {} preview pixels differ. {action}.",
      d.label(),
      d.changed_pixels,
      d.total_pixels
    );
    let label = if compact { "Δ".into() } else { d.label() };
    let button = button("frame-difference", label, fit && zoom > 1.)
      .h(px(20.))
      .px_1()
      .text_size(px(11.))
      .role(gpui::Role::Button)
      .aria_label(tip.clone())
      .tooltip(hint(tip));
    #[cfg(feature = "visual-tests")]
    let button = button
      .relative()
      .child(self.measure_monitor("frame-difference"));
    Some(button.on_click(cx.listener(move |v, _, _, cx| {
      let settings = &mut v.active_panels_mut().viewer;
      settings.zoom = if fit { 1. } else { zoom };
      settings.center = if fit { [0.5; 2] } else { center };
      cx.notify()
    })))
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn codec_noise_is_small_even_across_every_pixel() {
    let a = Frame {
      width: 64,
      height: 32,
      bgra: vec![0; 64 * 32 * 4],
    };
    let mut b = Frame {
      width: a.width,
      height: a.height,
      bgra: [1, 1, 1, 0].repeat(64 * 32),
    };
    let d = Difference::between(&a, &b).unwrap();
    assert_eq!(d.changed_pixels, d.total_pixels);
    assert_eq!(d.label(), "Δ 1.0/255");
    b.bgra[0] = 255;
    b.bgra[32 * 4..64 * 4].fill(48);
    let d = Difference::between(&a, &b).unwrap();
    assert_eq!(d.detail_center, Some([0.75, 0.5]));
  }

  #[test]
  fn changed_area_includes_last_column_and_single_pixels() {
    let blank = || Frame {
      width: 4,
      height: 2,
      bgra: vec![0; 32],
    };
    let a = blank();
    let mut b = blank();
    assert!(Difference::between(&a, &b).unwrap().bounds.is_none());
    b.bgra[31] = 99;
    let d = Difference::between(&a, &b).unwrap();
    assert_eq!(d.bounds, Some([0.75, 0.5, 1., 1.]));
    assert_eq!(d.label(), "Alpha only");
    b.bgra[4] = 90;
    assert_eq!(
      Difference::between(&a, &b).unwrap().bounds,
      Some([0.25, 0., 1., 1.])
    );
  }
}
