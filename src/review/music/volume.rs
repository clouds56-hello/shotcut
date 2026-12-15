//! Resolve volume edits against the selected sequence. Store keys in the
//! original recording's clock even when the caller works in timeline time.
use super::*;
use serde::Deserialize;
use serde_json::{Value, json};
use std::ops::Range;

mod controls;
mod gesture;
mod graph;
mod navigation;
pub(super) use gesture::Gesture;
pub(super) use graph::Graph;

pub(super) fn db(percent: u16) -> String {
  match percent {
    0 => "−∞ dB".to_owned(),
    100 => "0.0 dB".to_owned(),
    value => format!("{:+.1} dB", 20. * (f64::from(value) / 100.).log10()),
  }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Patch {
  keys: Option<Vec<VolumeKey>>,
  set: Option<SetKey>,
  remove_source_ms: Option<u64>,
  duck: Option<Duck>,
  #[serde(default)]
  pub dry_run: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetKey {
  source_ms: Option<u64>,
  tape_ms: Option<u64>,
  from_source_ms: Option<u64>,
  gain_percent: u16,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Duck {
  start_ms: Option<u64>,
  end_ms: Option<u64>,
  gain_percent: Option<u16>,
  ramp_ms: Option<u64>,
}

fn source_at(placement: Placement, duration: u64, time: u64) -> Result<u64, String> {
  placement
    .region(duration)
    .and_then(|r| r.source_at(time))
    .ok_or_else(|| "Choose a timeline time inside A2.".into())
}

impl Duck {
  pub fn range(&self, tape: &tape::SourceTape) -> Result<Range<u64>, String> {
    let (start, end) = match (self.start_ms, self.end_ms) {
      (Some(start), Some(end)) => (start, end),
      (None, None) => {
        let (Some(a), Some(b)) = tape.mark_edges() else {
          return Err("Set both timeline In and Out marks first.".into());
        };
        (a, b)
      }
      _ => return Err("Supply both start_ms and end_ms or use the timeline marks.".into()),
    };
    if start >= end || end > tape.duration() {
      return Err("Keep the entire passage inside the timeline.".into());
    }
    Ok(start..end)
  }

  pub fn plan(&self, track: &Track, tape: &tape::SourceTape) -> Result<VolumeCurve, String> {
    let range = self.range(tape)?;
    let region = track
      .placement
      .region(tape.duration())
      .ok_or("A2 is outside the timeline.")?;
    let first = range.start.max(region.tape_in_ms);
    let last = range.end.min(region.tape_out_ms);
    if first >= last {
      return Err("The selected passage does not overlap A2.".into());
    }
    let start = region.source_in_ms + (first - region.tape_in_ms);
    let end = start + (last - first);
    track.curve.duck(
      start..end,
      self.gain_percent.unwrap_or(25),
      self.ramp_ms.unwrap_or(250),
      track.placement.duration_ms,
    )
  }
}

impl Patch {
  pub fn plan(&self, track: &Track, tape: &tape::SourceTape) -> Result<VolumeCurve, String> {
    let file_ms = track.placement.duration_ms;
    match (&self.keys, &self.set, self.remove_source_ms, &self.duck) {
      (Some(keys), None, None, None) => VolumeCurve::new(keys.clone(), file_ms),
      (None, Some(key), None, None) => {
        let source_ms = match (key.source_ms, key.tape_ms) {
          (Some(ms), None) => ms,
          (None, Some(ms)) => source_at(track.placement, tape.duration(), ms)?,
          _ => return Err("Set one key by source_ms or tape_ms.".into()),
        };
        let mut next = track.curve.clone();
        if let Some(old) = key.from_source_ms {
          next = next.remove(old)?;
          if next.keys().iter().any(|k| k.source_ms == source_ms) {
            return Err("That source time already has a volume key.".into());
          }
        }
        next.set(
          VolumeKey {
            source_ms,
            gain_percent: key.gain_percent,
          },
          file_ms,
        )
      }
      (None, None, Some(at), None) => track.curve.remove(at),
      (None, None, None, Some(duck)) => duck.plan(track, tape),
      _ => Err("Choose one volume edit using keys, set, remove_source_ms or duck.".into()),
    }
  }
}

pub(super) fn page(
  curve: &VolumeCurve,
  placement: Placement,
  duration: u64,
  offset: usize,
  limit: usize,
) -> Result<Value, String> {
  let total = curve.keys().len();
  if offset > total || !(1..=500).contains(&limit) {
    return Err("Use a valid key offset and a limit from 1 to 500.".into());
  }
  let end = (offset + limit).min(total);
  let region = placement.region(duration);
  let keys: Vec<_> = curve.keys()[offset..end]
    .iter()
    .map(|k| {
      let tape_ms = region.and_then(|r| {
        (r.source_in_ms..r.source_out_ms)
          .contains(&k.source_ms)
          .then(|| r.tape_in_ms + (k.source_ms - r.source_in_ms))
      });
      json!({"source_ms":k.source_ms,"gain_percent":k.gain_percent,"tape_ms":tape_ms})
    })
    .collect();
  Ok(json!({"keys": keys, "total": total, "next_offset":(end < total).then_some(end)}))
}
