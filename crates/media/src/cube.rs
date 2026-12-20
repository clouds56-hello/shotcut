//! V1's bounded .cube grammar, separated from the old LUT directory.
//! V2 resolves paths and verifies originals through the shared media root.
use crate::identity::Stamp;
use anyhow::{Context, Result, bail, ensure};
use review_core::CubeInfo;
use std::{
  fs::File,
  io::{BufRead, BufReader, Read},
  path::Path,
};

const MAX_BYTES: u64 = CubeInfo::MAX_BYTES;
const MAX_LINE: usize = 64 * 1024;

pub(crate) struct Cube {
  pub info: CubeInfo,
  pub values: Vec<[f32; 4]>,
}

pub fn supported(path: &Path) -> bool {
  path
    .extension()
    .is_some_and(|s| s.eq_ignore_ascii_case("cube"))
}

fn numbers<'a, const N: usize>(mut tokens: impl Iterator<Item = &'a str>) -> Result<[f32; N]> {
  let mut values = [0.; N];
  for v in &mut values {
    *v = tokens
      .next()
      .and_then(|s| s.parse::<f32>().ok())
      .filter(|v| v.abs() <= 65504.)
      .context("expected finite numeric LUT values")?;
  }
  ensure!(tokens.next().is_none(), "too many values in LUT row");
  Ok(values)
}

impl Cube {
  pub(crate) fn open(path: &Path, stamp: Stamp) -> Result<Self> {
    let file = File::open(path)?;
    ensure!(
      file.metadata()?.len() <= MAX_BYTES && stamp == Stamp::from(file.metadata()?),
      "expected a stable color table up to 32 MiB"
    );
    let cube = Self::read(&file)?;
    ensure!(
      stamp == Stamp::from(file.metadata()?) && stamp == Stamp::from(path.metadata()?),
      "color table changed while reading"
    );
    Ok(cube)
  }

  fn read(input: impl Read) -> Result<Self> {
    let mut info = CubeInfo {
      edge: 0,
      min: [0.; 3],
      max: [1.; 3],
    };
    let mut values = vec![];
    let mut has_min = false;
    let mut has_max = false;
    let mut title = false;
    let mut reader = BufReader::new(input.take(MAX_BYTES + 1));
    let mut raw = String::new();
    let mut number = 0;
    loop {
      raw.clear();
      let bytes = reader
        .by_ref()
        .take(MAX_LINE as u64 + 1)
        .read_line(&mut raw)?;
      if bytes == 0 {
        break;
      }
      number += 1;
      ensure!(
        bytes <= MAX_LINE,
        "color table line {number} exceeds 64 KiB"
      );
      let line = raw
        .split('#')
        .next()
        .unwrap_or_default()
        .trim_start_matches('\u{feff}')
        .trim();
      let mut tokens = line.split_whitespace();
      let Some(head) = tokens.next() else { continue };
      let before_data = values.is_empty();
      let context = || format!("color table line {number}");
      match head {
        "TITLE" if before_data && !title => {
          title = true;
        }
        "LUT_3D_SIZE" if info.edge == 0 => {
          let edge = tokens
            .next()
            .and_then(|s| s.parse::<u32>().ok())
            .context("invalid 3D LUT size")?;
          ensure!(
            (2..=65).contains(&edge) && tokens.next().is_none(),
            "use a 3D cube with a side length of 2–65"
          );
          info.edge = edge;
          values.reserve_exact(edge.pow(3) as usize);
        }
        "DOMAIN_MIN" if before_data && !has_min => {
          info.min = numbers(tokens).with_context(context)?;
          has_min = true;
        }
        "DOMAIN_MAX" if before_data && !has_max => {
          info.max = numbers(tokens).with_context(context)?;
          has_max = true;
        }
        "LUT_3D_INPUT_RANGE" if before_data && !has_min && !has_max => {
          let [lo, hi] = numbers(tokens).with_context(context)?;
          info.min = [lo; 3];
          info.max = [hi; 3];
          has_min = true;
          has_max = true;
        }
        "LUT_1D_SIZE" | "LUT_1D_INPUT_RANGE" => bail!("only 3D color tables are supported"),
        _ => {
          ensure!(
            info.edge != 0 && values.len() < info.edge.pow(3) as usize,
            "expected one 3D cube with no extra rows at line {number}"
          );
          let [r, g, b] = numbers(line.split_whitespace()).with_context(context)?;
          values.push([r, g, b, 1.]);
        }
      }
    }
    ensure!(
      reader.get_ref().limit() != 0 && info.edge != 0 && values.len() == info.edge.pow(3) as usize,
      "missing color samples or table exceeds its size limit"
    );
    ensure!(info.valid(), "invalid 3D LUT input domain");
    Ok(Self { info, values })
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  const SMALL: &str = "LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1";
  #[test]
  fn domain_syntax_comments_and_rgb_order() -> Result<()> {
    let file = format!(
      "\u{feff}TITLE \"Sky\" # header\r\n\nDOMAIN_MIN -1 0 .03\nDOMAIN_MAX 2 1 0.96\n{SMALL} # end"
    );
    let cube = Cube::read(file.as_bytes())?;
    assert_eq!(
      cube.info,
      CubeInfo {
        edge: 2,
        min: [-1., 0., 0.03],
        max: [2., 1., 0.96]
      }
    );
    assert_eq!(cube.values[1], [1., 0., 0., 1.]);
    assert_eq!(cube.values[4], [0., 0., 1., 1.]);
    let alternate = format!("LUT_3D_INPUT_RANGE -0.2 1.1\n{SMALL}");
    let cube = Cube::read(alternate.as_bytes())?;
    assert_eq!(cube.info.min, [-0.2; 3]);
    assert_eq!(cube.info.max, [1.1; 3]);
    Ok(())
  }

  #[test]
  fn reject_ambiguous_domains_bad_numbers_unbounded_tables_and_mixed_dimensions() {
    for file in [
      format!("DOMAIN_MAX 1 0 1\n{SMALL}"),
      format!("DOMAIN_MIN 0 0 0\nLUT_3D_INPUT_RANGE 0 1\n{SMALL}"),
      format!("DOMAIN_MAX 1 1 1\nDOMAIN_MAX 2 2 2\n{SMALL}"),
      format!("LUT_1D_SIZE 4\n{SMALL}"),
      format!("LUT_3D_SIZE 2\n{SMALL}"),
      format!("#{}\n{SMALL}", "x".repeat(MAX_LINE)),
      SMALL.replace("SIZE 2", "SIZE 66"),
      SMALL.replace("0 0 0", "1 2 3 4"),
      SMALL.replace("1 0 1", "NaN 0 1"),
      SMALL.replace("1 0 1", "1e400 0 1"),
      SMALL.replace("1 0 1", ""),
      format!("{SMALL}\n0 1 0"),
    ] {
      assert!(Cube::read(file.as_bytes()).is_err());
    }
  }
}
