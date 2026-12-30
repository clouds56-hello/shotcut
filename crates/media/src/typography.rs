use anyhow::{Result, bail, ensure};
use review_core::{Alignment, Id, Title};
use std::ffi::{CString, c_char, c_int};

#[repr(C)]
struct Layout {
  font_size: f64,
  line_height: f64,
  tracking: f64,
  align: f64,
  width: u32,
  height: u32,
}

unsafe extern "C" {
  fn rv_title_mask(
    text: *const c_char,
    font: *const c_char,
    style: *const Layout,
    mask: *mut u8,
  ) -> c_int;
}

pub(super) fn rgba(id: &Id, title: &Title) -> Result<Vec<u8>> {
  title.validate(id)?;
  let text = CString::new(title.text.as_str())?;
  let name = CString::new(title.font.as_str())?;
  let layout = Layout {
    font_size: title.font_size,
    line_height: title.line_height,
    tracking: title.tracking,
    align: match title.align {
      Alignment::Left => 0.,
      Alignment::Center => 0.5,
      Alignment::Right => 1.,
    },
    width: title.size.width,
    height: title.size.height,
  };
  let count = layout.width as usize * layout.height as usize;
  let mut mask = vec![0; count];
  // SAFETY: The validated dimensions bound the allocation. The native call
  // writes one byte per pixel synchronously and retains no borrowed data.
  let status = unsafe { rv_title_mask(text.as_ptr(), name.as_ptr(), &layout, mask.as_mut_ptr()) };
  match status {
    1 => {}
    -1 => bail!(
      "title '{id}' needs the font '{}' (PostScript name)",
      title.font
    ),
    -3 => bail!("cannot allocate the text surface for '{id}'"),
    _ => bail!("could not shape the text of title '{id}'"),
  }
  ensure!(
    mask.iter().any(|&a| a != 0),
    "text of title '{id}' is too small to draw"
  );
  let [r, g, b, _] = title.color.map(|channel| (channel * 255.).round() as u8);
  let mut rgba = Vec::with_capacity(count * 4);
  for a in mask {
    rgba.extend_from_slice(&[r, g, b, (f64::from(a) * title.color[3]).round() as u8]);
  }
  Ok(rgba)
}

#[cfg(test)]
mod tests {
  use super::*;
  use review_core::Size;

  fn title() -> Title {
    Title {
      text: "North ridge\n\u{96ea}\u{9053}".into(),
      size: Size {
        width: 288,
        height: 104,
      },
      font: "HelveticaNeue-Bold".into(),
      font_size: 36.,
      align: Alignment::Center,
      tracking: 1.,
      line_height: 1.25,
      color: [1., 0.5, 0.25, 0.75],
    }
  }

  #[test]
  fn replaying_the_same_caption_keeps_its_coverage() -> Result<()> {
    let id = "caption".parse().unwrap();
    let mut caption = Title {
      text: "West".to_owned(),
      size: Size {
        width: 320,
        height: 180,
      },
      font_size: 44.,
      tracking: 0.,
      ..title()
    };
    let before = rgba(&id, &caption)?;
    caption.text = "East".to_owned();
    assert!(rgba(&id, &caption)? != before);
    caption.text = "West".to_owned();
    assert!(rgba(&id, &caption)? == before);
    Ok(())
  }

  #[test]
  fn two_complete_lines_fit_align_and_keep_straight_coverage() -> Result<()> {
    let id = "words".parse().unwrap();
    let mut t = title();
    let bounds = |title: &Title| -> Result<_> {
      let mut extents = [(usize::MAX, 0); 2];
      let data = rgba(&id, title)?;
      let mut peak = 0;
      let w = title.size.width as usize;
      let h = title.size.height as usize;
      for (i, px) in data.as_chunks::<4>().0.iter().enumerate() {
        if px[3] == 0 {
          continue;
        }
        peak = peak.max(px[3]);
        assert_eq!(&px[..3], &[255, 128, 64]);
        let (x, y) = (i % w, i / w);
        assert!(
          x > 0 && x < w - 1 && y > 0 && y < h - 1,
          "clipped at {x},{y}"
        );
        let (l, r) = &mut extents[usize::from(y >= h / 2)];
        *l = (*l).min(x);
        *r = (*r).max(x);
      }
      assert_eq!(peak, 191);
      assert!(extents.iter().all(|(l, r)| l < r));
      Ok(extents)
    };
    let center = bounds(&t)?;
    assert!(center[0].0 < center[1].0 && center[0].1 > center[1].1);
    t.align = Alignment::Left;
    let left = bounds(&t)?;
    assert!(left.iter().all(|(l, _)| *l < 5));
    t.align = Alignment::Right;
    let right = bounds(&t)?;
    assert!(right.iter().all(|(_, r)| *r > 283));
    t.font_size = 130.;
    t.text.insert_str(0, "Across the ");
    let reduced = bounds(&t)?;
    assert!(reduced[0].0 < 5, "{reduced:?}");
    t.font = "ReviewUnavailableFace".into();
    assert!(
      rgba(&id, &t)
        .unwrap_err()
        .to_string()
        .contains("ReviewUnavailableFace")
    );
    Ok(())
  }
}
