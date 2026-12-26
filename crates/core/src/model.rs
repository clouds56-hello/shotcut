use crate::{Animation, Effect, Mesh, Motion, Span, Time, Title};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt, str::FromStr, sync::Arc};

/// IDs are opaque and stable. Project objects share one namespace. Items
/// inside a scene or sequence have a separate namespace local to their owner.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct Id(String);

impl FromStr for Id {
  type Err = &'static str;
  fn from_str(value: &str) -> Result<Self, Self::Err> {
    Self::try_from(value.to_owned())
  }
}

impl TryFrom<String> for Id {
  type Error = &'static str;
  fn try_from(value: String) -> Result<Self, Self::Error> {
    if value.is_empty()
      || value.len() > 128
      || !value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
      return Err("an ID needs 1 to 128 ASCII letters, digits, underscores or hyphens");
    }
    Ok(Self(value))
  }
}

impl Id {
  pub fn as_str(&self) -> &str {
    &self.0
  }
}

impl fmt::Display for Id {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(self.as_str())
  }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Document")]
pub struct Project {
  pub(crate) objects: BTreeMap<Id, Arc<Entry>>,
  #[serde(skip)]
  pub(crate) rigs: Arc<BTreeMap<Id, crate::rig::Plan>>,
  #[serde(skip)]
  pub(crate) schedules: Arc<BTreeMap<Id, crate::schedule::Schedule>>,
  #[serde(skip)]
  pub(crate) bounds: Arc<BTreeMap<Id, crate::Bounds3>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
  #[serde(deserialize_with = "unique_ids")]
  objects: BTreeMap<Id, Arc<Entry>>,
}

pub(crate) fn unique_ids<'de, V: Deserialize<'de>, D: serde::Deserializer<'de>>(
  de: D,
) -> Result<BTreeMap<Id, V>, D::Error> {
  struct Objects<T>(std::marker::PhantomData<T>);
  impl<'de, V: Deserialize<'de>> serde::de::Visitor<'de> for Objects<V> {
    type Value = BTreeMap<Id, V>;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      f.write_str("a map of unique IDs")
    }
    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
      let mut out = BTreeMap::new();
      while let Some(id) = map.next_key::<Id>()? {
        if out.contains_key(&id) {
          return Err(serde::de::Error::custom(format!("duplicate ID '{id}'")));
        }
        out.insert(id, map.next_value()?);
      }
      Ok(out)
    }
  }
  de.deserialize_map(Objects(std::marker::PhantomData))
}

impl TryFrom<Document> for Project {
  type Error = crate::Error;
  fn try_from(doc: Document) -> Result<Self, Self::Error> {
    let mut result = Self {
      objects: doc.objects,
      schedules: Default::default(),
      bounds: Default::default(),
      rigs: Default::default(),
    };
    result.validate()?;
    Ok(result)
  }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
  pub name: String,
  #[serde(deserialize_with = "recorded_object")]
  pub object: Object,
}

