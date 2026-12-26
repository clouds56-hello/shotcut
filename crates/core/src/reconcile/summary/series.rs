//! For long arrays, give each pair of sides at least one changed sample.
//! A count alone conceals a retimed key or a single moved vertex.
use super::*;

/// One position per distinct pair is sufficient to distinguish all three.
/// All indices refer to display order and never serve as edit addresses.
pub(in crate::reconcile) fn positions<T: PartialEq>(lists: [&[T]; 3]) -> Vec<usize> {
  let mut result = vec![];
  for (a, b) in [(0, 1), (0, 2), (1, 2)] {
    let (l, r) = (lists[a], lists[b]);
    if std::ptr::eq(l, r) {
      continue;
    }
    let first = l
      .iter()
      .zip(r)
      .position(|(x, y)| x != y)
      .or_else(|| (l.len() != r.len()).then_some(l.len().min(r.len())));
    if let Some(i) = first
      && !result.contains(&i)
    {
      result.push(i);
    }
  }
  result.sort_unstable();
  result
}

fn samples<T: PartialEq>(
  all: [&[T]; 3],
  current: &[T],
  name: &str,
  label: impl Fn(usize, &T) -> String,
) -> String {
  positions(all)
    .into_iter()
    .map(|i| {
      let value = current
        .get(i)
        .map_or_else(|| "Absent".to_owned(), |t| label(i, t));
      format!("{name} {} · {value}", i + 1)
    })
    .collect::<Vec<_>>()
    .join(" / ")
}

pub(in crate::reconcile) fn suggestion(
  all: [Option<&CameraSuggestion>; 3],
  current: Option<&CameraSuggestion>,
) -> String {
  let Some(path) = current else {
    return "No suggestion".into();
  };
  let gate = path.gate.map_or_else(
    || "Source size".into(),
    |g| format!("{} × {}", g.width, g.height),
  );
  let mut text = vec![gate, format!("{} keys", path.keys.len())];
  let key = samples(
    all.map(|s| s.map_or(&[][..], |p| p.keys.as_slice())),
    &path.keys,
    "Key",
    |_, k| {
      format!(
        "{} · {}, {} · {}× · {}° · {:?}",
        time(&k.at),
        k.center[0],
        k.center[1],
        k.zoom,
        k.roll,
        k.easing
      )
    },
  );
  let guide = samples(
    all.map(|s| s.map_or(&[][..], |p| p.guides.as_slice())),
    &path.guides,
    "Guide",
    |_, g| {
      let value = g.bounds.map_or_else(|| "Gap".into(), |b| format!("{b:?}"));
      format!("{} · {value}", time(&g.at))
    },
  );
  for s in [key, guide, path.note.clone()] {
    if !s.is_empty() {
      text.push(s);
    }
  }
  text.join(" · ")
}

pub(in crate::reconcile) fn moments(all: [&[Moment]; 3], value: &[Moment]) -> String {
  samples(all, value, "Note", |_, v| {
    format!("{} · {}", time(&v.at), v.text)
  })
}

pub(in crate::reconcile) fn animation(all: [&Animation; 3], value: &Animation) -> String {
  let mut notes = vec![];
  if all.iter().any(|a| a.duration != value.duration) {
    notes.push(time(&value.duration));
  }
  let channels = all.map(|a| a.channels.as_slice());
  let diff = samples(channels, &value.channels, "Channel", |i, current| {
    let role = current
      .target
      .as_ref()
      .map(|id| format!("{id} · "))
      .unwrap_or_default();
    let keys = channels.map(|list| list.get(i).map_or(&[][..], |c| c.keys.as_slice()));
    let sample = samples(keys, &current.keys, "Key", |_, k| {
      format!("{} · {} · {:?}", time(&k.at), k.value, k.easing)
    });
    let label = format!("{role}{:?}", current.property);
    if sample.is_empty() {
      label
    } else {
      format!("{label} · {sample}")
    }
  });
  if !diff.is_empty() {
    notes.push(diff);
  }
  notes.join(" · ")
}

