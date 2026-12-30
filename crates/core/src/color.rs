//! A grade belongs to one point in an ordered shot or sequence post stack.
//! Table files remain ordinary project media with portable folder identities.
use crate::{Error, Id, Key, Media, MediaKind, Object, Project, Sample, Time, invalid};
use serde::{Deserialize, Serialize};

/// The independent axes of a bounded RGB .cube table. The fastest axis is red.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CubeInfo {
  pub edge: u32,
  pub min: [f32; 3],
  pub max: [f32; 3],
}

impl CubeInfo {
  pub const MAX_BYTES: u64 = 32 * 1024 * 1024;
  pub fn valid(self) -> bool {
    (2..=65).contains(&self.edge)
      && self
        .min
        .into_iter()
        .zip(self.max)
        .all(|(lo, hi)| lo.abs() <= 65504. && hi.abs() <= 65504. && hi - lo >= 1e-6)
  }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TableSpace {
  #[default]
  Srgb,
  Linear,
}

/// Working values for this pass. Its final mix and table strength remain
/// scene-linear regardless of the layer blending space.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradeSpace {
  #[default]
  Linear,
  Display,
}

impl GradeSpace {
  fn is_linear(&self) -> bool {
    *self == Self::Linear
  }
}

fn inactive(value: &f64) -> bool {
  *value == 0.
}

fn full() -> f64 {
  1.
}
fn neutral() -> [f64; 3] {
  [1.; 3]
}
fn middle_gray() -> f64 {
  0.18
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lookup<T = Id> {
  pub source: T,
  #[serde(default)]
  pub space: TableSpace,
  #[serde(default = "full")]
  pub amount: f64,
}

/// Each named grade can animate its correction without changing table
/// identity, table intensity, bypass state or the order of the post stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradeProperty {
  Amount,
  Exposure,
  Temperature,
  Tint,
  Shadows,
  Highlights,
  Glow,
  Grain,
  Vignette,
  Sharpen,
  Contrast,
  Pivot,
  Saturation,
}

