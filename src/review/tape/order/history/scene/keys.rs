//! Match keys in their own clock. A placement move alone leaves its
//! animation unchanged even though both links now use different times.
use super::{Descriptions, Subject};
use crate::library::format_time;
use crate::review::scene::values::{Field, Sample};
use crate::scene::{Placement, Stage, Surface};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub(in crate::review) struct KeyChange {
  pub(in crate::review) local_ms: u64,
  before_key_ms: Option<u64>,
  after_key_ms: Option<u64>,
  #[serde(flatten)]
  values: Values,
}

#[derive(Debug, Serialize)]
#[serde(tag = "curve", rename_all = "snake_case")]
enum Values {
  Pose {
    fields: Vec<Delta>,
  },
  Camera {
    fields: Vec<Delta>,
  },
  Time {
    before_source_ms: Option<u64>,
    after_source_ms: Option<u64>,
  },
}

#[derive(Debug, Serialize)]
struct Delta {
  field: Field,
  before: f32,
  after: f32,
}

impl std::fmt::Display for Delta {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    let title = self.field.title();
    let (label, unit) = title
      .strip_suffix(" °")
      .map_or((title.as_str(), ""), |s| (s, "°"));
    write!(f, "{label}   {}{unit} → {}{unit}", self.before, self.after)
  }
}

pub(super) fn settings(lines: &mut Vec<String>, name: &str, a: Sample, b: Sample) {
  for delta in deltas(a, b) {
    lines.push(format!("{name}   {delta}"))
  }
}

impl KeyChange {
  pub(in crate::review) fn end_key(&self, before: bool, time: u64) -> bool {
    let ms = if before {
      self.before_key_ms
    } else {
      self.after_key_ms
    };
    ms == time.checked_add(1)
  }

  fn lines(&self, name: &str) -> Vec<String> {
    let action = match (self.before_key_ms, self.after_key_ms) {
      (None, Some(_)) => "added",
      (Some(_), None) => "removed",
      _ => "edited",
    };
    let (curve, values) = match &self.values {
      Values::Camera { fields } => ("Key", fields),
      Values::Pose { fields } => ("Pose key", fields),
      Values::Time {
        before_source_ms,
        after_source_ms,
      } => {
        let stamp = |ms: Option<u64>| ms.map(format_time).unwrap_or_else(|| "—".into());
        return vec![
          format!("{name}   Time key {action}   {}", self.stamp()),
          format!(
            "Source   {} → {}",
            stamp(*before_source_ms),
            stamp(*after_source_ms)
          ),
        ];
      }
    };
    let title = format!("{name}   {curve} {action}   {}", self.stamp());
    std::iter::once(title)
      .chain(values.iter().map(ToString::to_string))
      .collect()
  }

  fn stamp(&self) -> String {
    match (self.before_key_ms, self.after_key_ms) {
      (Some(a), Some(b)) if a != b => format!("{} → {}", format_time(a), format_time(b)),
      (Some(t), _) | (_, Some(t)) => format_time(t),
      _ => unreachable!("each change has at least one stored key"),
    }
  }
}

// Both arrays are validated and strictly ordered. Walk them together so
// unchanged spans never allocate or evaluate intermediate poses.
fn changed<K: PartialEq>(
  before: &[K],
  after: &[K],
  time: impl Fn(&K) -> u64,
  mut emit: impl FnMut(u64, Option<&K>, Option<&K>),
) {
  let mut a = before.iter().peekable();
  let mut b = after.iter().peekable();
  loop {
    let left = a.peek().map(|k| time(k));
    let right = b.peek().map(|k| time(k));
    let Some(at) = left.into_iter().chain(right).min() else {
      break;
    };
    let old = a.next_if(|k| time(k) == at);
    let new = b.next_if(|k| time(k) == at);
    if old != new {
      emit(at, old, new)
    }
  }
}

fn deltas(a: Sample, b: Sample) -> Vec<Delta> {
  a.differences(b)
    .map(|(field, before, after)| Delta {
      field,
      before,
      after,
    })
    .collect()
}

pub(super) fn camera(a: &Stage, b: &Stage, groups: &mut Descriptions) {
  changed(
    &a.camera_keys,
    &b.camera_keys,
    |k| k.time_ms,
    |at, from, to| {
      let key = KeyChange {
        local_ms: at,
        before_key_ms: from.map(|k| k.time_ms),
        after_key_ms: to.map(|k| k.time_ms),
        values: Values::Camera {
          fields: deltas(
            Sample::Camera(a.camera_at(at)),
            Sample::Camera(b.camera_at(at)),
          ),
        },
      };
      let lines = key.lines("Scene camera");
      groups.key(Subject::Camera, key, lines);
    },
  );
}

pub(super) fn pose(
  subject: Subject,
  name: &str,
  a: &Surface,
  b: &Surface,
  starts: [u64; 2],
  groups: &mut Descriptions,
) {
  changed(
    &a.keys,
    &b.keys,
    |k| k.time_ms,
    |at, from, to| {
      let key = KeyChange {
        local_ms: at,
        before_key_ms: from.map(|k| starts[0] + k.time_ms),
        after_key_ms: to.map(|k| starts[1] + k.time_ms),
        values: Values::Pose {
          fields: deltas(Sample::Pose(a.pose_at(at)), Sample::Pose(b.pose_at(at))),
        },
      };
      let lines = key.lines(name);
      groups.key(subject.clone(), key, lines);
    },
  );
}

pub(super) fn playback(name: &str, a: &Placement, b: &Placement, groups: &mut Descriptions) {
  changed(
    &a.time.keys,
    &b.time.keys,
    |k| k.time_ms,
    |at, from, to| {
      let key = KeyChange {
        local_ms: at,
        before_key_ms: from.map(|k| a.start_ms + k.time_ms),
        after_key_ms: to.map(|k| b.start_ms + k.time_ms),
        values: Values::Time {
          before_source_ms: from.map(|k| k.source_ms),
          after_source_ms: to.map(|k| k.source_ms),
        },
      };
      let lines = key.lines(name);
      groups.key(Subject::Placement { id: b.id.clone() }, key, lines);
    },
  )
}