pub(in crate::reconcile) fn motion(all: [Option<&Motion>; 3], m: Option<&Motion>) -> String {
  match m {
    None => "Static".to_owned(),
    Some(Motion::Asset { id }) => id.to_string(),
    Some(Motion::Inline { animation: a } | Motion::Input { animation: a }) => {
      let clock = if matches!(m, Some(Motion::Input { .. })) {
        "Clip time"
      } else {
        "Inline"
      };
      let peers = all.map(|m| {
        if let Some(Motion::Inline { animation } | Motion::Input { animation }) = m {
          animation
        } else {
          a
        }
      });
      let summary = animation(peers, a);
      if summary.is_empty() {
        format!(
          "{clock} · {} · {} channels",
          time(&a.duration),
          a.channels.len()
        )
      } else {
        format!("{clock} · {summary}")
      }
    }
  }
}

pub(in crate::reconcile) fn mesh(all: [Option<&Mesh>; 3], m: Option<&Mesh>) -> String {
  let Some(m) = m else { return "Flat".into() };
  let mut text = format!("{} × {} · Amount {}", m.columns, m.rows, m.amount);
  let offsets = all.map(|p| p.unwrap_or(m).offsets.as_ref());
  let delta = samples(offsets, &m.offsets, "Point", |_, [u, v]| {
    format!("({u}, {v})")
  });
  if !delta.is_empty() {
    text.push_str(" · ");
    text.push_str(&delta);
  }
  text
}

pub(in crate::reconcile) fn geometry(all: [&Geometry; 3], g: &Geometry) -> String {
  let Geometry::Indexed {
    vertices,
    triangles,
  } = g
  else {
    return g.label().into();
  };
  let mut parts = vec![format!("{} triangles", g.triangle_count())];
  let corners = all.map(|p| {
    if let Geometry::Indexed { vertices, .. } = p {
      vertices.as_ref()
    } else {
      &[]
    }
  });
  let indices = all.map(|p| {
    if let Geometry::Indexed { triangles, .. } = p {
      triangles.as_ref()
    } else {
      &[]
    }
  });
  let points = samples(corners, vertices, "Vertex", |_, v| {
    let n = v
      .normal
      .map_or_else(|| "Flat".to_owned(), |x| format!("Normal {x:?}"));
    format!("{:?} · UV {:?} · {n}", v.position, v.uv)
  });
  if !points.is_empty() {
    parts.push(points);
  }
  let faces = samples(indices, triangles, "Triangle", |_, v| format!("{v:?}"));
  if !faces.is_empty() {
    parts.push(faces);
  }
  parts.join(" · ")
}

fn overlay(all: [Option<&Layer>; 3], item: &Layer) -> String {
  let layers = all.map(|l| l.unwrap_or(item));
  let mut parts = vec![format!("Overlay {} · {}", item.id, item.source)];
  if layers.iter().any(|l| l.name != item.name) {
    parts.push(format!(
      "Name {}",
      item.name.as_deref().unwrap_or("Automatic")
    ));
  }
  let transform = transform(layers.map(|l| &l.transform), &item.transform);
  if !transform.is_empty() {
    parts.push(transform);
  }
  let inputs = layers.map(|l| (&l.source, l.span, l.offset));
  let input = timed(inputs.each_ref(), &(&item.source, item.span, item.offset));
  if !input.is_empty() {
    parts.push(input);
  }
  if layers.iter().any(|l| l.visible != item.visible) {
    parts.push(if item.visible { "Shown" } else { "Hidden" }.into());
  }
  if layers.iter().any(|l| l.blend_space != item.blend_space) {
    parts.push(format!("{} blending", item.blend_space.label()));
  }
  if layers.iter().any(|l| l.blend != item.blend) {
    parts.push(format!("{:?} blend", item.blend));
  }
  if layers.iter().any(|l| l.opacity != item.opacity) {
    parts.push(format!("Opacity {}", item.opacity));
  }
  if layers.iter().any(|l| l.time_map != item.time_map) {
    parts.push(time_map(layers.map(|l| &l.time_map), &item.time_map));
  }
  if layers.iter().any(|l| l.motion != item.motion) {
    parts.push(motion(
      layers.map(|l| l.motion.as_ref()),
      item.motion.as_ref(),
    ));
  }
  if layers.iter().any(|l| l.controls != item.controls) {
    parts.push(controls(
      layers.map(|l| l.controls.as_ref()),
      item.controls.as_ref(),
    ));
  }
  if layers.iter().any(|l| l.mesh != item.mesh) {
    parts.push(mesh(layers.map(|l| l.mesh.as_ref()), item.mesh.as_ref()));
  }
  if layers.iter().any(|l| l.material != item.material) {
    parts.push(material_changes(
      layers.map(|l| &l.material),
      item.material.as_ref(),
    ));
  }
  parts.join(" · ")
}

