use std::{env, path::PathBuf, process::Command};

fn main() {
  println!("cargo:rerun-if-changed=src/compositor/device.m");
  if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
    return;
  }
  let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
  let object = out.join("compositor.o");
  let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap();
  let arch = if arch == "aarch64" { "arm64" } else { &arch };
  let compile = Command::new("xcrun")
    .args([
      "--sdk",
      "macosx",
      "clang",
      "-arch",
      arch,
      "-O2",
      "-fobjc-arc",
      "-fobjc-arc-exceptions",
      "-Wall",
      "-c",
      "src/compositor/device.m",
      "-o",
    ])
    .arg(&object)
    .status()
    .expect("Install the Xcode command line tools to build the Metal compositor.");
  assert!(compile.success(), "Could not compile the Metal bridge.");
  let archive = Command::new("xcrun")
    .args(["ar", "crs"])
    .arg(out.join("libclip_compositor.a"))
    .arg(object)
    .status()
    .expect("Run the macOS archiver");
  assert!(archive.success(), "Could not archive the Metal bridge.");
  println!("cargo:rustc-link-search=native={}", out.display());
  println!("cargo:rustc-link-lib=static=clip_compositor");
  println!("cargo:rustc-link-lib=framework=Foundation");
  println!("cargo:rustc-link-lib=framework=Metal");
  println!("cargo:rustc-link-lib=dylib=objc");
}
