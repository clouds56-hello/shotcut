//! Resolve key times once for each distinct shot. The same cut may be
//! placed more than once or participate in a dissolve at either end.
use super::*;
use review_core::{Cut, Project};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Default)]
pub struct CameraTrack {
  pub count: usize,
  /// Number of placements supported by a direct clip framing.
  pub suggested: usize,
  pub originals: usize,
  pub strips: Vec<CameraStrip>,
  by_shot: BTreeMap<Id, Arc<[Time]>>,
}

pub struct CameraStrip {
  pub index: usize,
  pub keys: Arc<[Time]>,
  /// Opposite sides of a dissolve share one track without hiding keys.
  pub shift: i8,
}

impl CameraTrack {
  pub fn build(project: &Project, cuts: &[Cut]) -> Self {
    let mut track = Self::default();
    for (index, cut) in cuts.iter().enumerate() {
      track.originals += usize::from(project.shot_original(&cut.shot).is_some());
      track.suggested += usize::from(project.shot_has_suggestion(&cut.shot));
      let keys = track
        .by_shot
        .entry(cut.shot.clone())
        .or_insert_with(|| Self::times(project, &cut.shot));
      if keys.is_empty() {
        continue;
      }
      let mut shift = 0;
      if let Some(last) = track.strips.last_mut()
        && cuts[last.index]
          .span
          .end()
          .is_ok_and(|end| end > cut.span.start)
      {
        if last.shift == 0 {
          last.shift = -1;
        }
        shift = -last.shift;
      }
      track.count += keys.len();
      track.strips.push(CameraStrip {
        index,
        keys: keys.clone(),
        shift,
      });
    }
    track
  }

  fn times(project: &Project, id: &Id) -> Arc<[Time]> {
    project
      .camera_keys(id)
      .unwrap_or_default()
      .into_iter()
      .map(|key| key.at)
      .collect()
  }

  pub fn keys(&self, project: &Project, id: &Id) -> Arc<[Time]> {
    self
      .by_shot
      .get(id)
      .cloned()
      .unwrap_or_else(|| Self::times(project, id))
  }
}
