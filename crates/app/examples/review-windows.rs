//! Build and review the native Windows application from the workspace.
//! Run with --check for an isolated production check, --wait to supervise.
#![deny(unsafe_code)]

#[cfg(windows)]
#[path = "../src/installation.rs"]
mod installation;
#[cfg(windows)]
mod windows;

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
  windows::run()
}

#[cfg(not(windows))]
fn main() {
  eprintln!("Run review-windows on the Windows host.");
}
