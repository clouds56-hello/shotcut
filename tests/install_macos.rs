#![cfg(target_os = "macos")]

use sha2::{Digest, Sha256};
use std::{
  env,
  fmt::Write,
  fs, io,
  os::unix::fs::{MetadataExt, PermissionsExt, symlink},
  path::Path,
  process::Command,
};

const APP: &str = "local/Clip Review.app";
const EXE: &str = "local/Clip Review.app/Contents/MacOS/clip-review";

fn verify(root: &Path) -> io::Result<()> {
  let signed = Command::new("codesign")
    .current_dir(root)
    .args(["--verify", "--strict", APP])
    .output()?;
  assert!(signed.status.success(), "{signed:?}");
  let recorded = Command::new("plutil")
    .current_dir(root)
    .args(["-extract", "ClipReviewBuildSHA256", "raw", "-o", "-"])
    .arg(Path::new(APP).join("Contents/Info.plist"))
    .output()?;
  assert!(recorded.status.success(), "{recorded:?}");
  let binary = fs::read(root.join("target/release/clip-review"))?;
  let mut hash = String::new();
  for byte in Sha256::digest(binary) {
    write!(hash, "{byte:02x}").unwrap();
  }
  assert_eq!(String::from_utf8_lossy(&recorded.stdout).trim(), hash);
  Ok(())
}

#[test]
fn bundle_install_preserves_resources_and_rolls_back_failed_verification() -> io::Result<()> {
  // Run the shipping installer against a tiny executable with no UI.
  let fixture = tempfile::tempdir()?;
  let root = fixture.path();
  fs::create_dir(root.join("src"))?;
  fs::create_dir(root.join("tools"))?;
  fs::write(
    root.join("tools/install.sh"),
    include_str!("../tools/install-macos.sh"),
  )?;
  fs::write(
    root.join("Cargo.toml"),
    "[package]\nname = 'clip-review'\nversion = '0.0.0'\nedition = '2024'\n",
  )?;
  let source = root.join("src/main.rs");
  fs::write(&source, "fn main() {}")?;
  let lock = Command::new(env!("CARGO"))
    .current_dir(root)
    .args(["generate-lockfile", "--offline"])
    .output()?;
  assert!(lock.status.success(), "{lock:?}");
  let install = || {
    let mut cmd = Command::new("sh");
    cmd.current_dir(root).arg("tools/install.sh");
    cmd
  };
  let first = install().output()?;
  assert!(first.status.success(), "{first:?}");
  verify(root)?;
  assert_eq!(
    root.join("target/debug/Clip Review.app").canonicalize()?,
    root.join(APP).canonicalize()?
  );
  assert!(!root.join("target/debug/clip-review").exists());

  let resource = root.join(APP).join("Contents/Resources/keep.txt");
  fs::create_dir_all(resource.parent().unwrap())?;
  fs::write(&resource, "keep")?;
  fs::write(source, "fn main() { println!(\"upgrade\"); }")?;
  let update = install().output()?;
  assert!(update.status.success(), "{update:?}");
  verify(root)?;
  assert_eq!(fs::read_to_string(&resource)?, "keep");
  let exe = root.join(EXE);
  let inode = fs::metadata(&exe)?.ino();

  // Only fail the final verification. The candidate is signed and checked
  // by the real tool before publication.
  let shim = root.join("tools/codesign");
  fs::write(
    &shim,
    r#"#!/bin/sh
if [ "$1" = --verify ] && [ "$3" = "local/Clip Review.app" ]; then exit 1; fi
exec /usr/bin/codesign "$@"
"#,
  )?;
  fs::set_permissions(&shim, fs::Permissions::from_mode(0o755))?;
  let mut paths = vec![root.join("tools")];
  paths.extend(env::split_paths(&env::var_os("PATH").unwrap()));
  let rollback = install()
    .env("PATH", env::join_paths(paths).unwrap())
    .output()?;
  assert!(!rollback.status.success());
  assert!(String::from_utf8_lossy(&rollback.stderr).contains("Rolling back"));
  assert_eq!(fs::metadata(&exe)?.ino(), inode);
  verify(root)?;

  symlink("keep.txt", resource.with_file_name("link"))?;
  let blocked = install().output()?;
  assert!(!blocked.status.success());
  assert!(String::from_utf8_lossy(&blocked.stderr).contains("Refusing"));
  assert_eq!(fs::metadata(&exe)?.ino(), inode);
  Ok(())
}
