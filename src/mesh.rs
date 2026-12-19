//! Local artwork, motion tracks and GPU-independent geometry. All mesh offsets
//! are relative to the unposed sprite, before the shot's camera transform.
mod asset;
mod device;
mod study;
pub(crate) use asset::Animator;
#[cfg(test)]
mod tests;
mod worker;
pub(crate) use device::Hit;
pub(crate) use worker::{Answer, Picture, Request, Worker};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
  collections::HashSet,
  fs,
  io::Read,
  path::{Component, Path, PathBuf},
};

#[derive(Deserialize, Serialize)]
struct Entry {
  id: String,
  label: String,
  scene: PathBuf,
  reference: PathBuf,
  reference_size: [u32; 2],
  parameters: Vec<Parameter>,
  meshes: Vec<Mesh>,
}

#[derive(Deserialize, Serialize)]
pub struct Parameter {
  pub id: String,
  pub label: String,
  pub samples: Vec<f32>,
}

#[derive(Deserialize, Serialize)]
struct Mesh {
  layer: String,
  grid: [usize; 2],
  targets: Vec<Target>,
}

#[derive(Deserialize, Serialize)]
struct Target {
  parameter: String,
  offsets: Vec<[f32; 2]>,
  #[serde(skip)]
  index: usize,
}

#[derive(Deserialize, Serialize)]
pub struct Layer {
  pub id: String,
  pub label: String,
  file: PathBuf,
  anchor: [f32; 2],
  bounds: Dimensions,
  #[serde(default)]
  screen: bool,
  keys: Vec<Key>,
  #[serde(skip)]
  mesh: Option<Mesh>,
}

#[derive(Deserialize, Serialize)]
struct Dimensions {
  width: u32,
  height: u32,
}

#[derive(Deserialize, Serialize)]
struct Key {
  frame: usize,
  x: f32,
  y: f32,
  degrees: f32,
  scale: f32,
  opacity: f32,
}

#[derive(Deserialize, Serialize)]
struct Focus {
  sigma: f32,
  hold_through: usize,
  clear_by: Option<usize>,
  soft_by: Option<usize>,
}

#[derive(Deserialize, Serialize)]
pub struct Shot {
  schema_version: u32,
  pub id: String,
  pub frames: usize,
  pub start_frame: usize,
  pub rate: usize,
  size: [u32; 2],
  order: String,
  focus: Option<Focus>,
  pub layers: Vec<Layer>,
  #[serde(skip)]
  pub label: String,
  #[serde(skip)]
  pub parameters: Vec<Parameter>,
  #[serde(skip)]
  reference: Option<Reference>,
  #[serde(skip)]
  reference_size: [u32; 2],
}

#[derive(Debug, Default, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
  Animated,
  #[default]
  Source,
  Rigid,
  Timeline,
}

/// A motion monitor setting, deliberately absent from saved animation controls.
#[derive(Debug, Default, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Backdrop {
  #[default]
  Dark,
  Light,
  Checkerboard,
  Alpha,
}

#[derive(Clone, PartialEq)]
pub struct Draw {
  pub shot: usize,
  pub frame: usize,
  pub mode: Mode,
  pub backdrop: Backdrop,
  pub wire: bool,
  pub strengths: Vec<f32>,
  pub visible: Vec<bool>,
  pub solo: Option<usize>,
}

pub struct Book {
  pub shots: Vec<Shot>,
}

#[derive(Clone)]
struct Reference {
  root: PathBuf,
  path: PathBuf,
}

impl Reference {
  fn new(root: &Path, path: &Path) -> Result<Self> {
    let source = Self {
      root: root.to_owned(),
      path: path.to_owned(),
    };
    // An absent movie can be restored while the study is open. Keep
    // rejecting unsafe paths and invalid resources at load time.
    if let Err(err) = source.resolve()
      && !err
        .downcast_ref::<std::io::Error>()
        .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    {
      return Err(err);
    }
    Ok(source)
  }

  fn resolve(&self) -> Result<PathBuf> {
    resolve(&self.root, &self.path, "mp4")
  }
}

fn read(path: &Path, limit: usize) -> Result<Vec<u8>> {
  let file = fs::File::open(path)?;
  ensure!(file.metadata()?.is_file(), "Expected a regular file.");
  let mut data = Vec::new();
  file.take(limit as u64 + 1).read_to_end(&mut data)?;
  ensure!(
    data.len() <= limit,
    "Motion resource exceeds its size limit."
  );
  Ok(data)
}

fn resolve(root: &Path, path: &Path, ext: &str) -> Result<PathBuf> {
  ensure!(
    path.components().all(|p| matches!(p, Component::Normal(_)))
      && path.extension().is_some_and(|x| x == ext),
    "Expected a relative {ext} resource."
  );
  let file = root
    .join(path)
    .canonicalize()
    .with_context(|| format!("Missing {ext} resource."))?;
  ensure!(
    file.starts_with(root) && file.is_file(),
    "Resource must stay inside the motion folder."
  );
  Ok(file)
}

