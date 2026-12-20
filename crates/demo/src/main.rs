use anyhow::{Context, Result};
fn main() -> Result<()> {
  let folder = std::env::args_os()
    .nth(1)
    .context("pass an unused output directory")?;
  review_demo::create(std::path::Path::new(&folder))?;
  println!("Created first-light.review, take.changes and their source media.");
  Ok(())
}
