use super::{Look, Model};
use review_core::{Cut, Id, Project, Stitch, Time};
use std::{collections::BTreeMap, sync::Arc};

/// An author can change the angle, trim, or playback speed without
/// breaking the underlying take. Compare the exact two recording
/// boundaries, including the unsampled end of the outgoing shot.
#[derive(Clone, Copy)]
struct Take<'a> {
  recording: &'a Id,
  stitch: Stitch,
  start: Time,
  end: Time,
}

impl<'a> Take<'a> {
  fn of(project: &'a Project, cut: &Cut) -> Option<Self> {
    let shot = project.shot(&cut.shot).ok()?;
    let media = project.panorama_media(&shot.source)?;
    let (recording, trim) = project
      .clip(&shot.source)
      .map_or((&shot.source, Time::ZERO), |clip| {
        (&clip.source, clip.span.start)
      });
    let camera = shot
      .camera
      .recorded_panorama(media.water_calibration().is_some());
    let start = trim.plus(shot.offset).ok()?;
    let end = start.plus(shot.time_map.extent(shot.duration)).ok()?;
    Some(Self {
      recording,
      stitch: camera.panorama()?.stitch,
      start,
      end,
    })
  }

  fn joins(&self, next: &Self) -> bool {
    self.recording == next.recording && self.stitch == next.stitch && self.end == next.start
  }
}

impl Look {
  /// Resolve once per choice or timeline change. Queued frames and the
  /// monitor can then check the same placement IDs without a playhead.
  pub(crate) fn bind(mut self, model: &Model) -> Option<Self> {
    self.through = None;
    let Some(anchor) = self.placement.as_ref() else {
      return Some(self);
    };
    let sequence = model.sequence.as_ref()?;
    let at = model.project.shot_position(sequence, anchor)?;
    let cuts = &model.cuts;
    if cuts.get(at)?.shot != self.shot {
      return None;
    }
    if self.camera.panorama()?.follow.is_none() || cuts.len() < 2 {
      return Some(self);
    }
    let take = |i| Take::of(&model.project, &cuts[i]);
    let mut first = at;
    let mut last = at;
    let Some(current) = take(at) else {
      return Some(self);
    };
    let mut right = current;
    while first > 0
      && cuts[first].transition.is_none()
      && let Some(left) = take(first - 1)
      && left.joins(&right)
    {
      first -= 1;
      right = left;
    }
    let mut left = current;
    while last + 1 < cuts.len()
      && cuts[last + 1].transition.is_none()
      && let Some(right) = take(last + 1)
      && left.joins(&right)
    {
      last += 1;
      left = right;
    }
    if first != last {
      let uses: BTreeMap<_, _> = cuts[first..=last]
        .iter()
        .map(|c| (c.placement.clone(), c.shot.clone()))
        .collect();
      self.through = Some(Arc::new(uses));
    }
    Some(self)
  }

  pub(crate) fn covers(&self, placement: Option<&Id>, shot: &Id) -> bool {
    self.matches(placement, shot)
      || self
        .through
        .as_ref()
        .is_some_and(|uses| placement.and_then(|id| uses.get(id)) == Some(shot))
  }

  pub(crate) fn affected(&self, changed: &std::collections::BTreeSet<Id>) -> bool {
    changed.contains(&self.shot)
      || self
        .through
        .as_ref()
        .is_some_and(|uses| uses.values().any(|id| changed.contains(id)))
  }
}
