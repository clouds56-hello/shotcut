use std::{
  env, fs,
  path::{Path, PathBuf},
};

const LIBRARIES: [&str; 5] = ["avformat", "avcodec", "avutil", "swscale", "swresample"];

fn sdk() -> PathBuf {
  println!("cargo:rerun-if-env-changed=FFMPEG_DIR");
  let path = env::var_os("PATH").unwrap_or_default();
  env::var_os("FFMPEG_DIR")
    .map(PathBuf::from)
    .or_else(|| {
      env::split_paths(&path)
        .filter(|bin| bin.join("ffmpeg.exe").is_file())
        .filter_map(|bin| bin.parent().map(Path::to_owned))
        .find(|dir| dir.join("include/libavformat/avformat.h").is_file())
    })
    .expect("Set FFMPEG_DIR to a shared FFmpeg SDK with bin, include and lib directories")
}

/// Some Windows distributions supply only MinGW import libraries. Ask
/// MSVC for a matching COFF import library from the installed DLL exports.
/// Only import records enter the build directory. No DLLs are copied.
fn import_library(root: &Path, out: &Path, name: &str) {
  let target = env::var("TARGET").unwrap();
  let tool = |cmd| cc::windows_registry::find(&target, cmd).expect("MSVC build tools required");
  let header = root.join(format!("include/lib{name}"));
  let prefix = format!("#define LIB{}_VERSION_MAJOR", name.to_uppercase());
  let version = ["version_major.h", "version.h"]
    .iter()
    .find_map(|file| {
      let text = fs::read_to_string(header.join(file)).ok()?;
      text
        .lines()
        .find_map(|line| line.strip_prefix(&prefix)?.trim().parse::<u32>().ok())
    })
    .expect("missing FFmpeg library major version");
  let dll = format!("{name}-{version}.dll");
  let binary = root.join("bin").join(&dll);
  println!("cargo:rerun-if-changed={}", binary.display());
  let dump = tool("dumpbin.exe")
    .args(["/nologo", "/exports"])
    .arg(&binary)
    .output()
    .unwrap();
  assert!(dump.status.success(), "cannot inspect {}", binary.display());
  let mut def = format!("LIBRARY {dll}\nEXPORTS\n");
  for line in String::from_utf8_lossy(&dump.stdout).lines() {
    let mut columns = line.split_whitespace();
    if columns.next().and_then(|n| n.parse::<u32>().ok()).is_none() {
      continue;
    }
    if let Some(symbol) = columns.nth(2)
      && symbol.starts_with(if name.starts_with("sw") { "sw" } else { "av" })
      && symbol
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
      def.push_str(symbol);
      def.push('\n');
    }
  }
  fs::write(out.join(format!("{name}.def")), def).unwrap();
  let status = tool("lib.exe")
    .current_dir(out)
    .args([
      "/nologo",
      "/machine:x64",
      &format!("/def:{name}.def"),
      &format!("/out:{name}.lib"),
    ])
    .status()
    .unwrap();
  assert!(status.success(), "cannot build import library for {dll}");
}

pub fn build() {
  assert_eq!(
    env::var("TARGET").unwrap(),
    "x86_64-pc-windows-msvc",
    "use 64-bit Windows MSVC"
  );
  let root = sdk();
  let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
  let headers = out.join("include");
  let lib = root.join("lib");
  println!("cargo:rerun-if-changed=src/windows");
  println!("cargo:rustc-link-search=native={}", lib.display());
  for name in LIBRARIES {
    // Isolate the SDK headers so MinGW headers cannot shadow the MSVC CRT.
    let dir = format!("lib{name}");
    let dest = headers.join(&dir);
    fs::create_dir_all(&dest).unwrap();
    let src = root.join("include").join(&dir);
    println!("cargo:rerun-if-changed={}", src.display());
    for file in fs::read_dir(src).unwrap() {
      let file = file.unwrap();
      if file.path().extension().is_some_and(|ext| ext == "h") {
        fs::copy(file.path(), dest.join(file.file_name())).unwrap();
      }
    }
    if !lib.join(format!("{name}.lib")).is_file() {
      import_library(&root, &out, name);
    }
    println!("cargo:rustc-link-lib=dylib={name}");
  }
  cc::Build::new()
    .cpp(true)
    .include(headers)
    .flag("/std:c++17")
    .flag("/EHsc")
    .flag("/utf-8")
    .define("NOMINMAX", None)
    .define("WIN32_LEAN_AND_MEAN", None)
    .file("src/windows/reader.cpp")
    .file("src/windows/writer.cpp")
    .file("src/windows/output.cpp")
    .compile("review_windows");
  for name in ["xaudio2", "ole32", "dwrite", "d2d1", "windowscodecs"] {
    println!("cargo:rustc-link-lib={name}");
  }
}
