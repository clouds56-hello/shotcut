mod fields;
mod series;
use super::Part;
use crate::*;
pub(super) use fields::*;
pub(super) use series::*;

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
      Self::SuggestedCamera => "Suggested camera",
      Self::Canvas => "Frame size",
      Self::Duration => "Duration",
      Self::Rig => "Bindings & constraints",
      Self::Environment => "Ambient light",
      Self::LayerOrder => "Layer order",
      Self::Layer => "Layer",
      Self::LayerInput => "Layer source & trim",
      Self::LayerName => "Layer name",
      Self::LayerControls => "Scene controls",
      Self::Transform => "Transform",
      Self::Motion => "Motion",
      Self::TimeMap => "Input timing",
      Self::Mesh => "Deformation",
      Self::Material => "Material",
      Self::BlendSpace => "Blend space",
      Self::Blend => "Blend mode",
      Self::Opacity => "Opacity",
      Self::Visibility => "Visibility",
      Self::LightOrder => "Light order",
      Self::Light => "Light",
      Self::ShotInput => "Shot source & trim",
      Self::Camera => "Camera",
      Self::Lens => "Lens & focus",
      Self::Tracking => "Tracking",
      Self::Post => "Post effects",
      Self::Grade => "Color grade",
      Self::ShotOrder => "Shot order",
      Self::Placement => "Placement",
      Self::PlacementSource => "Shot",
      Self::Transition => "Transition",
      Self::AudioOrder => "Sound order",
      Self::Sound => "Sound",
      Self::SoundInput => "Sound source & trim",
      Self::Gain => "Volume",
      Self::Balance => "Stereo balance",
      Self::LowCut => "Low cut",
      Self::Envelope => "Volume curve",
      Self::FrameDuration => "Frame rate",
    }
  }
}

