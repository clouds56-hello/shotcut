//! V1 boundaries are edit decisions. The dominant picture can change
//! before or after a cut when a transition is aligned to one side.
use super::Timeline;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Boundary {
  pub tape_ms: u64,
  // Index of the incoming placement. Zero is the start, len is the end.
  pub incoming: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Boundaries {
  pub previous: Option<Boundary>,
  pub current: Option<Boundary>,
  pub next: Option<Boundary>,
}

impl Boundaries {
  pub fn adjacent(self, forward: bool) -> Option<Boundary> {
    if forward { self.next } else { self.previous }
  }
}

impl Timeline {
  pub(crate) fn boundaries(&self, time: u64) -> Boundaries {
    if self.rows.is_empty() {
      return Boundaries::default();
    }
    let len = self.rows.len();
    let point = |i| Boundary {
      incoming: i,
      tape_ms: if i == len {
        self.duration_ms()
      } else {
        self.cut_ms(i)
      },
    };
    if time >= self.duration_ms() {
      return Boundaries {
        previous: Some(point(len - 1)),
        current: Some(point(len)),
        next: None,
      };
    }
    // Only two sources can overlap. Before the edit in that overlap the
    // last placement to start still belongs to the next V1 block.
    let mut i = self.rows.partition_point(|r| r.start_ms <= time) - 1;
    if self.cut_ms(i) > time {
      i -= 1;
    }
    let left = point(i);
    let exact = left.tape_ms == time;
    Boundaries {
      previous: if exact {
        i.checked_sub(1).map(point)
      } else {
        Some(left)
      },
      current: exact.then_some(left),
      next: Some(point(i + 1)),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::timing::{Alignment, Speed, Transition, TransitionKind};

  #[test]
  fn include_both_ends_without_repeating_an_exact_boundary() {
    assert_eq!(Timeline::default().boundaries(0), Boundaries::default());
    let t = Timeline::identity([5..105, 100..101, 250..360].into_iter());
    let times = |at| {
      let b = t.boundaries(at);
      [b.previous, b.current, b.next].map(|p| p.map(|v| v.tape_ms))
    };
    assert_eq!(times(0), [None, Some(0), Some(100)]);
    assert_eq!(times(2), [Some(0), None, Some(100)]);
    assert_eq!(times(100), [Some(0), Some(100), Some(101)]);
    assert_eq!(times(101), [Some(100), Some(101), Some(211)]);
    assert_eq!(times(211), [Some(101), Some(211), None]);
  }

  #[test]
  fn use_the_v1_edit_across_a_retimed_transition() {
    for (alignment, cut) in [
      (Alignment::Overlap, 450),
      (Alignment::Start, 500),
      (Alignment::Center, 500),
      (Alignment::End, 500),
    ] {
      let blend = Transition {
        kind: TransitionKind::Dissolve,
        alignment,
        duration_ms: 101,
        ..Transition::default()
      };
      let t = Timeline::new([
        (
          200..1200,
          Speed {
            rate: 2.,
            ..Default::default()
          },
          blend,
        ),
        (2000..3000, Speed::default(), Transition::default()),
      ])
      .unwrap();
      let boundary = Some(Boundary {
        tape_ms: cut,
        incoming: 1,
      });
      assert_eq!(t.boundaries(cut - 1).next, boundary);
      assert_eq!(t.boundaries(cut).current, boundary);
      assert_eq!(t.boundaries(cut + 1).previous, boundary);
      assert_eq!(t.boundaries(cut).previous.unwrap().tape_ms, 0);
      assert_eq!(t.boundaries(cut).next.unwrap().tape_ms, t.duration_ms());
    }
  }
}
