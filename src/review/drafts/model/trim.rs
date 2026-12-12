use super::*;

type Intervals = Vec<(usize, Range<u64>)>;

impl Sequence {
  pub(in crate::review) fn intervals(&self, clips: &[Clip]) -> Intervals {
    self
      .indices
      .iter()
      .map(|&index| {
        let clip = &clips[index];
        let range = self
          .trims
          .get(&index)
          .cloned()
          .unwrap_or(clip.start_ms..clip.end_ms);
        (index, range)
      })
      .collect()
  }

  // Work on a private copy. Only the complete, validated result can reach
  // the player, even when the final request in a batch is invalid.
  pub(in crate::review) fn trimmed(
    clips: &[Clip],
    mut shots: Intervals,
    requests: Vec<ShotInput>,
  ) -> Result<Intervals, String> {
    if requests.is_empty() {
      return Err("Choose at least one shot to trim.".into());
    }
    let mut remaining: HashMap<_, _> = shots
      .iter()
      .enumerate()
      .map(|(row, (index, _))| (clips[*index].segment_id.as_str(), row))
      .collect();
    for (position, request) in requests.into_iter().enumerate() {
      let number = position + 1;
      let row = remaining
        .remove(request.segment_id.as_str())
        .ok_or_else(|| {
          format!("Trim {number} repeats a segment or names one outside the active timeline.")
        })?;
      if request.start_ms.is_none() && request.end_ms.is_none() {
        return Err(format!("Specify start_ms or end_ms for trim {number}."));
      }
      let (index, range) = &mut shots[row];
      let clip = &clips[*index];
      let start = request.start_ms.unwrap_or(range.start);
      let end = request.end_ms.unwrap_or(range.end);
      if start < clip.start_ms || end > clip.end_ms || start >= end {
        return Err(format!(
          "Trim {number} must keep a nonempty interval within {}..{} ms.",
          clip.start_ms, clip.end_ms
        ));
      }
      *range = start..end;
    }
    shots
      .iter()
      .try_fold(0u64, |total, (_, range)| {
        total.checked_add(range.end - range.start)
      })
      .ok_or("The edit is too long.")?;
    Ok(shots)
  }
}

#[cfg(test)]
mod tests {
  use super::{super::tests::source, *};
  use serde_json::json;

  #[test]
  fn edits_use_retained_edges_in_timeline_order_and_can_restore_handles() {
    let clips = [source("one"), source("two")];
    let shots = vec![(1, 600..1250), (0, 700..1100)];
    let requests = serde_json::from_value(json!([
      {"segment_id":"one", "end_ms":1800},
      {"segment_id":"two", "start_ms":500}
    ]))
    .unwrap();
    assert_eq!(
      Sequence::trimmed(&clips, shots, requests).unwrap(),
      [(1, 500..1250), (0, 700..1800)]
    );
  }

  #[test]
  fn invalid_batches_cannot_create_partial_or_overflowing_edits() {
    let mut clips = [source("one"), source("two"), source("unused")];
    clips[1].end_ms = u64::MAX;
    let shots = vec![(0, 500..1800), (1, 500..1500)];
    for request in [
      json!({"segment_id":"one", "end_ms":1300}),
      json!({"segment_id":"two"}),
      json!({"segment_id":"unused", "end_ms":1400}),
      json!({"segment_id":"two", "start_ms":499}),
      json!({"segment_id":"two", "end_ms":500}),
      json!({"segment_id":"two", "end_ms":u64::MAX}),
    ] {
      let requests = serde_json::from_value(json!([
        {"segment_id":"one", "start_ms":600}, request
      ]))
      .unwrap();
      assert!(Sequence::trimmed(&clips, shots.clone(), requests).is_err());
    }
    assert!(Sequence::trimmed(&clips, shots, vec![]).is_err());
  }
}
