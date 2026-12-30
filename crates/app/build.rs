fn main() {
  println!("cargo:rerun-if-changed=build.rs");
  #[cfg(windows)]
  if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
    windows_icon();
  }
}

#[cfg(windows)]
fn windows_icon() {
  use std::{env, fs, path::PathBuf, process::Command};
  println!("cargo:rerun-if-changed=../../assets/review.svg");
  let output = PathBuf::from(env::var_os("OUT_DIR").unwrap());
  let tree = resvg::usvg::Tree::from_str(
    include_str!("../../assets/review.svg"),
    &resvg::usvg::Options::default(),
  )
  .unwrap();
  // ICO entries can hold PNGs at their native resolution. Windows uses
  // zero in the directory to encode a 256-pixel dimension.
  let sizes = [16, 24, 32, 48, 64, 128, 256];
  let mut header = vec![0, 0, 1, 0, sizes.len() as u8, 0];
  let mut data = Vec::new();
  for pixels in sizes {
    let mut image = tiny_skia::Pixmap::new(pixels, pixels).unwrap();
    let scale = pixels as f32 / tree.size().width();
    resvg::render(
      &tree,
      tiny_skia::Transform::from_scale(scale, scale),
      &mut image.as_mut(),
    );
    let png = image.encode_png().unwrap();
    header.extend([pixels as u8, pixels as u8, 0, 0, 1, 0, 32, 0]);
    header.extend((png.len() as u32).to_le_bytes());
    header.extend(((6 + 16 * sizes.len() + data.len()) as u32).to_le_bytes());
    data.extend(png);
  }
  header.extend(data);
  fs::write(output.join("review.ico"), header).unwrap();
  // GPUI asks the host module for icon resource 1.
  fs::write(output.join("review.rc"), "1 ICON \"review.ico\"\r\n").unwrap();
  let compiler =
    cc::windows_registry::find(&env::var("TARGET").unwrap(), "cl.exe").expect("MSVC required");
  let search = compiler
    .get_envs()
    .find(|(k, _)| k.eq_ignore_ascii_case("path"))
    .and_then(|(_, v)| v)
    .map(ToOwned::to_owned)
    .or_else(|| env::var_os("PATH"))
    .unwrap();
  let tool = env::split_paths(&search)
    .map(|path| path.join("rc.exe"))
    .find(|p| p.is_file())
    .expect("The Windows SDK resource compiler is required");
  let status = Command::new(tool)
    .current_dir(&output)
    .args(["/nologo", "/fo", "review.res", "review.rc"])
    .status()
    .unwrap();
  assert!(status.success(), "Cannot compile the Clip Review icon");
  println!(
    "cargo:rustc-link-arg-bin=clip-review-v2={}",
    output.join("review.res").display()
  );
}
