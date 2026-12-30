use anyhow::Result;
use review_media::MediaRoot;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::{symlink as symlink_dir, symlink as symlink_file};
#[cfg(windows)]
use std::os::windows::fs::{symlink_dir, symlink_file};

#[test]
fn scan_and_verify_inside_one_root_without_following_links() -> Result<()> {
  let t = tempfile::tempdir()?;
  let media = t.path().join("media");
  fs::create_dir_all(media.join("art"))?;
  fs::create_dir_all(media.join(".cache"))?;
  let path = media.join("art/light.PNG");
  image::RgbaImage::from_pixel(32, 16, image::Rgba([30, 60, 90, 255])).save(&path)?;
  fs::copy(&path, media.join(".cache/a.png"))?;
  fs::copy(&path, t.path().join("outside.png"))?;
  symlink_dir(t.path(), media.join("recursive"))?;
  symlink_file(t.path().join("outside.png"), media.join("outside.png"))?;
  fs::write(media.join("notes.md"), b"notes")?;
  let root = MediaRoot::new(&media)?;
  assert_eq!(root.scan()?, ["art/light.PNG"]);
  for path in [
    "art/../art/light.PNG",
    "../outside.png",
    "outside.png",
    "recursive/outside.png",
    "art//light.PNG",
    "art/light.PNG\n",
  ] {
    assert!(root.import(path, false).is_err(), "{path}");
  }
  let quick = root.import("art/light.PNG", false)?;
  root.verify(&quick, &quick.path, false)?;
  assert!(root.verify(&quick, &quick.path, true).is_err());
  let full = root.import(&quick.path, true)?;
  root.verify(&full, &full.path, true)?;
  fs::rename(&path, media.join("moved.png"))?;
  assert!(root.verify(&full, &full.path, false).is_err());
  root.verify(&full, "moved.png", true)?;
  Ok(())
}
