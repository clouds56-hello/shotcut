//! Bounded .cube reader. Tables are addressed by basename below the configured
//! LUT directory. Neither the agent nor an edit can select an arbitrary path.
use rustix::fs::{Mode, OFlags, open, openat};
use std::{
  fs::{self, File, Metadata},
  io::{BufRead, BufReader, Read},
  os::unix::fs::MetadataExt,
  path::{Path, PathBuf},
};

const MAX_BYTES: u64 = 32 * 1024 * 1024;

pub(crate) fn validate_name(name: &str) -> Result<(), String> {
  if name.len() > 255
    || name.starts_with('.')
    || name.contains(['/', '\\', ':'])
    || name.chars().any(char::is_control)
    || !Path::new(name)
      .extension()
      .is_some_and(|ext| ext.eq_ignore_ascii_case("cube"))
  {
    return Err("Use the basename of a .cube file in the LUT directory.".into());
  }
  Ok(())
}

pub fn lut_path(dir: &Path, name: &str) -> Result<PathBuf, String> {
  validate_name(name)?;
  let path = dir.join(name);
  if !dir.symlink_metadata().is_ok_and(|m| m.is_dir())
    || !path
      .symlink_metadata()
      .is_ok_and(|m| m.is_file() && m.len() <= MAX_BYTES)
  {
    return Err("Expected a regular LUT file of up to 32 MiB in the LUT directory.".into());
  }
  Ok(path)
}

pub(super) struct Cube {
  name: PathBuf,
  stamp: Metadata,
  pub(super) size: usize,
  pub(super) min: [f32; 3],
  pub(super) max: [f32; 3],
  pub(super) rgba: Vec<[f32; 4]>,
}

impl Cube {
  pub(super) fn current(&self, path: &Path) -> bool {
    path == self.name
      && fs::symlink_metadata(path).is_ok_and(|m| {
        m.is_file()
          && m.dev() == self.stamp.dev()
          && m.ino() == self.stamp.ino()
          && m.len() == self.stamp.len()
          && m.ctime() == self.stamp.ctime()
          && m.ctime_nsec() == self.stamp.ctime_nsec()
      })
  }

  pub(super) fn load(dir: &Path, name: &str) -> Result<Self, String> {
    let path = lut_path(dir, name)?;
    let error = "Could not read LUT.";
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW;
    let root = open(dir, flags | OFlags::DIRECTORY, Mode::empty()).map_err(|_| error)?;
    let file =
      File::from(openat(&root, name, flags | OFlags::NONBLOCK, Mode::empty()).map_err(|_| error)?);
    let stamp = file.metadata().map_err(|_| error)?;
    if !stamp.is_file() || stamp.len() > MAX_BYTES {
      return Err(error.into());
    }
    let mut cube = Self {
      name: path,
      stamp,
      size: 0,
      min: [0.; 3],
      max: [1.; 3],
      rgba: Vec::new(),
    };
    let mut has_min = false;
    let mut has_max = false;
    let mut bytes = BufReader::new(file.take(MAX_BYTES + 1));
    let mut raw = String::new();
    loop {
      raw.clear();
      if bytes.read_line(&mut raw).map_err(|_| error)? == 0 {
        break;
      }
      let line = raw
        .split('#')
        .next()
        .unwrap_or_default()
        .trim_start_matches('\u{feff}')
        .trim();
      let mut tokens = line.split_whitespace();
      let Some(head) = tokens.next() else { continue };
      let before_data = cube.rgba.is_empty();
      match head {
        "TITLE" if before_data => continue,
        "LUT_3D_SIZE" if cube.size == 0 => {
          let size: usize = tokens
            .next()
            .and_then(|s| s.parse().ok())
            .ok_or("Invalid 3D LUT size.")?;
          if !(2..=65).contains(&size) || tokens.next().is_some() {
            return Err("Use a 3D cube with a side length of 2–65.".into());
          }
          cube.size = size;
          cube.rgba.reserve_exact(size.pow(3));
        }
        "DOMAIN_MIN" if before_data && !has_min => {
          cube.min = numbers(tokens)?;
          has_min = true
        }
        "DOMAIN_MAX" if before_data && !has_max => {
          cube.max = numbers(tokens)?;
          has_max = true
        }
        "LUT_3D_INPUT_RANGE" if before_data && !has_min && !has_max => {
          let [lo, hi] = numbers(tokens)?;
          cube.min = [lo; 3];
          cube.max = [hi; 3];
          has_min = true;
          has_max = true;
        }
        _ => {
          if cube.size == 0 || cube.rgba.len() >= cube.size.pow(3) {
            return Err("Expected one 3D cube with no extra rows.".into());
          }
          let [r, g, b] = numbers(line.split_whitespace())?;
          cube.rgba.push([r, g, b, 1.]);
        }
      }
    }
    if bytes.get_ref().limit() == 0 || cube.size == 0 || cube.rgba.len() != cube.size.pow(3) {
      return Err("The 3D LUT is missing samples or exceeds its size limit.".into());
    }
    for (lo, hi) in cube.min.into_iter().zip(cube.max) {
      if hi - lo < 1e-6 {
        return Err("Invalid 3D LUT input range.".into());
      }
    }
    Ok(cube)
  }
}

fn numbers<'a, const N: usize>(
  mut tokens: impl Iterator<Item = &'a str>,
) -> Result<[f32; N], String> {
  let mut values = [0.; N];
  for v in &mut values {
    *v = tokens
      .next()
      .and_then(|s| s.parse::<f32>().ok())
      .filter(|f| f.abs() <= 65504.)
      .ok_or("Expected finite numeric LUT values.")?;
  }
  if tokens.next().is_some() {
    return Err("Too many values in LUT row.".into());
  }
  Ok(values)
}