impl GradeProperty {
  pub fn range(self) -> std::ops::RangeInclusive<f64> {
    match self {
      Self::Exposure => -16.0..=16.,
      Self::Temperature | Self::Tint | Self::Shadows | Self::Highlights => -1.0..=1.,
      Self::Amount | Self::Glow | Self::Grain | Self::Vignette | Self::Sharpen | Self::Pivot => {
        0.0..=1.
      }
      Self::Contrast | Self::Saturation => 0.0..=8.,
    }
  }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GradeCurve {
  pub property: GradeProperty,
  pub keys: std::sync::Arc<[Key]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grade<T = Id> {
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub curves: Vec<GradeCurve>,
  #[serde(default, skip_serializing_if = "GradeSpace::is_linear")]
  pub space: GradeSpace,
  #[serde(default, skip_serializing_if = "inactive")]
  pub temperature: f64,
  #[serde(default, skip_serializing_if = "inactive")]
  pub tint: f64,
  #[serde(default, skip_serializing_if = "inactive")]
  pub shadows: f64,
  #[serde(default, skip_serializing_if = "inactive")]
  pub highlights: f64,
  #[serde(default, skip_serializing_if = "inactive")]
  pub glow: f64,
  #[serde(default, skip_serializing_if = "inactive")]
  pub grain: f64,
  #[serde(default, skip_serializing_if = "inactive")]
  pub vignette: f64,
  #[serde(default, skip_serializing_if = "inactive")]
  pub sharpen: f64,
  #[serde(default = "full")]
  pub amount: f64,
  #[serde(default)]
  pub exposure: f64,
  #[serde(default = "neutral")]
  pub slope: [f64; 3],
  #[serde(default)]
  pub offset: [f64; 3],
  #[serde(default = "neutral")]
  pub power: [f64; 3],
  #[serde(default = "full")]
  pub contrast: f64,
  #[serde(default = "middle_gray")]
  pub pivot: f64,
  #[serde(default = "full")]
  pub saturation: f64,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub lut: Option<Lookup<T>>,
}

impl<T> Default for Grade<T> {
  fn default() -> Self {
    Self {
      curves: vec![],
      amount: 1.,
      exposure: 0.,
      space: GradeSpace::Linear,
      temperature: 0.,
      tint: 0.,
      shadows: 0.,
      highlights: 0.,
      glow: 0.,
      grain: 0.,
      vignette: 0.,
      sharpen: 0.,
      slope: neutral(),
      offset: [0.; 3],
      power: neutral(),
      contrast: 1.,
      pivot: middle_gray(),
      saturation: 1.,
      lut: None,
    }
  }
}

impl<T> Grade<T> {
  fn setting(&mut self, property: GradeProperty) -> &mut f64 {
    match property {
      GradeProperty::Amount => &mut self.amount,
      GradeProperty::Exposure => &mut self.exposure,
      GradeProperty::Temperature => &mut self.temperature,
      GradeProperty::Tint => &mut self.tint,
      GradeProperty::Shadows => &mut self.shadows,
      GradeProperty::Highlights => &mut self.highlights,
      GradeProperty::Glow => &mut self.glow,
      GradeProperty::Grain => &mut self.grain,
      GradeProperty::Vignette => &mut self.vignette,
      GradeProperty::Sharpen => &mut self.sharpen,
      GradeProperty::Contrast => &mut self.contrast,
      GradeProperty::Pivot => &mut self.pivot,
      GradeProperty::Saturation => &mut self.saturation,
    }
  }

  fn apply_curves(&mut self, curves: &[GradeCurve], at: Time) {
    for c in curves {
      if let Some(sample) = Key::sample(&c.keys, at) {
        *self.setting(c.property) = sample;
      }
    }
  }

  pub fn mix_keys(&self) -> Option<&[Key]> {
    self
      .curves
      .iter()
      .find(|c| c.property == GradeProperty::Amount)
      .map(|c| c.keys.as_ref())
  }

  // Authored references cover an interval. Resolved grades carry only
  // the sampled amount, so a zero frame needs no table read.
  fn contributes(&self) -> bool {
    self
      .mix_keys()
      .map_or(self.amount > 0., |keys| keys.iter().any(|k| k.value > 0.))
  }

  pub fn active_table(&self) -> Option<&Lookup<T>> {
    self
      .lut
      .as_ref()
      .filter(|l| l.amount > 0. && self.contributes())
  }

  /// Preserve a named identity pass for later adjustments without spending
  /// a full screen draw or clamping an out-of-gamut component.
  pub fn neutral(&self) -> bool {
    !self.contributes()
      || (self
        .curves
        .iter()
        .all(|c| c.property == GradeProperty::Amount)
        && self.exposure == 0.
        && self.temperature == 0.
        && self.tint == 0.
        && self.shadows == 0.
        && self.highlights == 0.
        && self.glow == 0.
        && self.grain == 0.
        && self.vignette == 0.
        && self.sharpen == 0.
        && self.slope == neutral()
        && self.offset == [0.; 3]
        && self.power == neutral()
        && self.contrast == 1.
        && self.saturation == 1.
        && self.active_table().is_none())
  }
}

impl Grade {
  /// A timed change upserts one key on this owner's clock. Keep the
  /// previous segment's interpolation when splitting it at a new time.
  pub(crate) fn adjust(
    &mut self,
    owner: &Id,
    property: GradeProperty,
    value: f64,
    at: Option<Time>,
  ) -> Result<(), Error> {
    if !property.range().contains(&value) {
      return Err(invalid(owner, format!("{property:?} is out of range")));
    }
    let curve = self.curves.iter_mut().find(|c| c.property == property);
    let Some(at) = at else {
      if curve.is_some() {
        return Err(invalid(
          owner,
          "A keyed grade adjustment needs a local time",
        ));
      }
      *self.setting(property) = value;
      return Ok(());
    };
    let mut key = Key {
      at,
      value,
      easing: Default::default(),
    };
    if let Some(curve) = curve {
      let mut keys = curve.keys.to_vec();
      match keys.binary_search_by_key(&at, |k| k.at) {
        Ok(i) => keys[i].value = value,
        Err(i) => {
          if i > 0 {
            key.easing = keys[i - 1].easing;
          }
          keys.insert(i, key);
        }
      }
      curve.keys = keys.into();
    } else {
      self.curves.push(GradeCurve {
        property,
        keys: [key].into(),
      });
    }
    Ok(())
  }

  pub fn sampled(&self, at: Time) -> Self {
    self.sample_with(at, Clone::clone)
  }

  pub(crate) fn resolve(&self, at: Time) -> Grade<Sample> {
    self.sample_with(at, |id| Sample {
      media: id.clone(),
      clip: None,
      at: Time::ZERO,
    })
  }

  fn sample_with<U>(&self, at: Time, source: impl FnOnce(&Id) -> U) -> Grade<U> {
    let mut out = Grade {
      curves: vec![],
      amount: self.amount,
      exposure: self.exposure,
      space: self.space,
      temperature: self.temperature,
      tint: self.tint,
      shadows: self.shadows,
      highlights: self.highlights,
      glow: self.glow,
      grain: self.grain,
      vignette: self.vignette,
      sharpen: self.sharpen,
      slope: self.slope,
      offset: self.offset,
      power: self.power,
      contrast: self.contrast,
      pivot: self.pivot,
      saturation: self.saturation,
      lut: self.lut.as_ref().map(|l| Lookup {
        source: source(&l.source),
        space: l.space,
        amount: l.amount,
      }),
    };
    out.apply_curves(&self.curves, at);
    out
  }

  pub(crate) fn validate(
    &self,
    project: &Project,
    owner: &Id,
    pass: &Id,
    duration: Time,
  ) -> Result<(), Error> {
    let fail = |setting: &str| invalid(owner, format!("grade '{pass}' has invalid {setting}"));
    let mut animated = std::collections::BTreeSet::new();
    for curve in &self.curves {
      if !animated.insert(curve.property)
        || !Key::in_range(&curve.keys, duration, curve.property.range())
      {
        return Err(fail(&format!("{:?} keys", curve.property)));
      }
    }
    for (name, v, range) in [
      ("amount", self.amount, GradeProperty::Amount.range()),
      ("exposure", self.exposure, GradeProperty::Exposure.range()),
      (
        "temperature",
        self.temperature,
        GradeProperty::Temperature.range(),
      ),
      ("tint", self.tint, GradeProperty::Tint.range()),
      ("shadows", self.shadows, GradeProperty::Shadows.range()),
      (
        "highlights",
        self.highlights,
        GradeProperty::Highlights.range(),
      ),
      ("glow", self.glow, GradeProperty::Glow.range()),
      ("grain", self.grain, GradeProperty::Grain.range()),
      ("vignette", self.vignette, GradeProperty::Vignette.range()),
      ("sharpen", self.sharpen, GradeProperty::Sharpen.range()),
      ("contrast", self.contrast, GradeProperty::Contrast.range()),
      ("pivot", self.pivot, GradeProperty::Pivot.range()),
      (
        "saturation",
        self.saturation,
        GradeProperty::Saturation.range(),
      ),
    ] {
      if !range.contains(&v) {
        return Err(fail(name));
      }
    }
    for (name, channels, range) in [
      ("slope", self.slope, 0.0..=8.),
      ("offset", self.offset, -2.0..=2.),
      ("power", self.power, 0.1..=4.),
    ] {
      if channels.into_iter().any(|v| !range.contains(&v)) {
        return Err(fail(name));
      }
    }
    if let Some(lut) = &self.lut {
      if !(0.0..=1.).contains(&lut.amount) {
        return Err(fail("LUT amount"));
      }
      if !matches!(
        &project.get(&lut.source)?.object,
        Object::Media(Media {
          media: MediaKind::Lut3d { .. },
          ..
        })
      ) {
        return Err(invalid(
          owner,
          format!(
            "grade '{pass}' needs a 3D color table, found '{}'",
            lut.source
          ),
        ));
      }
    }
    Ok(())
  }
}

/// Stable within a shot or a sequence even if other effects move.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GradeTarget {
  pub owner: Id,
  pub pass: Id,
}

/// One occurrence in render order. A single named pass can appear in
/// multiple layers or on both sides of an overlap at different local times.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GradeUse {
  pub owner: Id,
  pub pass: Id,
  pub at: Time,
  pub placement: Option<Id>,
  pub layers: Vec<Id>,
  /// Scene, shot or sequence owning each local ID in `layers`, in the same order.
  pub layer_owners: Vec<Id>,
  pub table: Option<Id>,
  /// Effective strength of the full pass at this local time.
  pub amount: f64,
  pub neutral: bool,
}