fn identifier(id: &str) -> bool {
  !id.is_empty()
    && id.len() <= 80
    && id
      .bytes()
      .all(|x| x.is_ascii_alphanumeric() || matches!(x, b'_' | b'-'))
}

impl Shot {
  fn validate(&mut self, root: &Path, entry: Entry) -> Result<()> {
    let [w, h] = self.size;
    let [rw, rh] = self.reference_size;
    ensure!(
      self.schema_version == 1
        && self.id == entry.id
        && self.order == "back_to_front"
        && (1..=600).contains(&self.frames)
        && (1..=120).contains(&self.rate)
        && self.start_frame.checked_add(self.frames).is_some()
        && (1..=96).contains(&self.layers.len())
        && (1..=16).contains(&entry.parameters.len())
        && [w, h, rw, rh].iter().all(|x| (1..=8192).contains(x))
        && w * rh == rw * h
        && rw as usize * rh as usize * self.frames <= 64 * 1024 * 1024
        && rw * rh <= 4_194_304,
      "Invalid shot timing, geometry or resource budget."
    );
    if let Some(f) = &self.focus {
      ensure!(
        (0.0..=32.).contains(&f.sigma)
          && f
            .clear_by
            .xor(f.soft_by)
            .is_some_and(|end| end > f.hold_through),
        "Invalid focus change."
      );
    }
    self.label = entry.label;
    self.parameters = entry.parameters;
    let mut unique = HashSet::new();
    for p in &self.parameters {
      ensure!(
        identifier(&p.id)
          && unique.insert(p.id.clone())
          && p.samples.len() == self.frames
          && p.samples.iter().all(|x| x.abs() <= 1.),
        "Invalid motion parameter."
      );
    }
    unique.clear();
    let mut total = 0u64;
    for layer in &mut self.layers {
      let b = &layer.bounds;
      ensure!(
        identifier(&layer.id)
          && unique.insert(layer.id.clone())
          && (1..=8192).contains(&b.width)
          && (1..=8192).contains(&b.height)
          && layer.anchor.iter().all(|x| x.abs() < 1e6)
          && layer.keys.len() == self.frames
          && layer.keys.iter().enumerate().all(|(i, k)| k.frame == i
            && (0.0..=1.).contains(&k.opacity)
            && k.degrees.abs() < 1e6
            && k.x.abs() < 1e6
            && k.y.abs() < 1e6
            && k.scale > 0.
            && k.scale < 1000.),
        "Invalid layer or animation keys for {}.",
        layer.id
      );
      total += u64::from(b.width) * u64::from(b.height);
      layer.file = resolve(root, &layer.file, "png")?;
    }
    ensure!(
      total <= 48 * 1024 * 1024 && !entry.meshes.is_empty(),
      "Invalid artwork budget or missing meshes."
    );
    for mut mesh in entry.meshes {
      let l = self
        .layers
        .iter_mut()
        .find(|l| l.id == mesh.layer)
        .context("Unknown mesh layer.")?;
      ensure!(l.mesh.is_none(), "Duplicate mesh.");
      mesh.bind(&self.parameters)?;
      l.mesh = Some(mesh);
    }
    for i in 0..self.parameters.len() {
      ensure!(
        self.layers.iter().any(|l| l
          .mesh
          .as_ref()
          .is_some_and(|m| m.targets.iter().any(|t| t.index == i))),
        "Unused parameter."
      );
    }
    Ok(())
  }

  pub fn reference_size(&self) -> [u32; 2] {
    self.reference_size
  }

  fn preview_size(&self) -> [u32; 2] {
    // Tiny reference proxies are useful for scrubbing. Retain the detail
    // in the original sprites up to a full HD surface when inspecting them.
    let [w, h] = self.size;
    let scale = (1920. * 1080. / (w * h) as f64).sqrt().min(1.);
    let size = self.size.map(|n| (n as f64 * scale).round().max(1.) as u32);
    if size[0] > self.reference_size[0] {
      size
    } else {
      self.reference_size
    }
  }

  /// Clipped bounds of the posed grid in the motion picture. Transparent
  /// padding in a sprite remains part of its grid when inspecting a rig.
  pub fn part_bounds(&self, slot: usize, draw: &Draw) -> Option<[f32; 4]> {
    let layer = self.layers.get(slot)?;
    if !layer.active(slot, draw) {
      return None;
    }
    let (_, nodes) = layer.nodes(self, draw, true);
    let [l, t, r, b] = nodes.into_iter().fold(
      [1_f32, 1_f32, 0_f32, 0_f32],
      |[l, t, r, b], [x, y, _, _]| [l.min(x), t.min(y), r.max(x), b.max(y)],
    );
    let bounds = [l, t, r, b].map(|v| v.clamp(0., 1.));
    (bounds[0] < bounds[2] && bounds[1] < bounds[3]).then_some(bounds)
  }

