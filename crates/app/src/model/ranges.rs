//! The source clock stays independent of the parked sequence. Cache
//! merged coverage for drawing while keeping every authored use and
//! distinct start for inspection and navigation.
use super::Model;
use review_core::{GradeTarget, Id, InputOccurrence, Occurrence, SampleWindow, Time, UseOpacity};
use std::sync::Arc;

#[derive(Default)]
pub struct Occurrences {
  pub items: Vec<InputOccurrence>,
  pub here: Arc<[SampleWindow]>,
  pub elsewhere: Arc<[SampleWindow]>,
  starts: Vec<Time>,
}

impl Occurrences {
  pub(super) fn new(items: Vec<InputOccurrence>, sequence: Option<&Id>) -> Self {
    let mut here = Vec::new();
    let mut elsewhere = Vec::new();
    let mut starts = Vec::new();
    for item in &items {
      if item.route.enabled
        && let Some(input) = item.input_window
      {
        if Some(&item.route.sequence) == sequence {
          here.push(input);
        } else {
          elsewhere.push(input);
        }
        starts.push(input.start);
      }
    }
    SampleWindow::merge(&mut here);
    SampleWindow::merge(&mut elsewhere);
    starts.sort_unstable();
    starts.dedup();
    Self {
      items,
      here: here.into(),
      elsewhere: elsewhere.into(),
      starts,
    }
  }

  pub fn len(&self) -> usize {
    self.items.len()
  }

  pub fn is_empty(&self) -> bool {
    self.items.is_empty()
  }

  pub fn has_ranges(&self) -> bool {
    !self.starts.is_empty()
  }

  pub fn start(&self, at: Time, forward: bool) -> Option<Time> {
    let index = if forward {
      self.starts.partition_point(|&t| t <= at)
    } else {
      self.starts.partition_point(|&t| t < at).checked_sub(1)?
    };
    self.starts.get(index).copied()
  }
}

/// One use may span a long freeze in the sequence. Keep the exact
/// parked frame there before considering the first inverse mapping.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UseTime {
  Here,
  Match,
  Middle,
  Active,
  Zero,
  Unresolved,
  Start,
  Disabled,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct UseTarget {
  pub sequence: Id,
  pub placement: Option<Id>,
  pub at: Time,
  pub timing: UseTime,
  pub layer: Option<Id>,
  pub grade: Option<GradeTarget>,
}

#[derive(Clone, Copy)]
pub struct SourceSample {
  pub shown: Time,
  pub still: bool,
}

impl SourceSample {
  pub fn matches_shot(self, item: &InputOccurrence, sequence: Option<&Id>) -> bool {
    item.route.enabled
      && !matches!(item.opacity, Some(UseOpacity::Zero))
      && item.route.shot.is_some()
      && Some(&item.route.sequence) == sequence
      && (self.still
        || item
          .input_window
          .is_some_and(|window| window.contains(self.shown)))
  }

  fn destination(self, route: &Occurrence, parked: Option<Time>) -> (Time, UseTime) {
    if let Some(at) = parked
      && route
        .input_time(at)
        .ok()
        .flatten()
        .is_some_and(|sample| self.still || self.shown == sample)
    {
      return (at, UseTime::Here);
    }
    if self.still {
      let middle = route
        .span
        .duration
        .portion(1, 2)
        .and_then(|offset| route.span.start.plus(offset))
        .unwrap_or(route.span.start);
      (middle, UseTime::Middle)
    } else if let Ok(Some(at)) = route.sequence_time(self.shown) {
      (at, UseTime::Match)
    } else {
      (route.span.start, UseTime::Start)
    }
  }
}

impl Model {
  pub fn source_sample(&self, shown: Time) -> SourceSample {
    SourceSample {
      shown,
      still: self.duration() == Time::ZERO,
    }
  }

  pub fn use_target(&self, item: &InputOccurrence, sample: SourceSample) -> UseTarget {
    let usage = &item.route;
    let parked = (self.sequence.as_ref() == Some(&usage.sequence)).then_some(self.at);
    let (at, timing) = sample.destination(usage, parked);
    let (at, timing) = match item.opacity {
      Some(UseOpacity::Zero) => (at, UseTime::Zero),
      Some(UseOpacity::Unresolved) => (at, UseTime::Unresolved),
      Some(UseOpacity::Sample { at: active })
        if timing != UseTime::Here
          || !matches!(self.project.route_opacity(usage,at),Ok(Some(opacity)) if opacity>0.) =>
      {
        (active, UseTime::Active)
      }
      _ => (at, timing),
    };
    let layer = usage
      .shot
      .as_ref()
      .filter(|_| usage.post.is_none())
      .and_then(|shot| {
        let root = &self.project.shot(shot).ok()?.source;
        let obj = &self.project.get(root).ok()?.object;
        let layer = usage.layers.first()?;
        (obj.stage().is_some() && obj.layer(layer).is_some()).then(|| layer.clone())
      });
    let grade = usage
      .grade
      .as_ref()
      .zip(usage.post.as_ref())
      .map(|(pass, owner)| GradeTarget {
        owner: owner.clone(),
        pass: pass.clone(),
      });
    UseTarget {
      sequence: usage.sequence.clone(),
      placement: usage.shot.as_ref().map(|_| usage.placement.clone()),
      at,
      timing: if usage.enabled {
        timing
      } else {
        UseTime::Disabled
      },
      layer,
      grade,
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use review_core::{Occurrence, Span};

  #[test]
  fn separate_source_starts_survive_overlapping_and_disabled_uses() {
    let t = Time::seconds;
    let route = |sequence: &str, start, end, enabled| InputOccurrence {
      opacity: None,
      route: Occurrence {
        sequence: sequence.parse().unwrap(),
        placement: "take".parse().unwrap(),
        shot: None,
        layers: vec![],
        layer_owners: vec![],
        post: None,
        binding: None,
        grade: None,
        span: Span {
          start: t(0),
          duration: t(1),
        },
        offset: t(start),
        clocks: vec![],
        enabled,
      },
      input_window: Some(SampleWindow {
        start: t(start),
        end: t(end),
        includes_end: start == end,
      }),
    };
    let film = "film".parse().unwrap();
    let list = Occurrences::new(
      vec![
        route("film", 8, 8, true),
        route("film", 2, 5, true),
        route("other", 2, 7, true),
        route("film", 1, 4, true),
        route("other", 6, 10, false),
      ],
      Some(&film),
    );
    assert_eq!(list.len(), 5);
    assert_eq!(list.starts, [t(1), t(2), t(8)]);
    assert_eq!(list.here.len(), 2);
    assert!(list.here[0].contains(t(4)));
    assert!(!list.here[0].contains(t(5)));
    assert!(list.here[1].contains(t(8)));
    assert_eq!(list.elsewhere.len(), 1);
    assert!(!list.elsewhere[0].contains(t(7)));
    assert_eq!(list.start(t(1), false), None);
    assert_eq!(list.start(t(1), true), Some(t(2)));
    assert_eq!(list.start(t(2), false), Some(t(1)));
    assert_eq!(list.start(t(3), false), Some(t(2)));
    assert_eq!(list.start(t(8), true), None);
  }
}
