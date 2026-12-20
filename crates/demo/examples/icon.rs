//! Rasterize the original application mark for the macOS icon compiler.
use anyhow::{Context, Result};
use std::{env, fs, path::PathBuf};

fn main() -> Result<()> {
  let destination = PathBuf::from(
    env::args_os()
      .nth(1)
      .context("pass an unused iconset directory")?,
  );
  let tree = resvg::usvg::Tree::from_str(
    include_str!("../../../assets/review.svg"),
    &resvg::usvg::Options::default(),
  )?;
  fs::create_dir(&destination)?;
  for size in [16, 32, 128, 256, 512] {
    for (suffix, multiplier) in [("", 1), ("@2x", 2)] {
      let pixels = size * multiplier;
      let scale = pixels as f32 / tree.size().width();
      let mut raster = tiny_skia::Pixmap::new(pixels, pixels).context("cannot allocate icon")?;
      resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut raster.as_mut(),
      );
      raster.save_png(destination.join(format!("icon_{size}x{size}{suffix}.png")))?;
    }
  }
  Ok(())
}
