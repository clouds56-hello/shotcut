use anyhow::{Result, bail};
use std::path::Path;

fn main() -> Result<()> {
  let args: Vec<_> = std::env::args_os().skip(1).collect();
  match args.as_slice() {
    [folder] if !folder.to_string_lossy().starts_with("--") => {
      review_demo::create(Path::new(folder))?
    }
    [option, folder] if option == "--composition" => {
      review_demo::create_composition(Path::new(folder))?
    }
    [option, folder] if option == "--color" => review_demo::create_color(Path::new(folder))?,
    [option, folder] if option == "--mix" => review_demo::create_mix(Path::new(folder))?,
    [option, folder] if option == "--tempo" => review_demo::create_tempo(Path::new(folder))?,
    [option, folder] if option == "--motion" => review_demo::create_motion(Path::new(folder))?,
    [option, folder] if option == "--spatial" => review_demo::create_spatial(Path::new(folder))?,
    _ => bail!(
      "usage: review-demo [--composition | --motion | --spatial | --tempo | --mix | --color] NEW_DIRECTORY"
    ),
  }
  println!("Created first-light.review, take.changes and their source media.");
  Ok(())
}
