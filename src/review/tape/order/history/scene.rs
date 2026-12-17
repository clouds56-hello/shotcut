//! Compact edit descriptions. Never copy child recipes or frame manifests into
//! the inspector. Compare placement IDs across moves, even between tracks.
use super::{Descriptions, Subject, describe_fields, describe_keys};
use crate::scene::{Placement, Source, Stage, Surface};
use std::collections::BTreeMap;

fn surface(lines: &mut Vec<String>, id: &str, a: &Surface, b: &Surface) {
  if a.hidden != b.hidden {
    lines.push(format!(
      "{id}   {}",
      if b.hidden { "Hidden" } else { "Shown" }
    ))
  }
  if a.world != b.world {
    lines.push(format!(
      "{id}   {}",
      if b.world {
        "World space"
      } else {
        "Screen space"
      }
    ))
  }
  if a.fit != b.fit {
    lines.push(format!("{id}   Fit   {:?} → {:?}", a.fit, b.fit))
  }
  if a.blend != b.blend {
    lines.push(format!("{id}   Blend   {:?} → {:?}", a.blend, b.blend))
  }
  if a.mask != b.mask {
    let state = match (&a.mask, &b.mask) {
      (_, None) => "removed",
      (None, _) => "added",
      _ => "edited",
    };
    lines.push(format!("{id}   Mask {state}"));
  }
  describe_fields(lines, id, &a.pose, &b.pose);
  if a.keys != b.keys {
    lines.push(describe_keys(
      id,
      "Pose keys",
      a.keys.len().to_string(),
      b.keys.len().to_string(),
    ))
  }
}

fn source_label(source: &Source) -> String {
  match source {
    Source::Sequence { snapshot: s } => format!("{} r{}", s.sequence_id, s.revision),
    Source::Clip { clip_id } => clip_id.clone(),
    Source::Animation { animation: a } => format!("Animation {}", a.id),
    Source::Frames { files, fps } => format!("{} frames at {fps} fps", files.len()),
    Source::Text { .. } => "Title".into(),
    Source::Solid { .. } => "Solid".into(),
    Source::Light { .. } => "Light".into(),
  }
}

fn index(stage: &Stage) -> BTreeMap<&str, (&str, usize, &Placement)> {
  stage
    .tracks
    .iter()
    .enumerate()
    .flat_map(|(i, t)| {
      t.placements
        .iter()
        .map(move |p| (p.id.as_str(), (t.id.as_str(), i + 2, p)))
    })
    .collect()
}

pub(super) fn describe(before: Option<&Stage>, after: Option<&Stage>, groups: &mut Descriptions) {
  if before == after {
    return;
  }
  let empty = Stage::default();
  let (a, b) = (before.unwrap_or(&empty), after.unwrap_or(&empty));
  let lines = groups.group(Subject::Camera);
  describe_fields(lines, "Scene camera", &a.camera, &b.camera);
  if a.camera_keys != b.camera_keys {
    lines.push(describe_keys(
      "Scene camera",
      "Keys",
      a.camera_keys.len().to_string(),
      b.camera_keys.len().to_string(),
    ))
  }
  surface(groups.group(Subject::Primary), "V1", &a.primary, &b.primary);
  for (i, track) in a.tracks.iter().enumerate() {
    if !b.tracks.iter().any(|t| t.id == track.id) {
      groups
        .group(Subject::Track {
          id: track.id.clone(),
        })
        .push(format!("Removed V{}   {}", i + 2, track.id));
    }
  }
  for (i, track) in b.tracks.iter().enumerate() {
    let lines = groups.group(Subject::Track {
      id: track.id.clone(),
    });
    let name = format!("V{}   {}", i + 2, track.id);
    if let Some((j, old)) = a.tracks.iter().enumerate().find(|(_, t)| t.id == track.id) {
      if j != i {
        lines.push(format!("{}   V{} → V{}", track.id, j + 2, i + 2))
      }
      if old.name != track.name {
        lines.push(format!("{name}   Name   {} → {}", old.name, track.name))
      }
      if old.hidden != track.hidden {
        lines.push(format!(
          "{name}   Track {}",
          if track.hidden {
            "on → off"
          } else {
            "off → on"
          }
        ))
      }
    } else {
      lines.push(format!("Added {name}"));
    }
  }
  let mut old = index(a);
  for (id, (track, n, p)) in index(b) {
    let lines = groups.group(Subject::Placement { id: id.to_owned() });
    let name = format!("V{n}   {id}");
    let Some((from, m, q)) = old.remove(id) else {
      lines.push(format!("{name}   Added {}", source_label(&p.source)));
      continue;
    };
    if from != track {
      lines.push(format!("{id}   V{m} → V{n}"))
    }
    if (p.start_ms, p.end_ms) != (q.start_ms, q.end_ms) {
      lines.push(format!(
        "{name}   {}–{} → {}–{} ms",
        q.start_ms, q.end_ms, p.start_ms, p.end_ms
      ))
    }
    if p.time != q.time {
      if p.time.rate != q.time.rate {
        lines.push(format!(
          "{name}   Speed   {}× → {}×",
          q.time.rate, p.time.rate
        ))
      }
      if (p.time.in_ms, p.time.out_ms) != (q.time.in_ms, q.time.out_ms) {
        lines.push(format!("{name}   Source range changed"))
      }
      if p.time.repeat != q.time.repeat {
        lines.push(format!(
          "{name}   Repeat {}",
          if p.time.repeat { "on" } else { "off" }
        ))
      }
      if p.time.keys != q.time.keys {
        lines.push(describe_keys(
          &name,
          "Time keys",
          q.time.keys.len().to_string(),
          p.time.keys.len().to_string(),
        ))
      }
    }
    if q.source != p.source {
      let (x, y) = (source_label(&q.source), source_label(&p.source));
      if x != y {
        lines.push(format!("{name}   {x} → {y}"))
      } else if let (Source::Animation { animation: prev }, Source::Animation { animation: next }) =
        (&q.source, &p.source)
      {
        for key in prev
          .strengths
          .keys()
          .chain(next.strengths.keys())
          .collect::<std::collections::BTreeSet<_>>()
        {
          let before = prev.strengths.get(key);
          let after = next.strengths.get(key);
          if before != after {
            let strength = |v: Option<&f32>| {
              v.map(|n| format!("{n}×"))
                .unwrap_or_else(|| "1× (default)".into())
            };
            lines.push(format!(
              "{name}   {key}   {} → {}",
              strength(before),
              strength(after)
            ));
          }
        }
        if prev.solo != next.solo {
          lines.push(format!(
            "{name}   Solo   {} → {}",
            prev.solo.as_deref().unwrap_or("Off"),
            next.solo.as_deref().unwrap_or("Off")
          ));
        }
        for layer in &prev.hidden {
          if !next.hidden.contains(layer) {
            lines.push(format!("{name}   Show {layer}"));
          }
        }
        for layer in &next.hidden {
          if !prev.hidden.contains(layer) {
            lines.push(format!("{name}   Hide {layer}"));
          }
        }
        if prev.manifest != next.manifest
          || prev.images != next.images
          || prev.frames != next.frames
          || prev.fps != next.fps
          || prev.label != next.label
        {
          lines.push(format!("{name}   Animation asset changed"));
        }
      } else {
        lines.push(format!("{name}   {y} changed"))
      }
    }
    surface(lines, &name, &q.surface, &p.surface);
  }
  for (id, (_, n, _)) in old {
    groups
      .group(Subject::Placement { id: id.to_owned() })
      .push(format!("V{n}   Removed {id}"))
  }
}
