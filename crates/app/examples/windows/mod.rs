use crate::installation::{self, AGENT, MANIFEST, Package, VIEWER};
use anyhow::{Context as _, Result, ensure};
use clap::Parser;
use review_agent::windows::{create_private_dir, inspect, lock_file};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
  env, fs,
  io::Write,
  path::{Path, PathBuf},
  process::{Child, Command},
  thread,
  time::{Duration, Instant},
};
use tempfile::{NamedTempFile, tempdir_in};

mod session;

#[derive(Parser)]
struct Options {
  /// Run only the disposable, hidden production check.
  #[arg(long, conflicts_with = "wait")]
  check: bool,
  /// Remain attached to the working viewer until its normal exit.
  #[arg(long)]
  wait: bool,
}

fn sources(dir: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
  for entry in fs::read_dir(dir)? {
    let entry = entry?;
    let path = entry.path();
    if entry.file_type()?.is_dir() {
      sources(&path, files)?;
    } else if entry.file_type()?.is_file()
      && matches!(
        path.extension().and_then(|s| s.to_str()),
        Some("rs" | "wgsl" | "hlsl" | "cpp" | "h" | "m" | "svg")
      )
    {
      files.push(path);
    }
  }
  Ok(())
}

// Paths relative to this tree keep the build ID independent of drive and
// user names. Include local source changes as well as the dependency lock.
fn revision(root: &Path) -> Result<String> {
  let mut files = vec![
    root.join("Cargo.toml"),
    root.join("Cargo.lock"),
    root.join("assets/review.svg"),
    root.join("vendor/gpui_renderer_d3d11/Cargo.toml"),
    root.join("vendor/gpui_renderer_d3d11/build.rs"),
    root.join("vendor/russh/Cargo.toml"),
  ];
  sources(&root.join("vendor/gpui_renderer_d3d11/src"), &mut files)?;
  sources(&root.join("vendor/russh/src"), &mut files)?;
  for entry in fs::read_dir(root.join("crates"))? {
    let path = entry?.path();
    if path.join("Cargo.toml").is_file() {
      files.push(path.join("Cargo.toml"));
      if path.join("build.rs").is_file() {
        files.push(path.join("build.rs"));
      }
      sources(&path.join("src"), &mut files)?;
    }
  }
  files.sort();
  let mut hash = Sha256::new();
  let compiler = Command::new("rustc").arg("-Vv").output()?;
  ensure!(
    compiler.status.success(),
    "Cannot identify the Windows compiler"
  );
  hash.update(compiler.stdout);
  for file in files {
    hash.update(file.strip_prefix(root)?.as_os_str().as_encoded_bytes());
    hash.update([0]);
    hash.update(Sha256::digest(fs::read(file)?));
  }
  Ok(hex::encode(&hash.finalize()[..10]))
}

#[test]
fn local_ssh_changes_affect_the_installed_build_identity() -> Result<()> {
  let copy = tempfile::tempdir()?;
  let root = copy.path();
  for dir in [
    "assets",
    "crates",
    "vendor/gpui_renderer_d3d11/src",
    "vendor/russh/src/cipher",
  ] {
    fs::create_dir_all(root.join(dir))?;
  }
  for file in [
    "Cargo.toml",
    "Cargo.lock",
    "assets/review.svg",
    "vendor/gpui_renderer_d3d11/Cargo.toml",
    "vendor/gpui_renderer_d3d11/build.rs",
    "vendor/russh/Cargo.toml",
  ] {
    fs::write(root.join(file), [])?;
  }
  let original = revision(root)?;
  fs::write(root.join("vendor/russh/src/cipher/gcm.rs"), "// local edit")?;
  let changed = revision(root)?;
  assert_ne!(original, changed);
  fs::write(root.join("vendor/russh/Cargo.toml"), "[package]")?;
  assert_ne!(changed, revision(root)?);
  Ok(())
}

fn compile() -> Result<(PathBuf, String)> {
  let root = Path::new(env!("CARGO_MANIFEST_DIR"))
    .ancestors()
    .nth(2)
    .unwrap();
  let release = env::current_exe()?
    .ancestors()
    .nth(2)
    .context("Missing output directory")?
    .to_owned();
  ensure!(release.ends_with("release"), "Use cargo run --release");
  let build = revision(root)?;
  let status = Command::new(env!("CARGO"))
    .current_dir(root)
    .args([
      "build",
      "--release",
      "--locked",
      "-p",
      "clip-review-v2",
      "-p",
      "review-agent",
    ])
    .env("CLIP_REVIEW_BUILD", &build)
    .status()?;
  ensure!(status.success(), "Windows build failed");
  ensure!(
    build == revision(root)?,
    "Source changed during the build. Run again."
  );
  Ok((release, build))
}

fn version(dir: &Path, build: &str) -> Result<()> {
  let result = Command::new(dir.join(VIEWER))
    .current_dir(dir)
    .arg("--version")
    .output()?;
  ensure!(
    result.status.success()
      && std::str::from_utf8(&result.stdout)?.trim()
        == format!("clip-review-v2 {} ({build})", env!("CARGO_PKG_VERSION")),
    "Unexpected viewer version or missing FFmpeg runtime"
  );
  Ok(())
}

