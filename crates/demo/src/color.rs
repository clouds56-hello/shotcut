//! A small two-tone print table, shared by a filmed shot and the sequence.
//! The earlier checkpoints let reviewers isolate the changes around a cut.
use super::*;
use std::fmt::Write;

const TABLE: &str = "sunrise.cube";

fn sunrise(dir: &Path) -> Result<()> {
  const EDGE: usize = 17;
  let mut data = format!("TITLE \"Sunrise\"\nLUT_3D_SIZE {EDGE}\n");
  // .cube stores red fastest. The table works on encoded SDR values.
  for b in 0..EDGE {
    for g in 0..EDGE {
      for r in 0..EDGE {
        let [r, g, b] = [r, g, b].map(|v| v as f64 / (EDGE - 1) as f64);
        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let shadow = (1. - luma).powi(2);
        let light = luma * (1. - 0.64 * luma);
        let print = |value: f64| (value * 0.94 + 0.024).clamp(0., 1.);
        let red = print(r + 0.30 * light - 0.016 * shadow);
        let green = print(g + 0.034 * light + 0.042 * shadow);
        let blue = print(b - 0.22 * light + 0.16 * shadow);
        writeln!(data, "{red:.6} {green:.6} {blue:.6}")?;
      }
    }
  }
  fs::write(dir.join(TABLE), data)?;
  Ok(())
}

fn grade(owner: &str, name: &str, correction: Grade) -> Edit {
  Edit::InsertPost {
    id: id(owner),
    index: 0,
    effect: Box::new(Effect::Grade {
      id: id(name),
      grade: Box::new(correction),
    }),
  }
}

pub(super) fn build(dir: &Path, root: &MediaRoot) -> Result<Vec<Edit>> {
  sunrise(dir)?;
  let lookup = |amount| {
    Some(Lookup {
      source: id("sunrise"),
      space: TableSpace::Srgb,
      amount,
    })
  };
  Ok(vec![
    media(root, "sunrise", "Sunrise", TABLE)?,
    grade(
      "wide",
      "valley-air",
      Grade {
        exposure: -0.22,
        slope: [0.88, 0.99, 1.11],
        saturation: 0.9,
        lut: lookup(0.32),
        ..Default::default()
      },
    ),
    grade(
      "detail",
      "cabin",
      Grade {
        exposure: -0.12,
        contrast: 0.94,
        saturation: 0.92,
        slope: [0.99, 1.02, 1.07],
        ..Default::default()
      },
    ),
    grade(
      "film",
      "print",
      Grade {
        amount: 0.82,
        lut: lookup(0.9),
        ..Default::default()
      },
    ),
  ])
}
