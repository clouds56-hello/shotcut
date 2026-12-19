use std::{env, path::PathBuf, process::Command};

fn main() {
  if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
    return;
  }
  let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
  let mut objects = vec![];
  println!("cargo:rerun-if-changed=src/metal/coverage.h");
  let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap();
  let arch = if arch == "aarch64" { "arm64" } else { &arch };
  for name in ["compositor", "mesh", "scene"] {
    let file = format!("src/{name}/device.m");
    println!("cargo:rerun-if-changed={file}");
    let object = out.join(format!("{name}.o"));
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
      ])
      .arg(file)
      .arg("-o")
      .arg(&object)
      .status()
      .expect("Install the Xcode command line tools to build the Metal compositor.");
    assert!(compile.success(), "Could not compile the Metal bridge.");
    objects.push(object);
  }
  let archive = Command::new("xcrun")
    .args(["ar", "crs"])
    .arg(out.join("libclip_compositor.a"))
    .args(objects)
    .status()
    .expect("Run the macOS archiver");
  assert!(archive.success(), "Could not archive the Metal bridge.");
  println!("cargo:rustc-link-search=native={}", out.display());
  println!("cargo:rustc-link-lib=static=clip_compositor");
  println!("cargo:rustc-link-lib=framework=Foundation");
  for framework in [
    "Accelerate",
    "Metal",
    "MetalPerformanceShaders",
    "CoreVideo",
    "CoreMedia",
    "AVFoundation",
    "ImageIO",
    "CoreGraphics",
    "CoreText",
  ] {
    println!("cargo:rustc-link-lib=framework={framework}");
  }
  println!("cargo:rustc-link-lib=dylib=objc");
}