/// An entry is a recorded state (snapshot, overlay or undo step). An
/// incoming create/replace instead carries an Object directly. Decode
/// the old lens once here so replay and comparisons see the same value.
fn recorded_object<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Object, D::Error> {
  let mut object = Object::deserialize(de)?;
  if let Object::Shot(shot) = &mut object
    && let Projection::Panorama(lens) = &mut shot.camera.projection
  {
    lens
      .correction
      .get_or_insert(crate::PanoramaCorrection::Perspective);
  }
  Ok(object)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Object {
  Animation(Animation),
  Media(Media),
  Title(Title),
  Clip(Clip),
  #[serde(rename = "scene_2d")]
  Scene2D(Stage),
  #[serde(rename = "scene_3d")]
  Scene3D(crate::Scene3D),
  Geometry(Arc<crate::Geometry>),
  Shot(Box<Shot>),
  Sequence(Sequence),
}

impl From<Shot> for Object {
  fn from(shot: Shot) -> Self {
    Self::Shot(Box::new(shot))
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Size {
  pub width: u32,
  pub height: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Media {
  /// A stable source folder ID. None refers to the project media root.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub folder: Option<Id>,
  /// Relative to the selected root. Never an absolute machine path.
  pub path: String,
  pub media: MediaKind,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub identity: Option<SourceIdentity>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceIdentity {
  pub bytes: u64,
  pub sample_sha256: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub sha256: Option<String>,
}

impl SourceIdentity {
  pub fn valid(&self) -> bool {
    let digest = |s: &str| {
      s.len() == 64
        && s
          .bytes()
          .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    };
    self.bytes > 0 && digest(&self.sample_sha256) && self.sha256.as_deref().is_none_or(digest)
  }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MediaKind {
  Frames(crate::FrameSequence),
  #[serde(rename = "lut_3d")]
  Lut3d {
    cube: crate::CubeInfo,
  },
  /// Two simultaneous, calibrated square video tracks.
  Panorama {
    eye_size: u32,
    frame_duration: Time,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    water: Option<crate::WaterCalibration>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tracking: Option<crate::PanoramaTracking>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    readout: Option<crate::PanoramaReadout>,
    duration: Time,
    #[serde(default)]
    has_audio: bool,
  },
  Video {
    size: Size,
    duration: Time,
    #[serde(default)]
    has_audio: bool,
  },
  Image {
    size: Size,
  },
  Audio {
    duration: Time,
  },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clip {
  /// A recording, sound, still, title or virtual shot render.
  pub source: Id,
  pub span: Span,
  #[serde(default)]
  pub description: String,
  #[serde(default)]
  pub moments: Vec<Moment>,
  #[serde(default)]
  pub image_quality: Option<u8>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub suggested_camera: Option<crate::CameraSuggestion>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Moment {
  /// Time within the selection.
  pub at: Time,
  pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stage {
  pub size: Size,
  pub duration: Time,
  pub layers: Vec<Layer>,
  #[serde(default, skip_serializing_if = "crate::Rig::is_empty")]
  pub rig: crate::Rig,
}

fn one() -> f64 {
  1.
}
fn enabled() -> bool {
  true
}

/// Compositing of a flat picture over the layers already drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
  #[default]
  Normal,
  Screen,
  /// Porter-Duff destination-out. Only the source coverage participates.
  Erase,
}

/// Which numeric color values the layer operator combines. Coverage
/// remains linear in both spaces. The composited image leaves in linear RGB.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendSpace {
  #[default]
  Linear,
  Srgb,
}

impl BlendSpace {
  pub(crate) fn linear(&self) -> bool {
    *self == Self::Linear
  }
  pub fn label(self) -> &'static str {
    match self {
      Self::Linear => "Linear",
      Self::Srgb => "sRGB",
    }
  }
}

impl BlendMode {
  pub(crate) fn normal(&self) -> bool {
    *self == Self::Normal
  }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
  /// Curves run in placement time, before the input is trimmed or retimed.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub controls: Option<crate::SceneOverrides>,
  /// The instance can have a different display name from its shared input.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub name: Option<String>,
  #[serde(default, skip_serializing_if = "BlendMode::normal")]
  pub blend: BlendMode,
  #[serde(default, skip_serializing_if = "BlendSpace::linear")]
  pub blend_space: BlendSpace,
  #[serde(default, skip_serializing_if = "crate::TimeMap::is_empty")]
  pub time_map: crate::TimeMap,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub material: Option<crate::Material>,
  pub id: Id,
  pub source: Id,
  pub span: Span,
  #[serde(default)]
  pub offset: Time,
  pub transform: Transform,
  #[serde(default = "one")]
  pub opacity: f64,
  #[serde(default = "enabled")]
  pub visible: bool,
  #[serde(default)]
  pub mesh: Option<Mesh>,
  #[serde(default)]
  pub motion: Option<Motion>,
}

impl Layer {
  /// The picture reached by following this layer's input clock. A solid
  /// is a leaf, so any deeper picture belongs to its material.
  pub fn picture_source(&self) -> &Id {
    self
      .material
      .as_ref()
      .and_then(|m| m.texture.as_ref())
      .unwrap_or(&self.source)
  }
}

/// Coordinates are in canvas pixels from the center. X points right, Y down
/// and positive Z toward the camera. Rotation is clockwise in degrees.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transform {
  #[serde(default = "one", skip_serializing_if = "unit_scale")]
  pub depth: f64,
  #[serde(default, skip_serializing_if = "zero")]
  pub pitch: f64,
  #[serde(default, skip_serializing_if = "zero")]
  pub yaw: f64,
  #[serde(default)]
  pub x: f64,
  #[serde(default)]
  pub y: f64,
  #[serde(default)]
  pub z: f64,
  pub width: f64,
  pub height: f64,
  #[serde(default)]
  pub rotation: f64,
}

fn disabled(v: &bool) -> bool {
  !*v
}
pub(crate) fn zero(v: &f64) -> bool {
  *v == 0.
}
fn unit_scale(v: &f64) -> bool {
  *v == 1.
}

impl Default for Transform {
  fn default() -> Self {
    Self {
      x: 0.,
      y: 0.,
      z: 0.,
      rotation: 0.,
      width: 1.,
      height: 1.,
      depth: 1.,
      pitch: 0.,
      yaw: 0.,
    }
  }
}

impl Transform {
  pub fn full(size: Size) -> Self {
    Self {
      width: f64::from(size.width),
      height: f64::from(size.height),
      ..Self::default()
    }
  }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shot {
  #[serde(default, skip_serializing_if = "crate::TimeMap::is_empty")]
  pub time_map: crate::TimeMap,
  pub source: Id,
  pub size: Size,
  #[serde(default)]
  pub offset: Time,
  pub duration: Time,
  #[serde(default)]
  pub camera: Camera,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub tracking: Option<crate::Tracking>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub focus_target: Option<crate::Anchor>,
  #[serde(default)]
  pub motion: Option<Motion>,
  #[serde(default)]
  pub post: Vec<Effect>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Camera {
  #[serde(skip_serializing_if = "disabled")]
  pub keep_covered: bool,
  #[serde(skip_serializing_if = "zero")]
  pub z: f64,
  #[serde(skip_serializing_if = "zero")]
  pub pitch: f64,
  #[serde(skip_serializing_if = "zero")]
  pub yaw: f64,
  pub x: f64,
  pub y: f64,
  pub zoom: f64,
  pub roll: f64,
  pub projection: Projection,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub lens: Option<crate::Lens>,
}

impl Default for Camera {
  fn default() -> Self {
    Self {
      keep_covered: false,
      x: 0.,
      y: 0.,
      zoom: 1.,
      pitch: 0.,
      yaw: 0.,
      z: 0.,
      roll: 0.,
      projection: Projection::Orthographic,
      lens: None,
    }
  }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Projection {
  #[default]
  Orthographic,
  Panorama(crate::Panorama),
  Perspective {
    distance: f64,
  },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sequence {
  pub size: Size,
  pub frame_duration: Time,
  pub shots: Vec<Placement>,
  #[serde(default)]
  pub audio: Vec<Sound>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub post: Vec<Effect>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
  pub id: Id,
  pub shot: Id,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub transition: Option<crate::Transition>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sound {
  pub id: Id,
  pub source: Id,
  pub span: Span,
  #[serde(default)]
  pub offset: Time,
  #[serde(default = "one")]
  pub gain: f64,
  #[serde(default, skip_serializing_if = "zero")]
  pub balance: f64,
  /// Nominal cutoff of the placement's low cut. Zero bypasses it.
  #[serde(default, skip_serializing_if = "crate::sound::no_low_cut")]
  pub low_cut_hz: u16,
  #[serde(default, skip_serializing_if = "crate::Envelope::is_default")]
  pub envelope: crate::Envelope,
}

impl Object {
  pub fn stage(&self) -> Option<&Stage> {
    match self {
      Self::Scene2D(stage) | Self::Scene3D(crate::Scene3D { stage, .. }) => Some(stage),
      _ => None,
    }
  }
  pub(crate) fn stage_mut(&mut self) -> Option<&mut Stage> {
    match self {
      Self::Scene2D(stage) | Self::Scene3D(crate::Scene3D { stage, .. }) => Some(stage),
      _ => None,
    }
  }
  pub fn lighting(&self) -> Option<&crate::Lighting> {
    match self {
      Self::Scene3D(scene) => Some(&scene.lighting),
      _ => None,
    }
  }
}
