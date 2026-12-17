//! Compare decoded monitor pixels at the current resolution. Keep only a
//! count and a bounding rectangle. Do no pixel scans in the GPUI paint loop.
use super::*;
use crate::render::Frame;

#[derive(Debug, Clone, Copy, serde::Serialize)]
pub(in crate::review) struct Difference {
  changed_pixels: u32,
  total_pixels: u32,
  bounds: Option<[f32; 4]>,
}

impl Difference {
  pub(super) fn between(a: &Frame, b: &Frame) -> Option<Self> {
    let (width, height) = (a.width, a.height);
    if width != b.width || height != b.height || width == 0 || height == 0 {
      return None;
    }
    let mut changed = 0;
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
          l = l.min(x as u32);
          r = r.max(x as u32 + 1);
        }
      }
    }
    Some(Self {
      changed_pixels: changed,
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
    let percent = 100. * f64::from(self.changed_pixels) / f64::from(self.total_pixels);
    if self.changed_pixels == 0 {
      "Same frame".into()
    } else if percent < 0.1 {
      "Δ <0.1%".into()
    } else {
      format!("Δ {percent:.1}%")
    }
  }
}

impl Review {
  pub(in crate::review) fn frame_difference(&self) -> Option<Difference> {
    let m = self.studio.monitor.as_ref()?;
    if self.studio.video_preview.is_some()
      || m.pending
      || m.failed.is_some()
      || m.rate != 0.
      || m.other_image.is_none()
    {
      return None;
    }
    m.difference
  }

  pub(in crate::review) fn difference_button(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
    let d = self.frame_difference()?;
    let Some([l, t, r, b]) = d.bounds else {
      return Some(
        div()
          .id("same-frame")
          .flex_none()
          .text_size(px(11.))
          .text_color(rgb(MUTED))
          .child(d.label())
          .tooltip(hint(
            "Both pictures match at this time and preview resolution.",
          )),
      );
    };
    let zoom = (0.94 / (r - l).max(b - t)).clamp(1., viewer::MAX_ZOOM);
    let center = if zoom == 1. {
      [0.5; 2]
    } else {
      [(l + r) * 0.5, (t + b) * 0.5]
    };
    let current = self.active_panels().viewer;
    let fit = current.zoom == zoom && current.center == center;
    let action = if fit {
      "Fit both pictures"
    } else {
      "Frame the changed area on both sides"
    };
    let tip = format!(
      "{} of {} preview pixels differ. {action}.",
      d.changed_pixels, d.total_pixels
    );
    let button = button("frame-difference", d.label(), fit && zoom > 1.)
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
    assert_eq!(d.label(), "Δ 12.5%");
    b.bgra[4] = 90;
    assert_eq!(
      Difference::between(&a, &b).unwrap().bounds,
      Some([0.25, 0., 1., 1.])
    );
  }
}