fn write_new(path: &Path, data: &[u8]) -> Result<()> {
  if !path.try_exists()? {
    let mut file = NamedTempFile::new_in(path.parent().unwrap())?;
    file.write_all(data)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path)?;
  }
  inspect(path, false)?;
  Ok(())
}

fn example(data: &Path) -> Result<()> {
  let dir = data.join("first-light");
  if !dir.try_exists()? {
    let stage = tempdir_in(data)?;
    let project = stage.path().join("first-light");
    review_demo::create_color(&project)?;
    fs::rename(project, &dir)?;
  }
  inspect(&dir, true)?;
  let state = serde_json::to_vec_pretty(&json!({
    "working":"first-light/take.changes", "project":"first-light/first-light.review",
    "media_root":"first-light", "initial_at":{"ticks":5,"scale":1}
  }))?;
  write_new(&data.join("example.workspace"), &state)?;
  write_new(&data.join("current.workspace"), &state)
}

fn package(slot: &Path, release: &Path, build: &str) -> Result<PathBuf> {
  create_private_dir(slot)?;
  let directory = slot.join(build);
  if !directory.try_exists()? {
    let stage = tempdir_in(slot)?;
    for file in [VIEWER, AGENT] {
      fs::copy(release.join(file), stage.path().join(file))?;
    }
    let manifest = Package::read(release, build)?;
    ensure!(
      manifest == Package::read(stage.path(), build)?,
      "Incomplete Windows package"
    );
    write_new(
      &stage.path().join(MANIFEST),
      &serde_json::to_vec_pretty(&manifest)?,
    )?;
    version(stage.path(), build)?;
    fs::rename(stage.path(), &directory)?;
  }
  installation::verify(slot, build)?;
  installation::slot(&directory.join(VIEWER), build)?;
  version(&directory, build)?;
  Ok(directory)
}

fn check(release: &Path, build: &str) -> Result<()> {
  let root = tempfile::tempdir()?;
  let slot = root.path().join("builds");
  let data = root.path().join("fixture");
  create_private_dir(&data)?;
  example(&data)?;
  let directory = package(&slot, release, build)?;
  let socket = data.join("isolated.sock");
  let mut child = Command::new(directory.join(VIEWER))
    .current_dir(&directory)
    .args(["--offscreen", "--no-activate", "--workspace"])
    .arg(data.join("current.workspace"))
    .arg("--agent-socket")
    .arg(&socket)
    .spawn()?;
  let result = check_session(&mut child, &socket, build);
  // Production binaries do not accept test-only quit or input commands.
  // This is always our own hidden child with a new, private example.
  let _ = child.kill();
  child.wait()?;
  result?;
  installation::verify(&slot, build)?;
  println!("Verified isolated production build {build}. Hidden, inactive, color comparison ready.");
  Ok(())
}

fn check_session(child: &mut Child, socket: &Path, build: &str) -> Result<()> {
  let initial = session::ready(child, socket, build, true)?;
  ensure!(
    initial["shot"] == "wide"
      && initial["shown_at"] == json!({"ticks":5,"scale":1})
      && initial["error"].is_null(),
    "Missing first picture"
  );
  session::request(socket, json!({"op":"focus"}))?;
  let after = session::ready(child, socket, build, true)?;
  ensure!(
    after["token"] == initial["token"],
    "Unexpected focus change"
  );
  session::request(
    socket,
    json!({"op":"compare_grade","owner":"wide","pass":"valley-air"}),
  )?;
  let pair = session::ready(child, socket, build, true)?;
  ensure!(
    pair["sides"] == 2
      && pair["token"] == initial["token"]
      && pair["comparison_error"].is_null()
      && pair["error"].is_null()
      && pair["at"] == initial["at"],
    "Cannot compare a live grade"
  );
  Ok(())
}

pub(super) fn run() -> Result<()> {
  let options = Options::parse();
  let (release, build) = compile()?;
  check(&release, &build)?;
  if options.check {
    return Ok(());
  }
  let root = PathBuf::from(env::var_os("LOCALAPPDATA").context("Missing local application data")?)
    .join("Clip Review V2");
  create_private_dir(&root)?;
  let lock = lock_file(&root.join("update.lock"))?;
  lock
    .try_lock()
    .context("Another Clip Review V2 update is in progress")?;
  let slot = root.join("builds");
  let data = root.join("v2");
  create_private_dir(&data)?;
  let directory = package(&slot, &release, &build)?;
  example(&data)?;
  let running = session::launch(&data, &directory, &build)?;
  if let Err(e) = shortcut(&directory) {
    eprintln!("Could not add the Start menu shortcut. The installed viewer is running. {e}");
  }
  drop(lock);
  if options.wait {
    running.wait()?;
  }
  Ok(())
}

fn shortcut(directory: &Path) -> Result<()> {
  let powershell =
    PathBuf::from(env::var_os("SystemRoot").context("Missing Windows system directory")?)
      .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
  let result = Command::new(powershell)
    .args([
      "-NoProfile",
      "-NonInteractive",
      "-Command",
      include_str!("shortcut.ps1"),
    ])
    .env("CLIP_REVIEW_EXE", directory.join(VIEWER))
    .status()?;
  ensure!(result.success(), "Windows did not confirm the shortcut");
  Ok(())
}
