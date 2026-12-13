use crate::{
  compositor::{Camera, Guide},
  library::Clip,
};
use serde::{Deserialize, Serialize};

const ASPECT: f64 = 16. / 9.;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Timebase {
  #[default]
  SourceMs,
  ShotMs,
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Interpolation {
  #[default]
  Linear,
  EaseInOut,
  Monotone,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CameraPath {
  #[serde(default)]
  timebase: Timebase,
  #[serde(default)]
  interpolation: Interpolation,
  pub keyframes: Vec<Pose>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  intent: Option<Intent>,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Pose {
  pub time_ms: u64,
  center_x: f64,
  center_y: f64,
  zoom: f64,
  #[serde(default)]
  roll_deg: f64,
}
impl Pose {
  fn from_camera(time_ms: u64, c: Camera) -> Self {
    Self {
      time_ms,
      center_x: c.center_x,
      center_y: c.center_y,
      zoom: c.zoom,
      roll_deg: c.roll_deg,
    }
  }
  fn camera(&self) -> Camera {
    Camera {
      center_x: self.center_x,
      center_y: self.center_y,
      zoom: self.zoom,
      roll_deg: self.roll_deg,
    }
  }
}

impl CameraPath {
  /// Resolve both key timebases against the exact playback clock. Keep the
  /// terminal pose for drawing, even though the playable range is half-open.
  pub fn output_keys(
    &self,
    timeline: &crate::timing::Timeline,
    row: usize,
    source: &std::ops::Range<u64>,
  ) -> Vec<u64> {
    let start = timeline.start_ms(row);
    let end = timeline.end_ms(row);
    self
      .keyframes
      .iter()
      .filter_map(|k| {
        if self.uses_source_time() {
          if !(source.start..=source.end).contains(&k.time_ms) {
            return None;
          }
          timeline.position(row, k.time_ms)
        } else {
          start.checked_add(k.time_ms).filter(|t| *t <= end)
        }
      })
      .collect()
  }

  pub fn uses_source_time(&self) -> bool {
    self.timebase == Timebase::SourceMs
  }
  pub fn validate(&self) -> Result<(), String> {
    if self.keyframes.is_empty()
      || self
        .keyframes
        .windows(2)
        .any(|w| w[0].time_ms >= w[1].time_ms)
    {
      return Err("A camera path needs keys in strictly increasing time order.".into());
    }
    if let Some(intent) = self.intent {
      intent.validate()?
    }
    for k in &self.keyframes {
      k.camera().validate()?
    }
    Ok(())
  }

  pub fn at(&self, source_ms: f64, shot_ms: f64) -> Camera {
    let t = match self.timebase {
      Timebase::SourceMs => source_ms,
      Timebase::ShotMs => shot_ms,
    };
    let keys = &self.keyframes;
    let n = keys.partition_point(|k| k.time_ms as f64 <= t);
    if n == 0 {
      return keys[0].camera();
    }
    if n == keys.len() {
      return keys[n - 1].camera();
    }
    let a = keys[n - 1];
    let b = keys[n];
    let dt = (b.time_ms - a.time_ms) as f64;
    let u = (t - a.time_ms as f64) / dt;
    let interpolate = |value: fn(Pose) -> f64| {
      let (x, y) = (value(a), value(b));
      if self.interpolation == Interpolation::Linear {
        return x + (y - x) * u;
      }
      let basic = x + (y - x) * (u * u * (3. - 2. * u));
      if self.interpolation == Interpolation::EaseInOut {
        return basic;
      }
      let slope = |i: usize| {
        if i == 0 || i + 1 == keys.len() {
          return 0.;
        }
        let delta = |p: Pose, q: Pose| (value(q) - value(p)) / (q.time_ms - p.time_ms) as f64;
        let l = delta(keys[i - 1], keys[i]);
        let r = delta(keys[i], keys[i + 1]);
        if l * r <= 0. {
          0.
        } else {
          2. * l * r / (l + r)
        }
      };
      basic + dt * u * (1. - u) * ((1. - u) * slope(n - 1) - u * slope(n))
    };
    Camera {
      center_x: interpolate(|k| k.center_x),
      center_y: interpolate(|k| k.center_y),
      zoom: interpolate(|k| k.zoom),
      roll_deg: interpolate(|k| k.roll_deg),
    }
    .constrained(ASPECT)
  }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Intent {
  target_x: f64,
  target_y: f64,
  anchor: f64,
  strength: f64,
  dead_zone: f64,
  lead: f64,
  smoothing_ms: u64,
  zoom: Option<f64>,
  protect_margin: f64,
}
impl Default for Intent {
  fn default() -> Self {
    Self {
      target_x: 0.5,
      target_y: 0.5,
      anchor: 0.4,
      strength: 1.,
      dead_zone: 0.03,
      lead: 0.,
      smoothing_ms: 350,
      zoom: None,
      protect_margin: 0.05,
    }
  }
}
impl Intent {
  fn validate(self) -> Result<(), String> {
    if [self.target_x, self.target_y, self.anchor, self.strength]
      .iter()
      .any(|v| !(0.0..=1.).contains(v))
      || !(0.0..=0.5).contains(&self.dead_zone)
      || !(0.0..=0.5).contains(&self.lead)
      || !(0.0..=0.4).contains(&self.protect_margin)
      || self.zoom.is_some_and(|v| !(1.0..=8.).contains(&v))
    {
      return Err(
        "Invalid follow settings. Use normalized targets, anchor, strength and margins.".into(),
      );
    }
    Ok(())
  }
}

pub fn guides(clip: &Clip) -> Vec<(u64, Option<Guide>)> {
  let Some(samples) = clip
    .recommended_camera_path
    .as_ref()
    .and_then(|v| v["framing_guides"].as_array())
  else {
    return Vec::new();
  };
  let mut out = Vec::new();
  for s in samples {
    let Some(t) = s["time_ms"].as_u64() else {
      continue;
    };
    let g = (|| {
      if s["visible"] == false {
        return None;
      }
      let g = Guide {
        x: s["x"].as_f64()?,
        top_y: s["top_y"].as_f64()?,
        bottom_y: s["bottom_y"].as_f64()?,
      };
      (g.top_y <= g.bottom_y
        && [g.x, g.top_y, g.bottom_y]
          .iter()
          .all(|v| (0.0..=1.).contains(v)))
      .then_some(g)
    })();
    out.push((t, g));
  }
  out.sort_by_key(|(t, _)| *t);
  out.dedup_by_key(|(t, _)| *t);
  out
}

pub fn recommend(clip: &Clip, intent: Option<Intent>) -> Result<CameraPath, String> {
  let v = clip
    .recommended_camera_path
    .as_ref()
    .ok_or("No camera recommendation on this clip.")?;
  if v["timebase"] != "source_ms" || v["schema_version"] != 1 {
    return Err("Unsupported camera recommendation.".into());
  }
  let mut keyframes = Vec::new();
  for mut raw in v["keyframes"]
    .as_array()
    .ok_or("Missing camera keys.")?
    .iter()
    .cloned()
  {
    if let Some(obj) = raw.as_object_mut() {
      obj.remove("zoom_range");
    }
    let k: Pose = serde_json::from_value(raw).map_err(|_| "Invalid recommended camera key.")?;
    let c = k.camera();
    if !(1.0..=8.).contains(&c.zoom)
      || !(0.0..=1.).contains(&c.center_x)
      || !(0.0..=1.).contains(&c.center_y)
    {
      return Err("Invalid recommended framing.".into());
    }
    keyframes.push(Pose::from_camera(k.time_ms, c.constrained(ASPECT)));
  }
  let mut path = CameraPath {
    timebase: Timebase::SourceMs,
    interpolation: Interpolation::Linear,
    keyframes,
    intent,
  };
  path.validate()?;
  let Some(intent) = intent else {
    return Ok(path);
  };
  let mut follow = Vec::new();
  let mut last: Option<(u64, Guide, Camera)> = None;
  for (time, g) in guides(clip) {
    let mut c = path.at(time as f64, 0.);
    let Some(g) = g else {
      last = None;
      follow.push(Pose::from_camera(time, c));
      continue;
    };
    c.zoom = intent.zoom.unwrap_or(c.zoom);
    let (sin, cos) = c.roll_deg.to_radians().sin_cos();
    let y = g.top_y + (g.bottom_y - g.top_y) * intent.anchor;
    let direction = last.map_or(0., |(_, p, _)| ((g.x - p.x) / 0.06).clamp(-1., 1.));
    let dx = (intent.target_x - intent.lead * direction).clamp(0., 1.) - 0.5;
    let dy = intent.target_y - 0.5;
    let x = g.x - (cos * dx + sin * dy / ASPECT) / c.zoom;
    let y = y - (-sin * ASPECT * dx + cos * dy) / c.zoom;
    let previous = last.map(|(_, _, p)| p).unwrap_or(c);
    let smooth = last.map_or(1., |(t, _, _)| {
      1. - (-((time - t) as f64) / (intent.smoothing_ms.max(1) as f64)).exp()
    });
    let move_axis = |goal: f64, prev: f64, base: f64| {
      let d = goal - prev;
      let shifted = prev + d.signum() * (d.abs() - intent.dead_zone / c.zoom).max(0.) * smooth;
      base + (shifted - base) * intent.strength
    };
    c.center_x = move_axis(x, previous.center_x, c.center_x);
    c.center_y = move_axis(y, previous.center_y, c.center_y);
    // Reserve space for the visible top and bottom in output coordinates.
    for h in [g.top_y, g.bottom_y] {
      let dx = (g.x - c.center_x) * c.zoom;
      let dy = (h - c.center_y) * c.zoom;
      let pad = 0.5 - intent.protect_margin;
      let excess = |v: f64| v - v.clamp(-pad, pad);
      let ex = excess(cos * dx - sin * dy / ASPECT);
      let ey = excess(sin * dx * ASPECT + cos * dy);
      c.center_x += (cos * ex + sin * ey / ASPECT) / c.zoom;
      c.center_y += (-sin * ex * ASPECT + cos * ey) / c.zoom;
    }
    c = c.constrained(ASPECT);
    last = Some((time, g, c));
    follow.push(Pose::from_camera(time, c));
  }
  if follow.is_empty() || !guides(clip).iter().any(|(_, g)| g.is_some()) {
    return Err("This clip has no visible subject guides.".into());
  }
  path.keyframes = follow;
  path.interpolation = Interpolation::Monotone;
  path.validate()?;
  Ok(path)
}
