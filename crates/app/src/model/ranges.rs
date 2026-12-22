//! The source clock stays independent of the parked sequence. Cache
//! merged coverage for drawing while keeping every authored use and
//! distinct start for inspection and navigation.
use review_core::{Id, InputOccurrence, SampleWindow, Time};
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

#[cfg(test)]
mod tests {
  use super::*;
  use review_core::{Occurrence, Span};

  #[test]
  fn separate_source_starts_survive_overlapping_and_disabled_uses() {
    let t = Time::seconds;
    let route = |sequence: &str, start, end, enabled| InputOccurrence {
      route: Occurrence {
        sequence: sequence.parse().unwrap(),
        placement: "take".parse().unwrap(),
        shot: None,
        layers: vec![],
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
