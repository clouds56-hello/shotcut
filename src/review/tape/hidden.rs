//! Spans where every layer is switched off. Cache on the tape map so a
//! different timeline, trim, undo or scene edit gets its own result.
use super::SourceTape;
use crate::render::clock;
use crate::scene::Stage;
use serde::Serialize;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(in crate::review) struct HiddenRange {
  pub start_ms: u64,
  pub end_ms: u64,
  pub first_frame_ms: u64,
  pub frames: u64,
}

// Full exports start on the sequence clock. An arbitrary paused seek or
// range export can still land inside a hole shorter than one frame.
fn first_frame(at: u64) -> u64 {
  at.checked_sub(1)
    .map_or(0, |previous| clock::frame_at(previous) + 1)
}

fn ranges(stage: &Stage, duration: u64) -> Vec<HiddenRange> {
  if !stage.primary.hidden || duration == 0 {
    return vec![];
  }
  let mut spans: Vec<_> = stage
    .tracks
    .iter()
    .filter(|t| !t.hidden)
    .flat_map(|t| &t.placements)
    .filter(|p| !p.surface.hidden && p.start_ms < duration)
    .map(|p| (p.start_ms, p.end_ms.min(duration)))
    .collect();
  spans.sort_unstable();
  let mut output = vec![];
  let mut cursor = 0;
  for (start, end) in spans.into_iter().chain([(duration, duration)]) {
    if start > cursor {
      let first = first_frame(cursor);
      let frames = first_frame(start) - first;
      if frames > 0 {
        output.push(HiddenRange {
          start_ms: cursor,
          end_ms: start,
          first_frame_ms: clock::frame_start(first),
          frames,
        });
      }
    }
    cursor = cursor.max(end);
  }
  output
}

impl SourceTape {
  pub(in crate::review) fn hidden_ranges(&self) -> &Arc<[HiddenRange]> {
    self.map.hidden_ranges.get_or_init(|| {
      self
        .recipe
        .scene
        .as_deref()
        .map(|s| ranges(s, self.duration()))
        .unwrap_or_default()
        .into()
    })
  }
}

pub(super) fn destination(items: &[HiddenRange], time: u64, previous: bool) -> Option<HiddenRange> {
  let i = items.partition_point(|span| span.end_ms <= time);
  if previous {
    return i
      .checked_sub(1)
      .and_then(|n| items.get(n))
      .or_else(|| items.last())
      .copied();
  }
  let inside = items.get(i).is_some_and(|span| span.start_ms <= time);
  items
    .get(i + usize::from(inside))
    .or_else(|| items.first())
    .copied()
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn hidden_spans_agree_with_each_exported_frame_across_overlaps_gaps_and_cuts() {
    let layer = |id: &str, start: u64, end: u64, hidden: bool| {
      json!({
        "id":id,"start_ms":start,"end_ms":end,"surface":{"hidden":hidden},
        "source":{"kind":"solid","color":[0,1,0,1]}
      })
    };
    let mut stage:Stage=serde_json::from_value(json!({"primary":{"hidden":true},"tracks":[
      {"id":"low","placements":[layer("a",1,33,false),layer("b",34,54,false),layer("c",73,100,true)]},
      {"id":"high","placements":[layer("d",40,66,false),layer("e",67,80,false),layer("f",81,97,false),layer("g",110,300,false)]},
      {"id":"muted","hidden":true,"placements":[layer("h",0,300,false)]}
    ]})).unwrap();
    stage.validate().unwrap();
    for duration in 0..=310 {
      let ranges = ranges(&stage, duration);
      let expected: Vec<_> = std::iter::successors(Some(0), |n| Some(n + 1))
        .map(clock::frame_start)
        .take_while(|ms| *ms < duration)
        .filter(|ms| stage.all_hidden_at(*ms))
        .collect();
      let actual: Vec<_> = ranges
        .iter()
        .flat_map(|entry| {
          let first = clock::frame_at(entry.first_frame_ms);
          (first..first + entry.frames).map(clock::frame_start)
        })
        .collect();
      assert_eq!(actual, expected, "duration {duration}");
    }
    let spans = ranges(&stage, 168);
    assert_eq!(
      spans
        .iter()
        .map(|s| (s.start_ms, s.end_ms, s.first_frame_ms, s.frames))
        .collect::<Vec<_>>(),
      [
        (0, 1, 0, 1),
        (33, 34, 33, 1),
        (66, 67, 66, 1),
        (97, 110, 100, 1)
      ]
    );
    assert_eq!(destination(&spans, 51, false), Some(spans[2]));
    assert_eq!(destination(&spans, 51, true), Some(spans[1]));
    assert_eq!(destination(&spans, 0, true), Some(spans[3]));
    assert_eq!(destination(&spans, 100, false), Some(spans[0]));
    assert_eq!(destination(&spans, 110, true), Some(spans[3]));
    stage.primary.hidden = false;
    assert!(ranges(&stage, 800).is_empty());
    assert!(destination(&[], 0, true).is_none());
  }
}