pub(in crate::reconcile) fn curve_changes(all: [&[Key]; 3], current: &[Key]) -> String {
  samples(all, current, "Key", |_, k| {
    format!("{} · {} · {:?}", time(&k.at), k.value, k.easing)
  })
}

pub(in crate::reconcile) fn controls(
  all: [Option<&SceneOverrides>; 3],
  current: Option<&SceneOverrides>,
) -> String {
  let Some(values) = current else {
    return "Scene defaults".into();
  };
  let mut notes = vec![values.scene.to_string()];
  let ids = all
    .into_iter()
    .flatten()
    .flat_map(|c| c.values.keys())
    .collect::<std::collections::BTreeSet<_>>();
  for id in ids {
    let peers = all.map(|set| set.and_then(|s| s.values.get(id)));
    let v = values.values.get(id);
    if peers.iter().all(|p| *p == v) {
      continue;
    }
    let detail = match v {
      Some(Scalar::Constant(n)) => n.to_string(),
      Some(Scalar::Curve { keys }) => {
        curve_changes(peers.map(|v| v.map_or(&[][..], Scalar::keys)), keys)
      }
      None => "Default".to_string(),
    };
    notes.push(format!("{id} {detail}"));
  }
  notes.join(" · ")
}

fn scalar_effect(effect: &Effect) -> Option<&Scalar> {
  match effect {
    Effect::Exposure { stops } => Some(stops),
    Effect::Saturation { amount } | Effect::Contrast { amount } => Some(amount),
    Effect::Blur { sigma } => Some(sigma),
    _ => None,
  }
}

pub(in crate::reconcile) fn post(all: [&[Effect]; 3], current: &[Effect]) -> String {
  if current.is_empty() {
    return "None".into();
  }
  samples(all, current, "Pass", |i, e| {
    let describe = |v: &Scalar, constant: fn(f64) -> String| match v {
      Scalar::Constant(n) => constant(*n),
      Scalar::Curve { keys } => {
        let peers = all.map(|list| {
          list
            .get(i)
            .and_then(scalar_effect)
            .map_or(&[][..], Scalar::keys)
        });
        let changed = curve_changes(peers, keys);
        if changed.is_empty() {
          format!("{} keys", keys.len())
        } else {
          changed
        }
      }
    };
    match e {
      Effect::Grade { id, grade } => {
        let detail = grade.lut.as_ref().map_or_else(
          || "Correction".to_owned(),
          |lut| format!("LUT {}", lut.source),
        );
        if let Some(keys) = grade.mix_keys() {
          format!("{id} · {detail} · Mix · {} keys", keys.len())
        } else {
          format!("{id} · {detail} · {}%", 100. * grade.amount)
        }
      }
      Effect::Exposure { stops } => {
        format!("Exposure {}", describe(stops, |n| format!("{n:+} EV")))
      }
      Effect::Saturation { amount } => {
        format!("Saturation {}", describe(amount, |n| n.to_string()))
      }
      Effect::Contrast { amount } => format!("Contrast {}", describe(amount, |n| n.to_string())),
      Effect::Blur { sigma } => format!("Blur {}", describe(sigma, |n| n.to_string())),
      Effect::Overlay { layer } => {
        overlay(all.map(|list| list.get(i).and_then(Effect::overlay)), layer)
      }
    }
  })
}

fn constraint(c: &Constraint) -> String {
  use super::fields::anchor;
  use Constraint::*;
  match c {
    Parent {
      layer,
      target,
      pivot,
    }
    | Follow {
      layer,
      target,
      pivot,
    } => {
      let mode = if matches!(c, Parent { .. }) {
        "Parent"
      } else {
        "Follow"
      };
      format!("{mode} {layer} → {} · Pivot {pivot:?}", anchor(target))
    }
    LookAt {
      layer,
      target,
      offset,
    } => format!("{layer} looks at {} · {offset}°", anchor(target)),
    TwoBoneIk {
      upper,
      lower,
      root,
      goal,
      bend,
    } => format!(
      "IK {upper} / {lower} · {} → {} · {bend:?}",
      anchor(root),
      anchor(goal)
    ),
  }
}

