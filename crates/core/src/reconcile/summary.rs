use super::Part;
use crate::*;

impl Part {
  pub fn label(self) -> &'static str {
    match self {
      Self::Object => "Object",
      Self::Name => "Name",
      Self::Media => "Original",
      Self::Geometry => "Geometry",
      Self::Animation => "Animation",
      Self::TitleText => "Title text",
      Self::Style => "Type style",
      Self::Selection => "Clip source & trim",
      Self::Description => "Description",
      Self::Moments => "Time notes",
      Self::ImageQuality => "Image quality",
      Self::Canvas => "Frame size",
      Self::Duration => "Duration",
      Self::Rig => "Bindings & constraints",
      Self::Environment => "Ambient light",
      Self::LayerOrder => "Layer order",
      Self::Layer => "Layer",
      Self::LayerInput => "Layer source & trim",
      Self::Transform => "Transform",
      Self::Motion => "Motion",
      Self::Mesh => "Deformation",
      Self::Material => "Material",
      Self::Opacity => "Opacity",
      Self::Visibility => "Visibility",
      Self::LightOrder => "Light order",
      Self::Light => "Light",
      Self::ShotInput => "Shot source & trim",
      Self::Camera => "Camera",
      Self::Lens => "Lens & focus",
      Self::Tracking => "Tracking",
      Self::Post => "Post effects",
      Self::ShotOrder => "Shot order",
      Self::Placement => "Placement",
      Self::PlacementSource => "Shot",
      Self::Transition => "Transition",
      Self::AudioOrder => "Sound order",
      Self::Sound => "Sound",
      Self::SoundInput => "Sound source & trim",
      Self::Gain => "Volume",
      Self::FrameDuration => "Frame rate",
    }
  }
}

pub(super) fn limit(text: String) -> String {
  let mut chars = text.chars().map(|c| if c.is_control() { ' ' } else { c });
  let mut value: String = chars.by_ref().take(160).collect();
  if chars.next().is_some() {
    value.push('…');
  }
  value
}

pub(super) fn entry(e: &Entry) -> String {
  let kind = match &e.object {
    Object::Animation(_) => "Animation",
    Object::Media(_) => "Media",
    Object::Title(_) => "Title",
    Object::Clip(_) => "Clip",
    Object::Scene2D(_) => "Scene 2D",
    Object::Scene3D(_) => "Scene 3D",
    Object::Geometry(g) => g.label(),
    Object::Shot(_) => "Shot",
    Object::Sequence(_) => "Sequence",
  };
  format!("{kind} · {}", e.name)
}

pub(super) fn media(m: &Media) -> String {
  let root = m.folder.as_ref().map_or("Project", Id::as_str);
  format!("{root} · {}", m.path)
}

pub(super) fn time(t: &Time) -> String {
  format!("{:.3} s", t.as_seconds())
}
pub(super) fn size(s: &Size) -> String {
  format!("{} × {}", s.width, s.height)
}
pub(super) fn input(id: &Id, offset: Time, duration: Time) -> String {
  format!("{id} · {} + {}", time(&offset), time(&duration))
}
pub(super) fn timed((id, span, offset): &(&Id, Span, Time)) -> Option<String> {
  Some(format!(
    "{} at {}",
    input(id, *offset, span.duration),
    time(&span.start)
  ))
}

pub(super) fn animation(a: &Animation) -> String {
  format!(
    "{} · {} channels · {} keys",
    time(&a.duration),
    a.channels.len(),
    a.channels.iter().map(|c| c.keys.len()).sum::<usize>()
  )
}
pub(super) fn motion(m: Option<&Motion>) -> String {
  match m {
    None => "Static".to_owned(),
    Some(Motion::Asset { id }) => id.to_string(),
    Some(Motion::Inline { animation: a }) => animation(a),
  }
}
pub(super) fn transform(t: &Transform) -> String {
  format!(
    "({}, {}, {}) · {} × {} × {} · {}° / {}° / {}°",
    t.x, t.y, t.z, t.width, t.height, t.depth, t.pitch, t.yaw, t.rotation
  )
}
pub(super) fn camera(c: &Camera) -> String {
  let projection = match c.projection {
    Projection::Orthographic => "Ortho".to_owned(),
    Projection::Perspective { distance } => format!("Perspective {distance}"),
  };
  format!(
    "{}× · ({}, {}, {}) · {}° / {}° / {}° · {projection}",
    c.zoom, c.x, c.y, c.z, c.pitch, c.yaw, c.roll
  )
}

pub(super) fn lens(l: Option<Lens>, a: Option<&Anchor>) -> String {
  let Some(l) = l else { return "Off".to_owned() };
  let focus = a.map_or_else(|| l.focus_distance.to_string(), |t| t.layer.to_string());
  format!("Aperture {} · Focus {focus}", l.aperture)
}
pub(super) fn post(p: &[Effect]) -> String {
  if p.is_empty() {
    return "None".into();
  }
  p.iter()
    .take(12)
    .map(|e| match e {
      Effect::Exposure { stops } => format!("{stops:+} EV"),
      Effect::Saturation { amount } => format!("Sat {amount}"),
      Effect::Contrast { amount } => format!("Contrast {amount}"),
      Effect::Blur { sigma } => format!("Blur {sigma}"),
      Effect::Overlay { layer } => format!("Overlay {}", layer.source),
    })
    .collect::<Vec<_>>()
    .join(" → ")
}
pub(super) fn transition(t: Option<&Transition>) -> String {
  let Some(t) = t else { return "Cut".into() };
  let effect = match t.blend {
    Blend::Dissolve => "Dissolve".to_owned(),
    Blend::Wipe { direction, feather } => format!("Wipe {direction:?} · {feather}"),
  };
  format!(
    "{} → {effect} · {} · {:?}",
    t.from,
    time(&t.duration),
    t.easing
  )
}
pub(super) fn rgb([r, g, b]: [f32; 3]) -> String {
  format!("RGB {r} / {g} / {b}")
}
pub(super) fn material(m: Option<&Material>) -> String {
  let Some(m) = m else { return "Default".into() };
  let mode = if m.unlit { "Unlit" } else { "Lit" };
  let texture = m
    .texture
    .as_ref()
    .map_or_else(String::new, |t| format!(" · {t}"));
  format!("{} · {mode} · {:?}{texture}", rgb(m.albedo), m.faces)
}
pub(super) fn light(l: &Light) -> String {
  let source = match l.source {
    Emitter::Point {
      position: [x, y, z],
      radius,
    } => format!("Point ({x}, {y}, {z}) · {radius}"),
    Emitter::Directional { toward: [x, y, z] } => format!("Sun ({x}, {y}, {z})"),
  };
  format!("{}× · {source} · {}", l.intensity, rgb(l.color))
}
