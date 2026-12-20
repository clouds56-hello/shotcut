//! A placed rig needs the artwork and motion, independently of the
//! comparison movie and the original study directory.
use super::*;
use crate::scene::{Animation, assets};
use std::collections::BTreeMap;

#[derive(Deserialize, Serialize)]
struct Frozen {
  shot: Shot,
  entry: Entry,
}

impl Shot {
  pub fn freeze(&self, root: &Path, settings: Option<&Draw>) -> Result<Animation> {
    let mut shot: Shot = serde_json::from_value(serde_json::to_value(self)?)?;
    let mut images = vec![];
    for layer in &mut shot.layers {
      let hash = assets::put(root, &read(&layer.file, 32 << 20)?, "png")?;
      layer.file = format!("{hash}.png").into();
      images.push(hash);
    }
    let entry: Entry = serde_json::from_value(serde_json::json!({
      "id":self.id, "label":self.label, "reference_size":self.reference_size,
      "reference":"", "scene":"", "parameters": self.parameters,
      "meshes": self.layers.iter().filter_map(|l|l.mesh.as_ref()).collect::<Vec<_>>()
    }))?;
    let bytes = serde_json::to_vec(&Frozen { shot, entry })?;
    let mut asset = Animation {
      id: self.id.clone(),
      label: self.label.clone(),
      manifest: assets::put(root, &bytes, "json")?,
      images,
      frames: self.frames,
      fps: self.rate,
      strengths: BTreeMap::new(),
      hidden: vec![],
      solo: None,
    };
    if let Some(d) = settings {
      self.copy_controls(d, &mut asset)
    }
    Ok(asset)
  }

  /// Decode the controls against an already verified rig. Review uses this
  /// same mapping when a placement changes while its artwork is open.
  pub(crate) fn animation_controls(&self, a: &Animation) -> Result<Draw> {
    let mut draw = self.draw(0);
    for (id, strength) in &a.strengths {
      let index = self
        .parameters
        .iter()
        .position(|p| p.id == *id)
        .context("Unknown motion parameter.")?;
      ensure!((0.0..=2.).contains(strength), "Invalid animation strength.");
      draw.strengths[index] = *strength;
    }
    let index = |id: &str| {
      self
        .layers
        .iter()
        .position(|p| p.id == id)
        .context("Unknown artwork layer.")
    };
    for id in &a.hidden {
      draw.visible[index(id)?] = false;
    }
    draw.solo = a.solo.as_deref().map(index).transpose()?;
    Ok(draw)
  }

  pub(crate) fn copy_controls(&self, d: &Draw, asset: &mut Animation) {
    asset.strengths = self
      .parameters
      .iter()
      .zip(&d.strengths)
      .map(|(p, s)| (p.id.clone(), *s))
      .collect();
    asset.hidden = self
      .layers
      .iter()
      .zip(&d.visible)
      .filter(|(_, v)| !**v)
      .map(|(l, _)| l.id.clone())
      .collect();
    asset.solo = d.solo.map(|i| self.layers[i].id.clone());
  }

  /// Only the comparison movie comes from the study. The editable rig and
  /// artwork always come from the exact animation frozen into the sequence.
  pub(crate) fn link_reference(&mut self, s: &Shot) -> bool {
    if s.id != self.id
      || s.rate != self.rate
      || s.frames != self.frames
      || s.start_frame != self.start_frame
      || s.reference_size != self.reference_size
    {
      return false;
    }
    self.reference = s.reference.clone();
    true
  }
}

pub(crate) struct Animator {
  shot: Shot,
  draw: Draw,
  device: device::Device,
}

// A loader can prepare a placement, but only the owner of its playback
// renderer starts the device and selects a frame.
pub(crate) struct Prepared {
  shot: Shot,
  draw: Draw,
  atlas: device::Atlas,
}

impl Prepared {
  pub fn load(dir: &Path, a: &Animation, stop: &std::sync::atomic::AtomicBool) -> Result<Self> {
    let (shot, draw) = Animator::validate(dir, a)?;
    let atlas = device::Atlas::prepare(&shot, stop)?;
    Ok(Self { shot, draw, atlas })
  }

  pub fn start(mut self, width: u32) -> Result<Animator> {
    self.shot.match_width(width);
    let device = device::Device::prepared(&self.shot, self.atlas)?;
    Ok(Animator {
      shot: self.shot,
      draw: self.draw,
      device,
    })
  }
}

impl Shot {
  fn match_width(&mut self, width: u32) {
    let [w, h] = self.size;
    let scale = (width as f64 / w as f64).min(1.).min(4096. / h as f64);
    self.reference_size = [w, h].map(|x| (x as f64 * scale).round().max(1.) as u32);
  }
}

impl Animator {
  pub fn validate(dir: &Path, a: &Animation) -> Result<(Shot, Draw)> {
    let path = assets::path(dir, &a.manifest, "json")?;
    let Frozen { mut shot, entry } = serde_json::from_slice(&read(&path, 16 << 20)?)?;
    ensure!(
      entry.id == a.id
        && shot.id == a.id
        && shot.frames == a.frames
        && shot.rate == a.fps
        && shot.layers.len() == a.images.len(),
      "Animation timing or identity changed."
    );
    for (l, hash) in shot.layers.iter().zip(&a.images) {
      ensure!(
        l.file == Path::new(&format!("{hash}.png")),
        "Mismatched animation resources."
      );
    }
    shot.reference_size = entry.reference_size;
    shot.validate(&dir.canonicalize()?, entry)?;
    let draw = shot.animation_controls(a)?;
    Ok((shot, draw))
  }

  pub fn new(dir: &Path, a: &Animation, width: u32) -> Result<Self> {
    let (mut shot, draw) = Self::validate(dir, a)?;
    shot.match_width(width);
    let device = device::Device::load(&shot)?;
    Ok(Self { shot, draw, device })
  }

  pub fn texture_bytes(&self) -> usize {
    self.device.texture_bytes()
  }

  pub fn render(&mut self, ms: f64) -> Result<crate::render::Frame> {
    self.draw.frame = (crate::render::clock::frame_at_rate(ms as u64, self.shot.rate as u64)
      as usize)
      .min(self.shot.frames - 1);
    self.device.render_alpha(&self.shot, &self.draw, true)
  }
}
