//! The source clock stays independent of the parked sequence. Cache
//! merged coverage for drawing while keeping every authored use and
//! distinct start for inspection and navigation.
use super::Model;
use review_core::{GradeTarget, Id, InputOccurrence, Occurrence, SampleWindow, Time, UseOpacity};
use std::{collections::HashMap, sync::Arc};

#[derive(Default)]
pub struct Occurrences {
  pub items: Vec<InputOccurrence>,
  /// Project order by first use. Indices still refer to the public,
  /// chronologically ordered occurrences, including interleaved shots.
  pub groups: Vec<Vec<usize>>,
  pub here: Arc<[SampleWindow]>,
  pub elsewhere: Arc<[SampleWindow]>,
  starts: Vec<Time>,
}

impl Occurrences {
  pub(super) fn new(items: Vec<InputOccurrence>, sequence: Option<&Id>) -> Self {
    let mut shots = HashMap::new();
    let mut groups = Vec::<Vec<usize>>::new();
    let mut here = Vec::new();
    let mut elsewhere = Vec::new();
    let mut starts = Vec::new();
    for (index, item) in items.iter().enumerate() {
      let route = &item.route;
      // A shot may use one input through many layers and nested clocks.
      // Sound and sequence overlays keep their independent destinations.
      let next = groups.len();
      let group = if route.shot.is_some() {
        *shots
          .entry((&route.sequence, &route.placement))
          .or_insert(next)
      } else {
        next
      };
      if group == next {
        groups.push(Vec::new());
      }
      groups[group].push(index);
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
      groups,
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

  pub fn summary(&self, sample: SourceSample, sequence: Option<&Id>) -> UseSummary {
    let mut summary = UseSummary {
      project_uses: self.len(),
      ..Default::default()
    };
    for group in &self.groups {
      summary.project_shots += usize::from(self.items[group[0]].route.shot.is_some());
      let previous = summary.matches;
      for &index in group {
        match sample.classify(&self.items[index], sequence) {
          Eligibility::Match => {
            summary.matches += 1;
            // The first qualifying layer can be later than a different shot.
            summary.first_match = Some(summary.first_match.unwrap_or(index).min(index));
          }
          Eligibility::Elsewhere => summary.excluded.other_sequences += 1,
          Eligibility::OutsideShot => summary.excluded.outside_shots += 1,
          Eligibility::Disabled => summary.excluded.disabled += 1,
          Eligibility::Transparent => summary.excluded.zero_opacity += 1,
          Eligibility::OutsideSample => summary.excluded.outside_sample += 1,
        }
      }
      summary.matching_shots += usize::from(summary.matches > previous);
    }
    summary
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

/// Each project use is counted exactly once, even when more than one
/// condition prevents it from matching the current source frame.
#[derive(Default, Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub struct ExcludedUses {
  pub other_sequences: usize,
  pub outside_shots: usize,
  pub disabled: usize,
  pub zero_opacity: usize,
  pub outside_sample: usize,
}

#[derive(Default, Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub struct UseSummary {
  pub project_uses: usize,
  pub project_shots: usize,
  pub matches: usize,
  pub matching_shots: usize,
  pub first_match: Option<usize>,
  pub excluded: ExcludedUses,
}

#[derive(PartialEq)]
enum Eligibility {
  Match,
  Elsewhere,
  OutsideShot,
  Disabled,
  Transparent,
  OutsideSample,
}

#[derive(Clone, Copy)]
pub struct SourceSample {
  pub shown: Time,
  pub still: bool,
}

impl SourceSample {
  pub fn matches_shot(self, item: &InputOccurrence, sequence: Option<&Id>) -> bool {
    self.classify(item, sequence) == Eligibility::Match
  }

  fn classify(self, item: &InputOccurrence, sequence: Option<&Id>) -> Eligibility {
    if Some(&item.route.sequence) != sequence {
      Eligibility::Elsewhere
    } else if item.route.shot.is_none() {
      Eligibility::OutsideShot
    } else if !item.route.enabled {
      Eligibility::Disabled
    } else if matches!(item.opacity, Some(UseOpacity::Zero)) {
      Eligibility::Transparent
    } else if !self.still && !item.input_window.is_some_and(|w| w.contains(self.shown)) {
      Eligibility::OutsideSample
    } else {
      Eligibility::Match
    }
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
  fn group_interleaved_layers_by_placement_without_changing_use_indices() {
    let t = Time::seconds;
    let film: Id = "film".parse().unwrap();
    let shot: Id = "wide".parse().unwrap();
    let sample = SourceSample {
      shown: t(4),
      still: false,
    };
    let make = |sequence: &str, placement: &str| InputOccurrence {
      route: Occurrence {
        sequence: sequence.parse().unwrap(),
        placement: placement.parse().unwrap(),
        shot: Some(shot.clone()),
        layers: vec![],
        layer_owners: vec![],
        post: None,
        binding: None,
        grade: None,
        span: Span {
          start: t(0),
          duration: t(6),
        },
        offset: t(0),
        clocks: vec![],
        enabled: true,
      },
      opacity: None,
      input_window: Some(SampleWindow {
        start: t(0),
        end: t(6),
        includes_end: false,
      }),
    };
    let mut items = vec![
      make("film", "left"),
      make("film", "right"),
      make("film", "left"),
      make("film", "left"),
      make("other", "left"),
      make("film", "left"),
      make("film", "sound"),
      make("film", "last"),
    ];
    items[0].input_window.as_mut().unwrap().end = t(4);
    items[3].route.enabled = false;
    items[4].route.enabled = false;
    items[6].route.shot = None;
    items[7].opacity = Some(UseOpacity::Zero);
    let uses = Occurrences::new(items, Some(&film));
    assert_eq!(
      uses.groups,
      [vec![0, 2, 3, 5], vec![1], vec![4], vec![6], vec![7]]
    );
    let result = uses.summary(sample, Some(&film));
    assert_eq!(
      result,
      UseSummary {
        project_uses: 8,
        project_shots: 4,
        matches: 3,
        matching_shots: 2,
        first_match: Some(1),
        excluded: ExcludedUses {
          disabled: 1,
          other_sequences: 1,
          zero_opacity: 1,
          outside_shots: 1,
          outside_sample: 1
        }
      }
    );
    let other = uses.summary(
      SourceSample {
        still: true,
        ..sample
      },
      Some(&film),
    );
    assert_eq!(other.matches, 4);
    assert_eq!(other.first_match, Some(0));
    assert_eq!(other.matching_shots, 2);
    assert_eq!(uses.summary(sample, None).excluded.other_sequences, 8);
  }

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
