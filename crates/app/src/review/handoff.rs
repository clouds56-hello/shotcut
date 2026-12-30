//! A normal application exit for a verified local replacement. Only
//! the default installation owns both this slot and the reserved socket.
use super::Review;
use anyhow::{Context as _, Result, ensure};
use serde_json::Value;
use std::path::Path;
use uuid::Uuid;

pub(crate) fn verify_bundle(bundle: &Path, replacement: &str) -> Result<()> {
  ensure!(
    (12..=64).contains(&replacement.len())
      && replacement.bytes().all(|c| c.is_ascii_hexdigit())
      && replacement != crate::BUILD,
    "Expected a different local build"
  );
  ensure!(
    bundle.is_dir() && !bundle.is_symlink(),
    "Missing local installation"
  );
  #[cfg(windows)]
  return crate::installation::verify(bundle, replacement);
  #[cfg(not(windows))]
  verify_signature(bundle, replacement)
}

#[cfg(not(windows))]
fn verify_signature(bundle: &Path, replacement: &str) -> Result<()> {
  use std::process::Command;
  let info = Command::new("/usr/bin/plutil")
    .args(["-convert", "json", "-o", "-"])
    .arg(bundle.join("Contents/Info.plist"))
    .output()?;
  ensure!(info.status.success(), "Cannot read the installed build");
  let info: Value = serde_json::from_slice(&info.stdout)?;
  ensure!(
    info["CFBundleIdentifier"] == "dev.clipreview.editor.v2"
      && info["CFBundleExecutable"] == "clip-review-v2"
      && info["ClipReviewBuild"] == replacement,
    "The installed application changed"
  );
  ensure!(
    Command::new("/usr/bin/codesign")
      .args(["--verify", "--strict", "--deep"])
      .arg(bundle)
      .output()?
      .status
      .success(),
    "Cannot verify the new application"
  );
  Ok(())
}

impl Review {
  pub(super) fn handoff(
    &mut self,
    process_id: u32,
    build: &str,
    replacement: &str,
    token: Uuid,
  ) -> Result<Value> {
    // The private control worker has verified the replacement. Recheck
    // the live window and working token after that potentially slow step.
    ensure!(
      self.update_instance.is_some(),
      "Only the installed viewer can hand off"
    );
    ensure!(
      !self.offscreen
        && process_id == std::process::id()
        && build == crate::BUILD
        && token == self.model.status.token,
      "The running session changed"
    );
    let path = self
      .workspace
      .as_deref()
      .context("Cannot save a fallback workspace")?;
    self.ready_to_leave()?;
    let server = self
      .server
      .as_ref()
      .context("No private agent connection")?;
    let reply = server
      .finish_request(|| -> Result<Value> {
        ensure!(
          self.work.status()?.token == token,
          "The working file changed"
        );
        crate::workspace::save_update(path, self, self.preferences(), replacement)
      })?
      .context("An agent operation is in progress")?;
    self.workspace = None;
    self.transport.stop();
    Ok(reply)
  }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn handoff_requires_a_different_signed_release_in_the_same_slot() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let app = dir.path().join("Viewer.app");
    std::fs::create_dir_all(app.join("Contents"))?;
    assert!(verify_bundle(&app, crate::BUILD).is_err());
    assert!(verify_bundle(&app, "abcdef123456-dirty").is_err());
    let plist = app.join("Contents/Info.plist");
    let replacement = "abcdef123456";
    for (id, label) in [
      ("another.app", replacement),
      ("dev.clipreview.editor.v2", "111222333444"),
      ("dev.clipreview.editor.v2", replacement),
    ] {
      std::fs::write(
        &plist,
        serde_json::to_vec(&json!({
          "CFBundleIdentifier":id,"CFBundleExecutable":"clip-review-v2",
          "ClipReviewBuild":label
        }))?,
      )?;
      assert!(verify_bundle(&app, replacement).is_err());
    }
    Ok(())
  }
}
