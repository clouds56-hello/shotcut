//! Restrict opt-in SMB tests to the existing local administrative share.
//! A caller creates its own disposable directory on that drive.
use anyhow::{Result, ensure};
use std::path::{Component, Path, PathBuf, Prefix};

pub fn loopback(path: &Path, uri: bool) -> Result<PathBuf> {
  let mut components = path.components();
  let Some(Component::Prefix(prefix)) = components.next() else {
    anyhow::bail!("Select a local drive")
  };
  let (Prefix::VerbatimDisk(drive) | Prefix::Disk(drive)) = prefix.kind() else {
    anyhow::bail!("Select a local drive")
  };
  ensure!(
    components.next() == Some(Component::RootDir),
    "Expected an absolute path"
  );
  let local = components.as_path().to_str().unwrap();
  let drive = drive as char;
  Ok(if uri {
    format!(
      "smb://localhost/{drive}$/{}",
      local
        .replace('\\', "/")
        .replace('%', "%25")
        .replace(' ', "%20")
        .replace('#', "%23")
    )
    .into()
  } else {
    format!(r"\\localhost\{drive}$\{local}").into()
  })
}
