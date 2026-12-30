//! Windows keeps each running executable in a separate per-user directory.
//! An update verifies the exact sibling package before saving a handoff.
//! The manifest checks local integrity, it is not a publisher signature.
use anyhow::{Context as _, Result, ensure};
use review_agent::windows::inspect;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs::File, io::Read, path::Path};

pub const VIEWER: &str = "clip-review-v2.exe";
pub const AGENT: &str = "review-agent.exe";
pub const MANIFEST: &str = "manifest.json";

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Package {
  build: String,
  viewer: String,
  agent: String,
}

impl Package {
  pub fn read(directory: &Path, build: &str) -> Result<Self> {
    fn hash(path: &Path) -> Result<String> {
      let mut reader = File::open(path)?;
      let mut hash = Sha256::new();
      let mut buffer = [0; 65536];
      loop {
        let used = reader.read(&mut buffer)?;
        if used == 0 {
          return Ok(hex::encode(hash.finalize()));
        }
        hash.update(&buffer[..used]);
      }
    }
    Ok(Self {
      build: build.to_owned(),
      viewer: hash(&directory.join(VIEWER))?,
      agent: hash(&directory.join(AGENT))?,
    })
  }
}

pub fn valid_build(build: &str) -> bool {
  (12..=64).contains(&build.len()) && build.bytes().all(|c| c.is_ascii_hexdigit())
}

pub fn slot<'a>(executable: &'a Path, build: &str) -> Result<&'a Path> {
  let dir = executable
    .ancestors()
    .nth(2)
    .context("Missing application")?;
  ensure!(
    valid_build(build) && dir.ends_with("builds") && executable == dir.join(build).join(VIEWER),
    "Pass --working FILE or use the installed viewer"
  );
  inspect(dir, true)?;
  inspect(&dir.join(build), true)?;
  Ok(dir)
}

pub fn verify(slot: &Path, build: &str) -> Result<()> {
  ensure!(valid_build(build), "Invalid build identifier");
  let directory = slot.join(build);
  inspect(slot, true)?;
  inspect(&directory, true)?;
  for name in [VIEWER, AGENT, MANIFEST] {
    inspect(&directory.join(name), false)?;
  }
  let file = File::open(directory.join(MANIFEST))?;
  ensure!(file.metadata()?.len() < 1024, "Invalid build manifest");
  let package: Package = serde_json::from_reader(file.take(1024))?;
  ensure!(
    package == Package::read(&directory, build)?,
    "The installed application changed"
  );
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::fs;

  #[test]
  fn handoff_binds_both_private_executables_to_one_sibling_directory() -> Result<()> {
    let root = tempfile::tempdir()?;
    let builds = root.path().join("builds");
    review_agent::windows::create_private_dir(&builds)?;
    let build = "0123456789ab";
    let dir = builds.join(build);
    fs::create_dir(&dir)?;
    fs::write(dir.join(VIEWER), "viewer")?;
    fs::write(dir.join(AGENT), "agent")?;
    assert!(verify(&builds, build).is_err());
    let manifest = Package::read(&dir, build)?;
    fs::write(dir.join(MANIFEST), serde_json::to_vec(&manifest)?)?;
    verify(&builds, build)?;
    assert_eq!(slot(&dir.join(VIEWER), build)?, builds);
    assert!(slot(&dir.join(VIEWER), "999999999999").is_err());
    assert!(verify(&builds, "../0123456789ab").is_err());
    fs::write(dir.join(AGENT), "different agent")?;
    assert!(verify(&builds, build).is_err());
    fs::write(dir.join(AGENT), "agent")?;
    fs::hard_link(dir.join(VIEWER), dir.join("extra.exe"))?;
    assert!(verify(&builds, build).is_err());
    Ok(())
  }
}
