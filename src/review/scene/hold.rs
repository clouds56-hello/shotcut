//! Expose the tail where a linear, non-looping placement runs out of
//! moving input. An explicit time curve can intentionally hold or reverse.
use super::*;
use crate::render::clock::{frame_at, frame_start};

#[derive(Clone, Copy, Serialize)]
pub(in crate::review) struct Hold {
  pub(super) start_ms: u64,
  pub(super) end_ms: u64,
}

impl Hold {
  pub(in crate::review) fn description(self) -> String {
    format!(
      "Last frame held from {} for {}",
      format_time(self.start_ms),
      format_time(self.end_ms - self.start_ms)
    )
  }
}

pub(super) fn clock(
  p: &Placement,
  local: u64,
  cut_end: u64,
  clips: &HashMap<&str, &Clip>,
) -> Result<(f64, Option<Hold>), String> {
  let duration = p.source.duration(clips)?;
  let hold = tail(p, duration, cut_end, inputs::clip(&p.source, clips));
  Ok((p.time.source_ms(local, duration), hold))
}

// Report direct placements only. Pinned edits own their nested timelines.
pub(in crate::review) fn planned_holds(
  stage: Option<&Stage>,
  cut_end: u64,
  clips: &[Clip],
) -> Result<Vec<Value>, String> {
  let Some(stage) = stage else {
    return Ok(Vec::new());
  };
  let index = clips.iter().map(|c| (c.segment_id.as_str(), c)).collect();
  let mut held = Vec::new();
  for t in &stage.tracks {
    for p in &t.placements {
      let duration = p.source.duration(&index)?;
      if let Some(h) = tail(p, duration, cut_end, inputs::clip(&p.source, &index)) {
        held
          .push(json!({"track":t.id,"placement_id":p.id,"start_ms":h.start_ms,"end_ms":h.end_ms}));
      }
    }
  }
  Ok(held)
}

fn tail(p: &Placement, duration: u64, cut_end: u64, clip: Option<&Clip>) -> Option<Hold> {
  match &p.source {
    Source::Clip { .. } if clip?.image_sha256.is_some() => return None,
    Source::Frames { files, .. } if files.len() < 2 => return None,
    Source::Animation { animation } if animation.frames < 2 => return None,
    Source::Solid { .. } | Source::Light { .. } | Source::Text { .. } => return None,
    _ => (),
  }
  let end_ms = p.end_ms.min(cut_end);
  if end_ms <= p.start_ms {
    return None;
  }
  // Compare on the same absolute frame grid as export. Rounding the
  // placement length and the source duration separately can add a frame.
  let mut hi = frame_at(end_ms - 1);
  let reached = |frame| {
    let at = frame_start(frame);
    at >= p.start_ms && p.time.reached_end(at - p.start_ms, duration)
  };
  if !reached(hi) {
    return None;
  }
  let mut lo = frame_at(p.start_ms);
  while lo < hi {
    let mid = lo + (hi - lo) / 2;
    if reached(mid) {
      hi = mid;
    } else {
      lo = mid + 1;
    }
  }
  Some(Hold {
    start_ms: frame_start(lo),
    end_ms,
  })
}

impl Review {
  pub(in crate::review) fn layer_hold(&self, p: &Placement) -> Option<Hold> {
    let clip = self
      .layer_clip_row(&p.source)
      .map(|i| &self.library.clips[i]);
    tail(p, self.input_duration(p)?, self.tape.duration(), clip)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn frames() -> Placement {
    serde_json::from_value(json!({
      "id":"drawings", "start_ms":130,"end_ms":1200,
      "source":{"kind":"frames","fps":10,"files":["a","b","c","d"]},
    }))
    .unwrap()
  }

  #[test]
  fn tail_begins_on_an_output_frame_and_stops_at_the_cut() {
    let mut p = frames();
    let bounds = |p: &Placement, cut| tail(p, 400, cut, None).map(|h| (h.start_ms, h.end_ms));
    assert_eq!(bounds(&p, 533), None);
    assert_eq!(bounds(&p, 534), Some((533, 534)));
    assert_eq!(bounds(&p, 890), Some((533, 890)));
    assert_eq!(bounds(&p, 2340), Some((533, 1200)));
    p.time.in_ms = 81;
    p.time.out_ms = Some(322);
    p.time.rate = 2.;
    assert_eq!(bounds(&p, 992), Some((266, 992)));
    p.time.rate = 0.2;
    assert_eq!(bounds(&p, 2000), None);
  }

  #[test]
  fn deliberate_freezes_loops_and_single_drawings_have_no_automatic_tail() {
    let mut p = frames();
    p.time.repeat = true;
    assert!(tail(&p, 400, 1600, None).is_none());
    p.time.repeat = false;
    p.time.keys =
      serde_json::from_value(json!([{"time_ms":0,"source_ms":50},{"time_ms":410,"source_ms":400}]))
        .unwrap();
    assert!(tail(&p, 400, 1600, None).is_none());
    p.time.keys.clear();
    if let Source::Frames { files, .. } = &mut p.source {
      files.truncate(1)
    }
    assert!(tail(&p, 100, 1600, None).is_none());
  }
}
