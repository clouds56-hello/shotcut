//! Text is an editable input. Ordered effects are authored in the space of
//! an already filmed shot or the entire sequence after its joins.
use crate::{Error, Id, Key, Layer, Plane, Size, Time, invalid};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Title {
  pub text: String,
  pub size: Size,
  /// PostScript face name. Shaping and fallback for missing glyphs happen
  /// per line. The native renderer rejects unavailable base faces.
  #[serde(default = "default_font")]
  pub font: String,
  /// Maximum em size in title pixels. A long line shrinks the whole block.
  pub font_size: f64,
  #[serde(default = "white")]
  pub color: [f64; 4],
  #[serde(default)]
  pub align: Alignment,
  #[serde(default = "default_leading")]
  pub line_height: f64,
  /// Additional spacing in title pixels.
  #[serde(default)]
  pub tracking: f64,
}

fn default_font() -> String {
  "HelveticaNeue-Bold".into()
}

fn white() -> [f64; 4] {
  [1.; 4]
}

fn default_leading() -> f64 {
  1.2
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Alignment {
  Left,
  #[default]
  Center,
  Right,
}

impl Title {
  pub fn validate(&self, id: &Id) -> Result<(), Error> {
    if self.text.trim().is_empty()
      || self.text.len() > 16_384
      || self.text.split('\n').count() > 64
      || self.text.chars().any(|c| c.is_control() && c != '\n')
    {
      return Err(invalid(
        id,
        "a title needs 1 to 64 lines of printable text up to 16 KiB",
      ));
    }
    if self.font.trim().is_empty()
      || self.font.len() > 256
      || self.font.chars().any(char::is_control)
    {
      return Err(invalid(id, "expected a PostScript font name"));
    }
    let size = self.size;
    if !(4..=8192).contains(&size.width)
      || !(4..=8192).contains(&size.height)
      || u64::from(size.width) * u64::from(size.height) > 16 * 1024 * 1024
    {
      return Err(invalid(
        id,
        "a title needs a canvas of 4 to 8192 pixels per side and at most 16 megapixels",
      ));
    }
    if !(1.0..=4096.).contains(&self.font_size)
      || !(0.5..=8.).contains(&self.line_height)
      || !(-0.25 * self.font_size..=4. * self.font_size).contains(&self.tracking)
    {
      return Err(invalid(id, "title font size or spacing out of range"));
    }
    if !self.color.iter().all(|c| (0.0..=1.0).contains(c)) {
      return Err(invalid(
        id,
        "expected straight sRGB and alpha between zero and one",
      ));
    }
    Ok(())
  }
}

/// A scalar post control uses its owner's clock. Filmed inputs therefore
/// keep their own timing through trims, freezes and repeated placements.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum PostValue {
  Constant(f64),
  Curve { keys: std::sync::Arc<[Key]> },
}

impl From<f64> for PostValue {
  fn from(value: f64) -> Self {
    Self::Constant(value)
  }
}

impl PostValue {
  pub fn at(&self, at: Time) -> f64 {
    match self {
      Self::Constant(x) => *x,
      Self::Curve { keys } => Key::sample(keys, at).unwrap_or_default(),
    }
  }

  pub(crate) fn valid(&self, duration: Time, range: std::ops::RangeInclusive<f64>) -> bool {
    match self {
      Self::Constant(x) => range.contains(x),
      Self::Curve { keys } => Key::in_range(keys, duration, range),
    }
  }

  pub fn keys(&self) -> &[Key] {
    match self {
      Self::Constant(_) => &[],
      Self::Curve { keys } => keys,
    }
  }
}

/// The evaluator substitutes an active plane for each timed overlay. Film
/// passes cannot consult the original document or its untrimmed clocks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Effect<L = Layer, T = Id, V = PostValue> {
  Grade { id: Id, grade: Box<crate::Grade<T>> },
  Exposure { stops: V },
  Saturation { amount: V },
  Contrast { amount: V },
  Blur { sigma: V },
  Overlay { layer: Box<L> },
}

impl<L, T, V> Effect<L, T, V> {
  pub fn grade(&self) -> Option<(&Id, &crate::Grade<T>)> {
    match self {
      Self::Grade { id, grade } => Some((id, grade)),
      _ => None,
    }
  }
  pub fn overlay(&self) -> Option<&L> {
    match self {
      Self::Overlay { layer } => Some(layer),
      _ => None,
    }
  }
}

pub type ResolvedEffect = Effect<Plane, crate::Sample, f64>;

impl crate::Object {
  pub fn post(&self) -> &[Effect] {
    match self {
      Self::Shot(shot) => &shot.post,
      Self::Sequence(seq) => &seq.post,
      _ => &[],
    }
  }

  pub fn grade(&self, id: &Id) -> Option<&crate::Grade> {
    self
      .post()
      .iter()
      .filter_map(Effect::grade)
      .find(|(name, _)| *name == id)
      .map(|(_, g)| g)
  }

  pub fn layer(&self, id: &Id) -> Option<&Layer> {
    match self {
      Self::Scene2D(scene) | Self::Scene3D(crate::Scene3D { stage: scene, .. }) => {
        scene.layers.iter().find(|l| &l.id == id)
      }
      _ => self
        .post()
        .iter()
        .filter_map(Effect::overlay)
        .find(|l| &l.id == id),
    }
  }

  pub(crate) fn layer_mut(&mut self, id: &Id) -> Option<&mut Layer> {
    let post = match self {
      Self::Scene2D(scene) | Self::Scene3D(crate::Scene3D { stage: scene, .. }) => {
        return scene.layers.iter_mut().find(|l| &l.id == id);
      }
      Self::Shot(shot) => &mut shot.post,
      Self::Sequence(seq) => &mut seq.post,
      _ => return None,
    };
    post.iter_mut().find_map(|effect| match effect {
      Effect::Overlay { layer } if &layer.id == id => Some(layer.as_mut()),
      _ => None,
    })
  }
}