  pub fn draw(&self, index: usize) -> Draw {
    Draw {
      shot: index,
      frame: 0,
      mode: Mode::default(),
      backdrop: Backdrop::default(),
      wire: false,
      strengths: vec![1.; self.parameters.len()],
      visible: vec![true; self.layers.len()],
      solo: None,
    }
  }

  fn blur(&self, frame: usize, render_width: u32) -> f32 {
    let Some(f) = &self.focus else { return 0. };
    let end = f.clear_by.or(f.soft_by).unwrap();
    let fraction =
      (frame.saturating_sub(f.hold_through) as f32 / (end - f.hold_through) as f32).min(1.);
    let amount = if f.clear_by.is_some() {
      1. - fraction
    } else {
      fraction
    };
    amount * f.sigma * render_width as f32 / self.size[0] as f32
  }
}

impl Mesh {
  fn bind(&mut self, parameters: &[Parameter]) -> Result<()> {
    let [x, y] = self.grid;
    ensure!(
      (1..=32).contains(&x) && (1..=32).contains(&y) && !self.targets.is_empty(),
      "Invalid mesh grid."
    );
    let mut used = HashSet::new();
    for t in &mut self.targets {
      t.index = parameters
        .iter()
        .position(|p| p.id == t.parameter)
        .context("Unknown mesh parameter.")?;
      ensure!(
        used.insert(t.index)
          && t.offsets.len() == (x + 1) * (y + 1)
          && t.offsets.iter().flatten().all(|d| d.abs() <= 8192.),
        "Invalid vertex offsets."
      );
    }
    Ok(())
  }
}

/// Local sprite values, before the scene camera and mesh offsets.
#[derive(Clone, Copy, Serialize)]
pub struct PartPose {
  pub size: [u32; 2],
  pub position: [f32; 2],
  pub degrees: f32,
  pub scale: f32,
  pub opacity: f32,
}

impl Layer {
  pub fn pose(&self, frame: usize) -> PartPose {
    let k = &self.keys[frame];
    PartPose {
      size: [self.bounds.width, self.bounds.height],
      position: [k.x, k.y],
      degrees: k.degrees,
      scale: k.scale,
      opacity: k.opacity,
    }
  }

  pub fn grid(&self) -> Option<[usize; 2]> {
    self.mesh.as_ref().map(|m| m.grid)
  }

  pub fn driven_by(&self, parameter: usize) -> bool {
    self
      .mesh
      .as_ref()
      .is_some_and(|mesh| mesh.targets.iter().any(|target| target.index == parameter))
  }

  fn active(&self, slot: usize, draw: &Draw) -> bool {
    draw.solo.map_or(draw.visible[slot], |i| i == slot) && self.keys[draw.frame].opacity > 0.
  }

  // Framing and drawing must agree on the deformed extent. A mesh node
  // can move past every corner of its original sprite.
  fn nodes(&self, shot: &Shot, request: &Draw, animated: bool) -> ([usize; 2], Vec<[f32; 4]>) {
    let key = &self.keys[request.frame];
    let (sin, cos) = key.degrees.to_radians().sin_cos();
    let mesh = self.mesh.as_ref().filter(|_| animated);
    let [cols, rows] = mesh.map_or([1, 1], |m| m.grid);
    let mut nodes = Vec::with_capacity((cols + 1) * (rows + 1));
    let [width, height] = shot.size.map(|x| x as f32);
    for row in 0..=rows {
      for col in 0..=cols {
        let u = col as f32 / cols as f32;
        let v = row as f32 / rows as f32;
        let mut x = u * self.bounds.width as f32 - self.anchor[0];
        let mut y = v * self.bounds.height as f32 - self.anchor[1];
        if let Some(mesh) = mesh {
          for t in &mesh.targets {
            let [dx, dy] = t.offsets[nodes.len()];
            let gain = request.strengths[t.index] * shot.parameters[t.index].samples[request.frame];
            x += gain * dx;
            y += gain * dy;
          }
        }
        nodes.push([
          (key.x + (cos * x - sin * y) * key.scale) / width,
          (key.y + (sin * x + cos * y) * key.scale) / height,
          u,
          v,
        ]);
      }
    }
    ([cols, rows], nodes)
  }

  fn vertices(&self, shot: &Shot, request: &Draw, animated: bool, output: &mut Vec<[f32; 4]>) {
    let ([cols, rows], nodes) = self.nodes(shot, request, animated);
    for row in 0..rows {
      for col in 0..cols {
        let a = row * (cols + 1) + col;
        let b = a + cols + 1;
        output.extend([a, a + 1, b, b, a + 1, b + 1].map(|i| nodes[i]));
      }
    }
  }
}