/// Center long text on the changed words, including edits near the end of
/// a title. Two distant changes in a three-way conflict get separate excerpts.
pub(super) fn excerpts(values: [Option<String>; 3]) -> [Option<String>; 3] {
  let texts = values.map(|text| {
    text.map(|s| {
      s.chars()
        .map(|c| match c {
          '\n' => '↵',
          '\t' => '⇥',
          c if c.is_control() => ' ',
          _ => c,
        })
        .collect::<Vec<_>>()
    })
  });
  let first = texts.iter().flatten().next().map_or(&[][..], Vec::as_slice);
  let lists = texts
    .each_ref()
    .map(|text| text.as_deref().unwrap_or(first));
  let offsets = positions(lists);
  texts.map(|text| {
    text.map(|chars| {
      if chars.len() <= 160 {
        return chars.into_iter().collect();
      }
      let excerpt = |at: usize, len: usize| {
        let start = at.saturating_sub(len / 4).min(chars.len() - len);
        let end = start + len;
        let mut s = String::new();
        if start > 0 {
          s.push('…');
        }
        s.extend(&chars[start..end]);
        if end < chars.len() {
          s.push('…');
        }
        s
      };
      match offsets.as_slice() {
        [a, b, ..] if b - a >= 116 => format!("{}  {}", excerpt(*a, 76), excerpt(*b, 76)),
        _ => excerpt(offsets.first().copied().unwrap_or(0), 158),
      }
    })
  })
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

pub(super) fn media(all: [&Media; 3], m: &Media) -> String {
  let mut fields = vec![];
  if all.iter().any(|p| p.folder != m.folder || p.path != m.path) {
    let root = m.folder.as_ref().map_or("Project", Id::as_str);
    fields.push(format!("{root} · {}", m.path));
  }
  if all.iter().any(|p| p.media != m.media) {
    fields.push(match m.media {
      MediaKind::Lut3d { cube } => format!("3D LUT · {}³", cube.edge),
      MediaKind::Frames(ref frames) => format!(
        "PNG frames · {} · {} frames · {:.3} fps",
        size(&frames.size),
        frames.members.len(),
        1. / frames.frame_duration.as_seconds()
      ),
      MediaKind::Image { size: s } => format!("Image · {}", size(&s)),
      MediaKind::Audio { duration } => format!("Audio · {}", time(&duration)),
      MediaKind::Panorama {
        eye_size,
        water,
        ref tracking,
        readout,
        duration,
        frame_duration,
        has_audio,
      } => format!(
        "Panorama · 2 × {eye_size}² · {} · {:.3} fps · {} · {}{}{}",
        time(&duration),
        1. / frame_duration.as_seconds(),
        if has_audio { "Audio" } else { "Silent" },
        water.map_or_else(
          || "Air".to_owned(),
          |fit| {
            let describe = |lens: crate::WaterLens| {
              let mut text = format!("{} / {}°", lens.center_scale, lens.edge_degrees);
              if let Some(rim) = lens.rim {
                text.push_str(&format!(
                  " · {}° → {}°",
                  rim.sensor_degrees, rim.water_degrees
                ));
              }
              text
            };
            format!(
              "Water · front {} · rear {} · margin {}°",
              describe(fit.front),
              describe(fit.rear),
              fit.margin_degrees
            )
          }
        ),
        tracking.as_ref().map_or_else(String::new, |t| format!(
          " · {} follow samples ({:?})",
          t.frames.len(),
          t.easing
        )),
        readout.map_or_else(String::new, |v| format!(
          " · Row times {} to {} ms",
          v.first_row_ms, v.last_row_ms
        ))
      ),
      MediaKind::Video {
        size: s,
        duration,
        has_audio,
      } => format!(
        "Video · {} · {} · {}",
        size(&s),
        time(&duration),
        if has_audio { "Audio" } else { "Silent" }
      ),
    });
  }
  if all.iter().any(|p| p.identity != m.identity) {
    fields.push(match &m.identity {
      None => "Unverified".into(),
      Some(id) => {
        let sample = &id.sample_sha256[..12];
        let full = id
          .sha256
          .as_ref()
          .map(|s| format!(" · Full {}", &s[..12]))
          .unwrap_or_default();
        format!("{} bytes · Sample {sample}{full}", id.bytes)
      }
    });
  }
  fields.join(" · ")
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
pub(super) fn transition(t: Option<&Transition>) -> String {
  let Some(t) = t else { return "Cut".into() };
  let effect = match t.blend {
    Blend::Dissolve => "Dissolve".to_owned(),
    Blend::DisplayDissolve => "Display dissolve".to_owned(),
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
pub(super) fn highlight(s: crate::Specular) -> String {
  format!("Specular {} · Exponent {}", rgb(s.color), s.exponent)
}
pub(super) fn material(m: Option<&Material>) -> String {
  let Some(m) = m else { return "Default".into() };
  let mode = if m.unlit { "Unlit" } else { "Lit" };
  let texture = m
    .texture
    .as_ref()
    .map_or_else(String::new, |t| format!(" · {t}"));
  let sheen = m
    .specular
    .map_or_else(String::new, |v| format!(" · {}", highlight(v)));
  format!("{} · {mode} · {:?}{texture}{sheen}", rgb(m.albedo), m.faces)
}
pub(super) fn light(l: &Light) -> String {
  let intensity = match &l.intensity {
    Scalar::Constant(value) => format!("{value}×"),
    Scalar::Curve { keys } => format!("{} keys", keys.len()),
  };
  format!(
    "{intensity} · {:?} · {} · {}",
    l.contribution,
    emitter(&l.source),
    rgb(l.color)
  )
}
fn emitter(source: &Emitter) -> String {
  match source {
    Emitter::Point {
      position: [x, y, z],
      radius,
    } => format!("Point ({x}, {y}, {z}) · {radius}"),
    Emitter::Directional { toward: [x, y, z] } => format!("Sun ({x}, {y}, {z})"),
  }
}

/// Use the source names people see in the browser and timeline. Keep the
/// identifiers and timing within each summary so equal names are safe.
/// Look up each side in its own graph, including removed objects.
pub(super) fn name_inputs(change: &mut ComponentChange, projects: [&Project; 3]) {
  let at = &change.at;
  let input = |p: &Project| -> Option<Id> {
    let owner = &at.object;
    let item = at.item.as_ref();
    Some(match at.part {
      Part::Placement | Part::PlacementSource => p.placement(owner, item?).ok()?.shot.clone(),
      Part::Transition => {
        let previous = &p.placement(owner, item?).ok()?.transition.as_ref()?.from;
        p.placement(owner, previous).ok()?.shot.clone()
      }
      Part::Sound | Part::SoundInput => {
        let row = p.sound_position(owner, item?)?;
        p.sequence(owner).ok()?.audio.get(row)?.source.clone()
      }
      Part::ShotInput => p.shot(owner).ok()?.source.clone(),
      Part::Selection => {
        let Object::Clip(c) = &p.get(owner).ok()?.object else {
          return None;
        };
        c.source.clone()
      }
      Part::Layer | Part::LayerInput => p.get(owner).ok()?.object.layer(item?)?.source.clone(),
      _ => return None,
    })
  };
  for (p, field) in
    projects
      .into_iter()
      .zip([&mut change.base, &mut change.working, &mut change.published])
  {
    if let Some(text) = field
      && let Some(id) = input(p)
      && let Ok(entry) = p.get(&id)
      && entry.name != id.as_str()
    {
      let mut name = entry
        .name
        .chars()
        .take(48)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>();
      if name.len() < entry.name.len() {
        name.push('…');
      }
      // A summary is bounded. Keep the original delta intact if there
      // is no room for the extra name.
      if name.chars().count() + text.chars().count() + 3 <= 160 {
        *text = format!("{name} · {text}");
      }
    }
  }
}