pub(in crate::reconcile) fn rig(all: [&Rig; 3], value: &Rig) -> String {
  let bindings = all.map(|r| r.bindings.as_slice());
  let cues = samples(bindings, &value.bindings, "Binding", |i, b| {
    let peers = bindings.map(|list| list.get(i).unwrap_or(b));
    let mut notes = vec![b.id.to_string()];
    if peers.iter().any(|p| p.motion != b.motion) {
      notes.push(motion(peers.map(|p| Some(&p.motion)), Some(&b.motion)));
    }
    if peers.iter().any(|p| p.targets != b.targets) {
      for (from, to) in &b.targets {
        if peers.iter().any(|p| p.targets.get(from) != Some(to)) {
          notes.push(format!("{from} → {to}"));
        }
      }
    }
    if peers.iter().any(|p| p.mode != b.mode) {
      notes.push(format!("{:?}", b.mode));
    }
    if peers
      .iter()
      .any(|p| p.span != b.span || p.offset != b.offset)
    {
      notes.push(format!(
        "{} + {} · Offset {}",
        time(&b.span.start),
        time(&b.span.duration),
        time(&b.offset)
      ));
    }
    notes.join(" · ")
  });
  let constraints = all.map(|r| r.constraints.as_slice());
  let links = samples(constraints, &value.constraints, "Constraint", |_, v| {
    constraint(v)
  });
  let morphs = samples(
    all.map(|r| r.morphs.as_slice()),
    &value.morphs,
    "Morph",
    |i, v| {
      let mut notes = format!(
        "{} ×{} · {} keys · {} layers{}",
        v.id,
        v.strength,
        v.keys.len(),
        v.part_count(),
        v.control
          .map_or_else(String::new, |r| format!(" · Public {}…{}", r.min, r.max))
      );
      let peers = all.map(|r| r.morphs.get(i).unwrap_or(v));
      for (id, target) in &v.vertex_targets {
        if peers
          .iter()
          .any(|m| m.vertex_targets.get(id) != Some(target))
        {
          notes.push_str(&format!(" · {id} {} vertices", target.offsets.len()));
        }
      }
      for (id, gain) in &v.opacity_targets {
        if peers
          .iter()
          .any(|m| m.opacity_targets.get(id) != Some(gain))
        {
          notes.push_str(&format!(" · {id} opacity {gain:+}"));
        }
      }
      for (id, target) in &v.pose_targets {
        if peers.iter().any(|m| m.pose_targets.get(id) != Some(target)) {
          for (axis, amount) in target.channels() {
            notes.push_str(&format!(" · {id} {axis:?} {amount:+}"));
          }
        }
      }
      notes
    },
  );
  [cues, morphs, links]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" · ")
}

pub(in crate::reconcile) fn time_map(all: [&TimeMap; 3], current: &TimeMap) -> String {
  if current.is_empty() {
    return "Original speed".into();
  }
  samples(all.map(|m| m.0.as_ref()), &current.0, "Beat", |_, k| {
    let speed = k.speed.map(|s| format!(" · {s}×")).unwrap_or_default();
    format!("{} → {}{speed}", time(&k.at), time(&k.input))
  })
}

pub(in crate::reconcile) fn envelope(all: [&Envelope; 3], current: &Envelope) -> String {
  let clock = match current.clock {
    VolumeClock::Placement => "Placement",
    VolumeClock::Recording => "Recording",
  };
  if current.is_empty() {
    return format!("{clock} · No curve");
  }
  let changes = samples(
    all.map(|e| e.keys.as_ref()),
    &current.keys,
    "Key",
    |_, k| format!("{} · {}× · {:?}", time(&k.at), k.value, k.easing),
  );
  if changes.is_empty() {
    format!("{clock} · {} keys", current.keys.len())
  } else {
    format!("{clock} · {changes}")
  }
}
