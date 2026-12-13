use super::check;
use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

pub(super) fn ffmpeg() -> Command {
  let mut command = Command::new("ffmpeg");
  command
    .env_remove("FFREPORT")
    .env("AV_LOG_FORCE_NOCOLOR", "1")
    .args([
      "-nostdin",
      "-hide_banner",
      "-nostats",
      "-loglevel",
      "error",
      "-n",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
  command
}

pub(super) fn local(path: &Path) -> Result<PathBuf, String> {
  let file = path
    .canonicalize()
    .map_err(|_| "Cannot open local media.")?;
  if !file.is_file() {
    return Err("Expected a local media file.".into());
  }
  Ok(file)
}

/// Reap every child on early returns, including cancellation and decoder
/// replacement. Never forward FFmpeg stderr, which can contain private paths.
pub(super) struct Process(pub Child);

impl Process {
  pub(super) fn start(command: &mut Command) -> Result<Self, String> {
    command
      .spawn()
      .map(Self)
      .map_err(|_| "Cannot start FFmpeg. Check the local installation.".into())
  }

  pub(super) fn finish(&mut self, cancel: &AtomicBool, error: &str) -> Result<(), String> {
    loop {
      check(cancel)?;
      if let Some(status) = self.0.try_wait().map_err(|_| error)? {
        return if status.success() {
          Ok(())
        } else {
          Err(error.into())
        };
      }
      std::thread::sleep(Duration::from_millis(5));
    }
  }
}

impl Drop for Process {
  fn drop(&mut self) {
    let _ = self.0.kill();
    let _ = self.0.wait();
  }
}

pub(super) fn directory(path: &Path) -> Result<PathBuf, String> {
  let path = if path.as_os_str().is_empty() {
    Path::new(".")
  } else {
    path
  };
  fs::create_dir_all(path).map_err(|_| "Cannot create the render directory.")?;
  if !path.symlink_metadata().is_ok_and(|m| m.is_dir()) {
    return Err("Expected a real render directory.".into());
  }
  path
    .canonicalize()
    .map_err(|_| "Cannot resolve the render directory.".into())
}

/// FFmpeg can seek in this private workspace to finalize an MP4. Publish by
/// hard link so an existing target can never be truncated, even in a race.
pub(super) struct Pending {
  pub path: PathBuf,
  folder: PathBuf,
}

impl Pending {
  pub(super) fn new(output: &Path) -> Result<Self, String> {
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let parent = directory(output.parent().ok_or("Invalid output name.")?)?;
    if output.symlink_metadata().is_ok() {
      return Err("The render destination already exists.".into());
    }
    loop {
      let id = SERIAL.fetch_add(1, Ordering::Relaxed);
      let folder = parent.join(format!(".render-{}-{id}", std::process::id()));
      match fs::DirBuilder::new().mode(0o700).create(&folder) {
        Ok(()) => {
          return Ok(Self {
            path: folder.join("partial"),
            folder,
          });
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
        Err(_) => return Err("Cannot prepare the render destination.".into()),
      }
    }
  }

  pub(super) fn publish(&self, output: &Path, cancel: &AtomicBool) -> Result<(), String> {
    check(cancel)?;
    fs::hard_link(&self.path, output)
      .map_err(|_| "Cannot publish the render without overwriting.".into())
  }
}

impl Drop for Pending {
  fn drop(&mut self) {
    let _ = fs::remove_file(&self.path);
    let _ = fs::remove_dir(&self.folder);
  }
}
