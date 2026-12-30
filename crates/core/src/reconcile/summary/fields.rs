//! Describe the same dimensions on all sides of a comparison. This affects
//! only what the reviewer sees, never the unit of a merge decision.
use super::*;

struct Fields<'a, T> {
  all: [&'a T; 3],
  value: &'a T,
  labels: Vec<String>,
}

impl<'a, T> Fields<'a, T> {
  fn new(all: [&'a T; 3], value: &'a T) -> Self {
    Self {
      all,
      value,
      labels: Vec::new(),
    }
  }
  fn show<V: PartialEq>(&mut self, get: impl Fn(&'a T) -> V, text: impl FnOnce(V) -> String) {
    let current = get(self.value);
    if self.all.iter().any(|other| get(other) != current) {
      self.labels.push(text(current));
    }
  }
  fn label(self) -> String {
    self.labels.join(" · ")
  }
}

fn angle(name: &str, v: f64) -> String {
  if v == 0. {
    format!("{name} 0°")
  } else {
    format!("{name} {v:+}°")
  }
}

pub(in crate::reconcile) fn camera(all: [&Camera; 3], value: &Camera) -> String {
  let mut f = Fields::new(all, value);
  f.show(
    |c| c.keep_covered,
    |covered| {
      if covered {
        "Keep covered"
      } else {
        "Free framing"
      }
      .into()
    },
  );
  f.show(|c| c.zoom, |v| format!("Zoom {v}×"));
  f.show(|c| c.x, |v| format!("X {v}"));
  f.show(|c| c.y, |v| format!("Y {v}"));
  f.show(|c| c.z, |v| format!("Z {v}"));
  f.show(|c| c.pitch, |v| angle("Pitch", v));
  f.show(|c| c.yaw, |v| angle("Yaw", v));
  f.show(|c| c.roll, |v| angle("Roll", v));
  f.show(
    |c| c.projection,
    |p| match p {
      Projection::Panorama(view) => {
        let mut label = format!(
          "Panorama · {}° · {:?} · {:?} · {:?}",
          view.horizontal_fov,
          view.correction(),
          view.horizon,
          view.stitch
        );
        if let Some(follow) = view.follow {
          label.push_str(&match follow {
            PanoramaFollow::Ahead => " · Follow ahead".to_owned(),
            PanoramaFollow::Person(n) => format!(" · Follow #{n}"),
          });
          if let Some(z) = view.auto_zoom {
            label.push_str(&format!(
              " · Auto zoom {:.1}% · {}°–{}°",
              z.target_height * 100.,
              z.min_fov,
              z.max_fov
            ));
          } else {
            label.push_str(" · Manual zoom");
          }
        }
        label
      }
      Projection::Orthographic => "Orthographic".to_owned(),
      Projection::Perspective { distance } => format!("Perspective · Distance {distance}"),
    },
  );
  f.label()
}

pub(in crate::reconcile) fn transform(all: [&Transform; 3], value: &Transform) -> String {
  let mut f = Fields::new(all, value);
  f.show(|t| t.x, |v| format!("X {v}"));
  f.show(|t| t.y, |v| format!("Y {v}"));
  f.show(|t| t.z, |v| format!("Z {v}"));
  f.show(|t| t.width, |v| format!("Width {v}"));
  f.show(|t| t.height, |v| format!("Height {v}"));
  f.show(|t| t.depth, |v| format!("Depth {v}"));
  f.show(|t| t.pitch, |v| angle("Pitch", v));
  f.show(|t| t.yaw, |v| angle("Yaw", v));
  f.show(|t| t.rotation, |v| angle("Rotation", v));
  f.label()
}

pub(in crate::reconcile) type Style<'a> = (&'a String, f64, [f64; 4], Alignment, f64, f64);
pub(in crate::reconcile) fn style(all: [&Style<'_>; 3], value: &Style<'_>) -> String {
  let mut f = Fields::new(all, value);
  f.show(|s| s.0, |v| format!("Font {v}"));
  f.show(|s| s.1, |v| format!("{v} px"));
  f.show(
    |s| s.2,
    |[r, g, b, a]| format!("RGBA {r} / {g} / {b} / {a}"),
  );
  f.show(|s| s.3, |v| format!("{v:?}"));
  f.show(|s| s.4, |v| format!("Line height {v}"));
  f.show(|s| s.5, |v| format!("Tracking {v} px"));
  f.label()
}

pub(in crate::reconcile) fn light_changes(all: [&Light; 3], value: &Light) -> String {
  let mut f = Fields::new(all, value);
  f.show(
    |s| &s.intensity,
    |v| match v {
      Scalar::Constant(level) => format!("Intensity {level}×"),
      Scalar::Curve { keys } => format!(
        "Intensity {}",
        curve_changes(all.map(|s| s.intensity.keys()), keys)
      ),
    },
  );
  f.show(|s| s.contribution, |v| format!("{v:?}"));
  f.show(|s| s.color, rgb);
  f.show(|s| &s.source, emitter);
  f.label()
}

pub(in crate::reconcile) fn material_changes(
  all: [&Option<Material>; 3],
  value: Option<&Material>,
) -> String {
  let [Some(a), Some(b), Some(c)] = all.map(Option::as_ref) else {
    return material(value);
  };
  let Some(m) = value else {
    return material(None);
  };
  let mut f = Fields::new([a, b, c], m);
  f.show(|s| s.albedo, rgb);
  f.show(|s| s.faces, |v| format!("{v:?} faces"));
  f.show(|s| s.unlit, |v| if v { "Unlit" } else { "Lit" }.to_owned());
  f.show(
    |s| s.specular,
    |v| v.map_or_else(|| "No specular highlight".into(), super::highlight),
  );
  f.show(
    |s| &s.texture,
    |v| {
      v.as_ref()
        .map_or_else(|| "No texture".into(), |t| format!("Texture {t}"))
    },
  );
  f.label()
}

pub(super) fn anchor(a: &Anchor) -> String {
  let [u, v] = a.uv;
  let depth = if a.depth == 0.5 {
    String::new()
  } else {
    format!(" · Depth {}", a.depth)
  };
  let mode = if a.space == crate::AnchorSpace::Surface {
    " · Surface"
  } else {
    ""
  };
  format!("{} ({u}, {v}){depth}{mode}", a.layer)
}

pub(in crate::reconcile) fn tracking(value: Option<&Tracking>) -> String {
  let Some(t) = value else {
    return "Free".to_owned();
  };
  format!("{} → ({}, {})", anchor(&t.target), t.screen[0], t.screen[1])
}

pub(in crate::reconcile) fn lens(l: Option<Lens>, a: Option<&Anchor>) -> String {
  let Some(l) = l else { return "Off".to_owned() };
  let target = a.map_or_else(String::new, |t| format!(" · Target {}", anchor(t)));
  format!(
    "Aperture {} · Focus {}{target}",
    l.aperture, l.focus_distance
  )
}

pub(in crate::reconcile) fn timed(
  all: [&(&Id, Span, Time); 3],
  value: &(&Id, Span, Time),
) -> String {
  let mut f = Fields::new(all, value);
  f.show(|s| s.0, |v| format!("Input {v}"));
  f.show(|s| s.1.start, |v| format!("Start {}", time(&v)));
  f.show(|s| s.1.duration, |v| format!("Duration {}", time(&v)));
  f.show(|s| s.2, |v| format!("Offset {}", time(&v)));
  f.label()
}

pub(in crate::reconcile) fn grade(all: [&Grade; 3], value: &Grade) -> String {
  let mut f = Fields::new(all, value);
  f.show(|g| g.amount, |v| format!("Mix {}%", 100. * v));
  f.show(|g| g.space, |v| format!("{v:?}"));
  f.show(|g| g.temperature, |v| format!("Temperature {v:+}"));
  f.show(|g| g.tint, |v| format!("Tint {v:+}"));
  f.show(|g| g.shadows, |v| format!("Shadows {v:+}"));
  f.show(|g| g.highlights, |v| format!("Highlights {v:+}"));
  f.show(
    |g| &g.curves,
    |curves| {
      if curves.is_empty() {
        return "Static controls".to_string();
      }
      let mut details = Vec::new();
      for curve in curves {
        let keys = all.map(|g| {
          g.curves
            .iter()
            .find(|c| c.property == curve.property)
            .map_or(&[][..], |c| c.keys.as_ref())
        });
        let changes = curve_changes(keys, &curve.keys);
        if !changes.is_empty() {
          if curve.property == crate::GradeProperty::Amount {
            details.push(format!("Mix · {changes}"));
          } else {
            details.push(format!("{:?} · {changes}", curve.property));
          }
        }
      }
      if details.is_empty() {
        format!("{} curves", curves.len())
      } else {
        details.join(" · ")
      }
    },
  );
  f.show(|g| g.glow, |v| format!("Glow {v:+}"));
  f.show(|g| g.grain, |v| format!("Grain {v:+}"));
  f.show(|g| g.vignette, |v| format!("Vignette {v:+}"));
  f.show(|g| g.sharpen, |v| format!("Sharpen {v:+}"));
  f.show(|g| g.exposure, |v| format!("{v:+} EV"));
  for (i, name) in ["R", "G", "B"].into_iter().enumerate() {
    f.show(|g| g.slope[i], |v| format!("{name} slope {v}"));
    f.show(|g| g.offset[i], |v| format!("{name} offset {v:+}"));
    f.show(|g| g.power[i], |v| format!("{name} power {v}"));
  }
  f.show(|g| g.contrast, |v| format!("Contrast {v}"));
  f.show(|g| g.pivot, |v| format!("Pivot {v}"));
  f.show(|g| g.saturation, |v| format!("Saturation {v}"));
  f.show(
    |g| &g.lut,
    |l| {
      l.as_ref().map_or_else(
        || "No LUT".into(),
        |l| {
          let space = match l.space {
            TableSpace::Srgb => "sRGB",
            TableSpace::Linear => "Linear",
          };
          format!("LUT {} · {space} · {}%", l.source, l.amount * 100.)
        },
      )
    },
  );
  f.label()
}
