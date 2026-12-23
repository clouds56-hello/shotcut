use super::*;

#[test]
fn artwork_edges_include_faint_pixels_before_the_display_matte() -> Result<()> {
  let mut renderer = Renderer::new()?;
  let size = Size {
    width: 193,
    height: 77,
  };
  let mut shot = room();
  shot.size = size;
  let Content::Media { input, .. } = image("art") else {
    unreachable!()
  };
  shot.content = Content::Media { input, size };
  let draw = |r: &mut Renderer, pixels: &[(u32, u32, u8)]| {
    let mut bytes = vec![0u8; (size.width * size.height * 4) as usize];
    for &(x, y, alpha) in pixels {
      bytes[((y * size.width + x) * 4 + 3) as usize] = alpha;
    }
    r.render(&shot, size, &mut |gpu, _| gpu.upload(size, &bytes))
  };

  use AlphaBounds::{Empty, Rect};
  let sparse = draw(&mut renderer, &[(7, 68, 255), (105, 1, 1)])?;
  let corner = draw(&mut renderer, &[(192, 76, 255)])?;
  let clear = draw(&mut renderer, &[])?;
  let edges = draw(&mut renderer, &[(0, 0, 255), (192, 76, 1)])?;
  for (frame, expected) in [
    (
      &sparse,
      Rect {
        left: 7,
        top: 1,
        right: 106,
        bottom: 69,
      },
    ),
    (
      &corner,
      Rect {
        left: 192,
        top: 76,
        right: 193,
        bottom: 77,
      },
    ),
    (&clear, Empty),
    (
      &edges,
      Rect {
        left: 0,
        top: 0,
        right: 193,
        bottom: 77,
      },
    ),
    (&clear, Empty),
  ] {
    let ((), bounds) = renderer.alpha_bounds_during(frame, |_| ());
    assert_eq!(bounds?, expected);
  }
  assert_eq!(
    renderer.measure_color(&clear)?.transparent,
    size.width * size.height
  );
  Ok(())
}