#[derive(Default)]
struct Trace<'a> {
  placement: Option<&'a Id>,
  path: Vec<(Id, Id)>,
  uses: Vec<GradeUse>,
}

impl Trace<'_> {
  fn picture(&mut self, shot: &crate::Picture) {
    self.content(&shot.content);
    self.post(&shot.shot, shot.at, &shot.post);
  }

  fn post(&mut self, owner: &Id, at: Time, effects: &[crate::ResolvedEffect]) {
    for effect in effects {
      if let Some(plane) = effect.overlay() {
        self.plane(owner, plane);
      } else if let Some((pass, grade)) = effect.grade() {
        self.uses.push(GradeUse {
          owner: owner.clone(),
          pass: pass.clone(),
          at,
          placement: self.placement.cloned(),
          layers: self.path.iter().map(|(_, id)| id.clone()).collect(),
          layer_owners: self.path.iter().map(|(owner, _)| owner.clone()).collect(),
          table: grade.lut.as_ref().map(|l| l.source.media.clone()),
          amount: grade.amount,
          neutral: grade.neutral(),
        });
      }
    }
  }

  fn plane(&mut self, owner: &Id, plane: &crate::Plane) {
    self.path.push((owner.clone(), plane.layer.clone()));
    self.content(&plane.content);
    self.path.pop();
  }

  fn content(&mut self, input: &crate::Content) {
    use crate::Content::*;
    match input {
      Filmed { picture, .. } => self.picture(picture),
      Scene { scene, layers, .. } => {
        for layer in layers {
          self.plane(scene, layer);
        }
      }
      Geometry {
        texture: Some(art), ..
      } => self.content(art),
      Geometry { texture: None, .. }
      | Chart { .. }
      | Panorama { .. }
      | Media { .. }
      | Transparent { .. } => {}
    }
  }
}

impl crate::Picture {
  /// Inspect a shot or a filmed clip at the local clock supplied to
  /// source_picture. There is no enclosing sequence placement.
  pub fn grade_uses(&self) -> Vec<GradeUse> {
    let mut trace = Trace::default();
    trace.picture(self);
    trace.uses
  }
}

impl crate::Frame {
  /// Follow the same branches as the compositor, including a filmed texture
  /// or overlay. The incoming shot contributes nothing at a zero-weight join.
  pub fn grade_uses(&self) -> Vec<GradeUse> {
    let mut trace = Trace::default();
    for (placement, picture) in self.pictures() {
      trace.placement = Some(placement);
      trace.picture(picture);
    }
    trace.placement = None;
    trace.post(&self.sequence, self.at, &self.post);
    trace.uses
  }
}
