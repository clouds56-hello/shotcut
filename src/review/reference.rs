use super::*;
use serde::Serialize;
use std::{ops::Range, time::Instant};

// Pick lists and proposed cuts share the same narrow set of source fields.
// Descriptions, local paths, quality ratings and flags stay in the viewer.
#[derive(Serialize)]
pub(super) struct SourceReference {
  segment_id: String,
  source_file: String,
  start_ms: u64,
  end_ms: u64,
}

impl SourceReference {
  pub(super) fn new(clip: &Clip, range: Range<u64>) -> Self {
    Self {
      segment_id: clip.segment_id.clone(),
      source_file: clip.source_file.clone(),
      start_ms: range.start,
      end_ms: range.end,
    }
  }

  pub(super) fn duration_ms(&self) -> u64 {
    self.end_ms - self.start_ms
  }
}

#[derive(Serialize)]
pub(super) struct ShotReference<'a> {
  #[serde(flatten)]
  source: SourceReference,
  #[serde(skip_serializing_if = "Option::is_none")]
  shot_id: Option<&'a str>,
}

impl<'a> ShotReference<'a> {
  pub(super) fn new(clip: &Clip, range: Range<u64>, shot_id: Option<&'a str>) -> Self {
    Self {
      source: SourceReference::new(clip, range),
      shot_id,
    }
  }
}

#[derive(Serialize)]
struct CutReference<'a> {
  schema_version: u32,
  outgoing: ShotReference<'a>,
  incoming: ShotReference<'a>,
}

pub(super) fn cut_json(
  [left, right]: [&Clip; 2],
  [outgoing, incoming]: [Range<u64>; 2],
  [outgoing_id, incoming_id]: [Option<&str>; 2],
) -> Option<String> {
  serde_json::to_string_pretty(&CutReference {
    schema_version: 1,
    outgoing: ShotReference::new(left, outgoing, outgoing_id),
    incoming: ShotReference::new(right, incoming, incoming_id),
  })
  .ok()
}

#[derive(Default)]
pub(super) struct CopyFeedback(Option<Instant>);

impl CopyFeedback {
  pub(super) fn copy(&mut self, json: String, cx: &mut Context<Review>) {
    cx.write_to_clipboard(ClipboardItem::new_string(json));
    self.0 = Some(Instant::now());
    cx.notify();
  }

  pub(super) fn clear(&mut self) {
    self.0 = None;
  }

  pub(super) fn visible(&self) -> bool {
    self.0.is_some()
  }

  pub(super) fn expire(&mut self) -> bool {
    self
      .0
      .take_if(|time| time.elapsed() >= Duration::from_secs(2))
      .is_some()
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn cut_shares_only_the_retained_intervals_even_when_both_shots_use_one_file() {
    let mut left: Clip = serde_json::from_value(json!({
      "schema_version": 1, "source_collection": "test", "segment_id": "first",
      "source_file": "sample.mp4", "start_ms": 10, "end_ms": 2500,
      "description": "Walk", "editorial_note": "private",
      "image_quality": {"score": 5, "reason": "Sharp"}
    }))
    .unwrap();
    left.metadata_path = "private.json".into();
    let right = Clip {
      segment_id: "second".into(),
      start_ms: 2700,
      end_ms: 7100,
      ..left.clone()
    };
    let output = cut_json([&left, &right], [10..2466, 2741..7100], [None; 2]).unwrap();
    assert_eq!(
      serde_json::from_str::<serde_json::Value>(&output).unwrap(),
      json!({
        "schema_version": 1,
        "outgoing": {"segment_id": "first", "source_file": "sample.mp4", "start_ms": 10, "end_ms": 2466},
        "incoming": {"segment_id": "second", "source_file": "sample.mp4", "start_ms": 2741, "end_ms": 7100}
      })
    );
    assert_eq!((left.end_ms, right.start_ms), (2500, 2700));
  }

  #[test]
  fn cut_identifies_both_placements_even_with_identical_source_frames() {
    let clip: Clip = serde_json::from_value(json!({
      "schema_version": 1, "source_collection": "test", "segment_id": "turn",
      "source_file": "sample.mp4", "start_ms": 0, "end_ms": 2000,
      "description": "Turn", "image_quality": {"score": 4, "reason": "Clear"}
    }))
    .unwrap();
    let output = cut_json(
      [&clip, &clip],
      [100..1500, 100..1500],
      [Some("first"), Some("repeat")],
    )
    .unwrap();
    let cut: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(cut["outgoing"]["segment_id"], "turn");
    assert_eq!(cut["incoming"]["segment_id"], "turn");
    assert_eq!(cut["outgoing"]["shot_id"], "first");
    assert_eq!(cut["incoming"]["shot_id"], "repeat");
  }
}
