fn main() {
  if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
    windows::build();
  }
  if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
    println!("cargo:rerun-if-changed=src/apple.m");
    println!("cargo:rerun-if-changed=src/detect.m");
    println!("cargo:rerun-if-changed=src/typography.m");
    cc::Build::new()
      .file("src/apple.m")
      .file("src/detect.m")
      .file("src/typography.m")
      .flag("-fobjc-arc")
      .flag("-fblocks")
      .compile("review_apple");
    for framework in [
      "Foundation",
      "Vision",
      "AVFoundation",
      "AVFAudio",
      "CoreVideo",
      "CoreMedia",
      "CoreGraphics",
      "CoreText",
      "VideoToolbox",
    ] {
      println!("cargo:rustc-link-lib=framework={framework}");
    }
  }
}

#[path = "src/windows/build.rs"]
mod windows;
