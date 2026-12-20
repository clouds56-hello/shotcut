//! A mark can use a rectangle of another part's grid. Both textures sample
//! the same posed vertices even when their PNG sizes and lighting differ.
use super::*;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Surface {
  layer: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  cells: Option<[usize; 4]>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  opacity: Option<Opacity>,
  #[serde(skip)]
  binding: Option<Binding>,
}

#[derive(Deserialize, Serialize)]
#[serde(untagged)]
enum Opacity {
  Constant(f32),
  Curve(Vec<f32>),
}

// Resolved once on either study load or pin reload. Only the attachment
// itself is serialized. A surface never duplicates its deformation targets.
struct Binding {
  slot: usize,
  rect: [usize; 4],
  deformable: bool,
  controls: Vec<usize>,
  keys: Vec<Key>,
}

impl Surface {
  fn resolve(&self, layers: &[Layer]) -> Result<Binding> {
    let (slot, source) = layers
      .iter()
      .enumerate()
      .find(|(_, l)| l.id == self.layer)
      .context("Unknown surface layer.")?;
    ensure!(
      source.surface.is_none(),
      "Attach artwork to an independent layer."
    );
    let [w, h] = source.grid().unwrap_or([1, 1]);
    let rect = self.cells.unwrap_or([0, 0, w, h]);
    let [x, y, cols, rows] = rect;
    ensure!(
      x < w && y < h && (1..=w - x).contains(&cols) && (1..=h - y).contains(&rows),
      "Surface cells must be a nonempty rectangle inside the grid."
    );
    let controls = source
      .mesh
      .iter()
      .flat_map(|m| &m.targets)
      .filter(|target| {
        (y..=y + rows).any(|row| {
          let start = row * (w + 1) + x;
          target.offsets[start..=start + cols]
            .iter()
            .any(|&v| v != [0., 0.])
        })
      })
      .map(|target| target.index)
      .collect();
    let mut keys = source.keys.clone();
    if let Some(opacity) = &self.opacity {
      if let Opacity::Curve(curve) = opacity {
        ensure!(
          curve.len() == keys.len(),
          "Expected one surface opacity per frame."
        );
      }
      for key in &mut keys {
        let v = match opacity {
          Opacity::Constant(value) => *value,
          Opacity::Curve(curve) => curve[key.frame],
        };
        ensure!(
          (0.0..=1.).contains(&v),
          "Surface opacity must be between zero and one."
        );
        key.opacity *= v;
      }
    }
    Ok(Binding {
      slot,
      rect,
      deformable: source.mesh.is_some(),
      controls,
      keys,
    })
  }
}

impl Shot {
  pub(super) fn bind_surfaces(&mut self) -> Result<()> {
    for i in 0..self.layers.len() {
      let layer = &self.layers[i];
      let Some(surface) = &layer.surface else {
        continue;
      };
      ensure!(
        self.schema_version >= 4,
        "Surface attachments require motion scene version 4."
      );
      ensure!(
        layer.mesh.is_none(),
        "Attached artwork uses its surface mesh."
      );
      let binding = surface
        .resolve(&self.layers)
        .with_context(|| format!("Invalid surface on {}.", layer.id))?;
      self.layers[i].surface.as_mut().unwrap().binding = Some(binding);
    }
    Ok(())
  }

  pub fn attachments(&self, slot: usize) -> impl Iterator<Item = usize> + '_ {
    self
      .layers
      .iter()
      .enumerate()
      .filter(move |(_, l)| l.support() == Some(slot))
      .map(|(i, _)| i)
  }
}

impl Layer {
  pub(super) fn valid_motion(&self, frames: usize) -> bool {
    if self.surface.is_some() {
      return self.anchor.is_none() && self.keys.is_empty();
    }
    self.anchor.is_some_and(|a| a.iter().all(|x| x.abs() < 1e6))
      && self.keys.len() == frames
      && self.keys.iter().enumerate().all(|(i, k)| {
        k.frame == i
          && (0.0..=1.).contains(&k.opacity)
          && k.degrees.abs() < 1e6
          && k.x.abs() < 1e6
          && k.y.abs() < 1e6
          && k.scale > 0.
          && k.scale < 1000.
      })
  }

  fn binding(&self) -> Option<&Binding> {
    self.surface.as_ref()?.binding.as_ref()
  }

  pub fn support(&self) -> Option<usize> {
    self.binding().map(|b| b.slot)
  }

  pub fn surface_cells(&self) -> Option<[usize; 4]> {
    self.binding().map(|b| b.rect)
  }

  pub(super) fn key(&self, frame: usize) -> &Key {
    match self.binding() {
      Some(b) => &b.keys[frame],
      None => &self.keys[frame],
    }
  }

  pub(super) fn surface_grid(&self) -> Option<[usize; 2]> {
    let b = self.binding()?;
    b.deformable.then_some([b.rect[2], b.rect[3]])
  }

  pub(super) fn follows(&self, parameter: usize) -> bool {
    self
      .binding()
      .is_some_and(|b| b.controls.contains(&parameter))
  }

  pub(super) fn geometry<'a>(&'a self, shot: &'a Shot) -> Geometry<'a> {
    let base = self.support().map_or(self, |i| &shot.layers[i]);
    let grid = base.grid().unwrap_or([1, 1]);
    let [x, y, w, h] = self.surface_cells().unwrap_or([0, 0, grid[0], grid[1]]);
    Geometry {
      mesh: base.mesh.as_ref(),
      grid,
      extent: [base.bounds.width as f32, base.bounds.height as f32],
      anchor: base.anchor.expect("validated independent layer"),
      offset: [x, y],
      cells: [w, h],
    }
  }
}

pub(super) struct Geometry<'a> {
  mesh: Option<&'a Mesh>,
  grid: [usize; 2],
  extent: [f32; 2],
  anchor: [f32; 2],
  offset: [usize; 2],
  pub(super) cells: [usize; 2],
}

impl Geometry<'_> {
  pub(super) fn point(
    &self,
    [col, row]: [usize; 2],
    shot: &Shot,
    request: &Draw,
    animated: bool,
  ) -> [f32; 2] {
    let [dx, dy] = if animated { [1, 1] } else { self.cells };
    let i = self.offset[0] + col * dx;
    let j = self.offset[1] + row * dy;
    let [w, h] = self.grid;
    // Use absolute cell numbers on both paths. Rescaling a second mesh
    // rounds positions differently at the coverage samples along a fold.
    let mut x = i as f32 / w as f32 * self.extent[0] - self.anchor[0];
    let mut y = j as f32 / h as f32 * self.extent[1] - self.anchor[1];
    if let Some(mesh) = self.mesh.filter(|_| animated) {
      let index = j * (w + 1) + i;
      for t in &mesh.targets {
        let [dx, dy] = t.offsets[index];
        let gain = request.strengths[t.index] * shot.parameters[t.index].samples[request.frame];
        x += gain * dx;
        y += gain * dy;
      }
    }
    [x, y]
  }
}
