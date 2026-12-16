//! Transitions overlap two retained shots. The end of the outgoing shot
//! stays put and the incoming shot and everything after it move together.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EditPoint {
  pub row: usize,
  pub transition: Transition,
  pub end_ms: u64,
  pub max_duration_ms: u64,
}

impl EditPoint {
  pub fn start(self) -> u64 {
    self.end_ms - self.transition.duration_ms
  }

  pub fn center(self) -> u64 {
    self.start()
      + match self.transition.duration_ms {
        0 | 1 => 0,
        n => n.div_ceil(2),
      }
  }

  pub fn standard(self) -> Transition {
    Transition {
      kind: TransitionKind::Dissolve,
      duration_ms: 1000.min(self.max_duration_ms),
    }
  }

  pub fn with(self, transition: Transition) -> Result<Self, String> {
    transition.validate()?;
    if transition.duration_ms > self.max_duration_ms {
      return Err(format!(
        "These shots allow up to {} ms after speed changes and neighboring transitions.",
        self.max_duration_ms
      ));
    }
    Ok(Self { transition, ..self })
  }
}

impl Timeline {
  pub(crate) fn edit_point(&self, row: usize) -> Option<EditPoint> {
    let left = self.rows.get(row)?;
    let right = self.rows.get(row + 1)?;
    let head = row.checked_sub(1).map_or(left.start_ms, |i| self.end_ms(i));
    let tail = right.end_ms - right.outgoing.duration_ms;
    // Leave one millisecond on each shot outside both adjacent overlaps.
    let limit = (left.end_ms - head).min(tail - right.start_ms) - 1;
    Some(EditPoint {
      row,
      end_ms: left.end_ms,
      transition: left.outgoing,
      max_duration_ms: limit,
    })
  }

  /// Inside an overlap always use that pair. Between two overlaps measure
  /// the distance to their nearest edges. Break ties toward the next edit.
  pub(crate) fn nearest_edit(&self, time: u64) -> Option<EditPoint> {
    let row = self
      .rows
      .partition_point(|r| r.start_ms <= time)
      .checked_sub(1)?;
    let previous = row.checked_sub(1).and_then(|r| self.edit_point(r));
    let next = self.edit_point(row);
    match (previous, next) {
      (Some(a), Some(b)) if time.saturating_sub(a.end_ms) < b.start().saturating_sub(time) => {
        Some(a)
      }
      (_, Some(b)) => Some(b),
      _ => previous,
    }
  }

  /// Build on the preview worker. The original shot rows and their source
  /// clocks stay valid for decoder reuse throughout the gesture.
  pub(crate) fn preview_edit(&self, row: usize, next: Transition) -> Result<Self, String> {
    self
      .edit_point(row)
      .ok_or("Choose an interior edit.")?
      .with(next)?;
    Self::new(self.rows.iter().enumerate().map(|(i, shot)| {
      (
        shot.source.clone(),
        shot.speed.clone(),
        if i == row { next } else { shot.outgoing },
      )
    }))
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  fn blend(duration_ms: u64) -> Transition {
    Transition {
      kind: TransitionKind::Dissolve,
      duration_ms,
    }
  }

  #[test]
  fn transition_edits_reserve_both_neighbors_and_follow_retimed_output() {
    let normal = Speed::default();
    let fast = Speed {
      rate: 2.,
      ..Speed::default()
    };
    let held = Speed {
      keyframes: vec![SpeedKey {
        source_ms: 350,
        rate: 1.,
        hold_ms: 100,
      }],
      ..Speed::default()
    };
    let tape = Timeline::new([
      (0..1000, normal.clone(), blend(150)),
      (0..1200, fast, blend(100)),
      (0..600, held, blend(270)),
      (0..500, normal, Transition::default()),
    ])
    .unwrap();
    let edit = tape.edit_point(1).unwrap();
    assert_eq!(
      (edit.start(), edit.end_ms, edit.max_duration_ms),
      (1350, 1450, 429)
    );
    assert_eq!(edit.standard(), blend(429));
    assert!(edit.with(blend(430)).is_err());
    assert!(edit.with(blend(u64::MAX)).is_err());
    for duration in [0, 1, 2, 3, 100, 429] {
      let t = if duration == 0 {
        Transition::default()
      } else {
        blend(duration)
      };
      let point = edit.with(t).unwrap();
      let next = tape.preview_edit(1, t).unwrap();
      assert_eq!(next.edit_point(1), Some(point));
      assert_eq!(point.start(), next.start_ms(2));
      assert_eq!(next.duration_ms() + duration, tape.duration_ms() + 100);
      assert_eq!(next.nearest_edit(point.center()), Some(point));
      if duration > 0 {
        assert_eq!(point.center(), next.transition_midpoint(1));
        assert_eq!(next.nearest_edit(point.end_ms - 1), Some(point));
      }
    }
    assert_eq!(tape.nearest_edit(1175).unwrap().row, 1);
    assert_eq!(tape.nearest_edit(1174).unwrap().row, 0);
    assert!(tape.edit_point(3).is_none());
  }

  #[test]
  fn transition_edits_handle_a_single_shot_and_a_one_millisecond_neighbor() {
    let single = Timeline::identity(std::iter::once(0..10));
    assert!(single.nearest_edit(0).is_none());
    let short = Timeline::identity([0..1, 10..110].into_iter());
    let cut = short.nearest_edit(100).unwrap();
    assert_eq!(cut.max_duration_ms, 0);
    assert!(cut.with(blend(1)).is_err());
    assert!(cut.with(Transition::default()).is_ok());
  }
}
