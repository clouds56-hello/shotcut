//! Edit timing and limits shared by interactive previews and saved decisions.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Limits {
  pub overlap: u64,
  pub start: u64,
  pub center: u64,
  pub end: u64,
}

impl Limits {
  pub(super) fn new(left: u64, right: u64, handles: Handles) -> Self {
    let start = right.min(handles.outgoing_tail_ms.unwrap_or(u64::MAX));
    let end = left.min(handles.incoming_head_ms.unwrap_or(u64::MAX));
    let center = if start == 0 {
      0
    } else {
      end
        .saturating_mul(2)
        .min(start.saturating_mul(2).saturating_add(1))
    };
    Self {
      overlap: left.min(right),
      start,
      center,
      end,
    }
  }

  pub fn get(self, alignment: Alignment) -> u64 {
    match alignment {
      Alignment::Overlap => self.overlap,
      Alignment::Start => self.start,
      Alignment::Center => self.center,
      Alignment::End => self.end,
    }
  }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TransitionPosition {
  Start,
  FirstThird,
  #[default]
  Middle,
  LastThird,
  End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EditPoint {
  pub row: usize,
  pub transition: Transition,
  pub end_ms: u64,
  pub limits: Limits,
  pub handles: Handles,
}

impl EditPoint {
  pub fn max_duration_ms(self) -> u64 {
    self.limits.get(self.transition.alignment)
  }

  pub fn anchor(self) -> u64 {
    self.end_ms - self.transition.tail_ms()
  }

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

  pub fn fraction(self, time: u64) -> f64 {
    let delta = time.clamp(self.start(), self.end_ms) - self.start();
    delta as f64 / self.transition.duration_ms.max(1) as f64
  }

  pub fn video_progress(self, time: u64) -> f64 {
    self.transition.curve.at(self.fraction(time))
  }

  pub fn time_at(self, position: TransitionPosition) -> u64 {
    let duration = self.transition.duration_ms;
    let third = duration / 3 + u64::from(duration % 3 == 2);
    match position {
      TransitionPosition::Start => self.start(),
      TransitionPosition::FirstThird => self.start() + third,
      TransitionPosition::Middle => self.center(),
      TransitionPosition::LastThird => self.end_ms - third.max(1).min(duration),
      TransitionPosition::End => self.end_ms,
    }
  }

  /// Keep a selected boundary in view during a resize. A cut and a
  /// one-millisecond blend have coincident targets, so prefer the middle.
  pub fn resize_position(self, playhead: u64) -> TransitionPosition {
    if playhead == self.center() {
      TransitionPosition::Middle
    } else if playhead == self.start() {
      TransitionPosition::Start
    } else if playhead == self.end_ms {
      TransitionPosition::End
    } else {
      TransitionPosition::Middle
    }
  }

  pub fn standard(self) -> Transition {
    self.standard_at(self.transition.alignment)
  }

  pub fn standard_at(self, alignment: Alignment) -> Transition {
    Transition {
      kind: TransitionKind::Dissolve,
      alignment,
      curve: self.transition.curve,
      duration_ms: 1000.min(self.limits.get(alignment)),
    }
  }

  pub fn aligned(self, alignment: Alignment, fit: bool) -> Result<Transition, String> {
    let max = self.limits.get(alignment);
    if max == 0 {
      return Err(format!(
        "No room for this alignment. {}",
        alignment.requirement()
      ));
    }
    if self.transition.kind == TransitionKind::Cut {
      return Ok(self.standard_at(alignment));
    }
    let mut next = Transition {
      alignment,
      ..self.transition
    };
    if fit {
      next.duration_ms = next.duration_ms.min(max);
    }
    self.with(next).map(|p| p.transition)
  }

  pub fn with(self, transition: Transition) -> Result<Self, String> {
    transition.validate()?;
    let max = self.limits.get(transition.alignment);
    if transition.duration_ms > max {
      let needs = transition.alignment.requirement();
      return Err(format!(
        "{needs} Up to {max} ms fit after retiming and neighboring transitions."
      ));
    }
    let end_ms = self
      .anchor()
      .checked_add(transition.tail_ms())
      .ok_or("The transition is too long.")?;
    Ok(Self {
      transition,
      end_ms,
      ..self
    })
  }
}

impl Timeline {
  /// Keep one millisecond of each retained shot clear of both neighboring blends.
  pub(super) fn edit_room(&self, row: usize) -> Option<(u64, u64)> {
    let left = self.rows.get(row)?;
    let right = self.rows.get(row + 1)?;
    let head = row
      .checked_sub(1)
      .map_or(left.body.start, |i| self.end_ms(i));
    let tail = right.end_ms - right.outgoing.duration_ms;
    Some((left.body.end - head - 1, tail - right.body.start - 1))
  }

  pub(crate) fn edit_point(&self, row: usize) -> Option<EditPoint> {
    let (a, b) = self.edit_room(row)?;
    let left = &self.rows[row];
    let right = &self.rows[row + 1];
    let handles = Handles::between(left, left.source.end, right, right.source.start);
    Some(EditPoint {
      row,
      end_ms: left.end_ms,
      transition: left.outgoing,
      handles,
      limits: Limits::new(a, b, handles),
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
    self.rebuild_edit(row, next, None)
  }

  pub(super) fn rebuild_edit(
    &self,
    row: usize,
    next: Transition,
    trim: Option<TrimPlan>,
  ) -> Result<Self, String> {
    Self::with_media(self.rows.iter().enumerate().map(|(i, shot)| {
      let mut source = shot.source.clone();
      if let Some(plan) = trim {
        plan.adjust(i, &mut source);
      }
      (
        source,
        shot.speed.clone(),
        if i == row { next } else { shot.outgoing },
        shot.media,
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
      ..Default::default()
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
      (edit.start(), edit.end_ms, edit.max_duration_ms()),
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
    assert_eq!(cut.max_duration_ms(), 0);
    assert!(cut.with(blend(1)).is_err());
    assert!(cut.with(Transition::default()).is_ok());
  }
}
