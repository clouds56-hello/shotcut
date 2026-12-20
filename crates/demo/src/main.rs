use anyhow::{Result, bail};
use std::path::Path;

fn main() -> Result<()> {
  let args: Vec<_> = std::env::args_os().skip(1).collect();
  match args.as_slice() {
    [folder] if folder != "--composition" => review_demo::create(Path::new(folder))?,
    [option, folder] if option == "--composition" => {
      review_demo::create_composition(Path::new(folder))?
    }
    _ => bail!("usage: review-demo [--composition] NEW_DIRECTORY"),
  }
  println!("Created first-light.review, take.changes and their source media.");
  Ok(())
}
