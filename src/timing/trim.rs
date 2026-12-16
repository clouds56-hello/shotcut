//! A transition can borrow unused media or, with explicit consent, expose
//! more media by shortening the two retained ranges. Never extend the clip.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Handles {
  // A still has no finite source edge. A neighboring edit still limits it.
  pub outgoing_tail_ms: Option<u64>,
  pub incoming_head_ms: Option<u64>,
}

impl Handles {
  pub(super) fn between(left: &ShotTime, out_ms: u64, right: &ShotTime, in_ms: u64) -> Self {
    let tail = left.media.tail(&(left.source.start..out_ms), &left.speed);
    let head = right.media.head(&(in_ms..right.source.end), &right.speed);
    Self {
      outgoing_tail_ms: matches!(left.media, Media::Video { .. }).then_some(tail),
      incoming_head_ms: matches!(right.media, Media::Video { .. }).then_some(head),
    }
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct TrimEdge {
  pub before_ms: u64,
  pub after_ms: u64,
  pub removed_output_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct TrimPlan {
  #[serde(skip)]
  pub edit: EditPoint,
  pub outgoing: TrimEdge,
  pub incoming: TrimEdge,
  pub previous_cut_ms: u64,
  pub duration_ms: u64,
  pub timeline_delta_ms: i128,
}

impl TrimPlan {
  pub fn adjust(&self, row: usize, source: &mut Range<u64>) {
    if row == self.edit.row {
      source.end = self.outgoing.after_ms;
    } else if row == self.edit.row + 1 {
      source.start = self.incoming.after_ms;
    }
  }

  pub fn changes_source(self) -> bool {
    self.outgoing.before_ms != self.outgoing.after_ms
      || self.incoming.before_ms != self.incoming.after_ms
  }
}

#[derive(Clone, Copy)]
enum Side {
  Outgoing,
  Incoming,
}

impl ShotTime {
  fn make_room(&self, side: Side, needed: u64) -> Result<TrimEdge, String> {
    let before_ms = match side {
      Side::Outgoing => self.source.end,
      Side::Incoming => self.source.start,
    };
    let edge = |d| match side {
      Side::Outgoing => before_ms - d,
      Side::Incoming => before_ms + d,
    };
    let available = |d| match side {
      Side::Outgoing => self.media.tail(&(self.source.start..edge(d)), &self.speed),
      Side::Incoming => self.media.head(&(edge(d)..self.source.end), &self.speed),
    };
    if available(0) >= needed {
      return Ok(TrimEdge {
        before_ms,
        after_ms: before_ms,
        removed_output_ms: 0,
      });
    }

    // Available source distance divided by the new edge rate is monotone
    // within one linear speed segment. It can reverse at a speed key. Walk
    // segments inward and binary search only the first one that fits.
    let max = self.source.end - self.source.start - 1;
    let mut from = 0;
    let search = |mut to| {
      if available(to) < needed {
        from = to;
        return None;
      }
      while to - from > 1 {
        let mid = from + (to - from) / 2;
        if available(mid) >= needed {
          to = mid;
        } else {
          from = mid;
        }
      }
      Some(to)
    };
    let keys = self
      .speed
      .keyframes
      .iter()
      .filter(|k| self.source.start < k.source_ms && k.source_ms < self.source.end)
      .map(|k| k.source_ms.abs_diff(before_ms));
    let distance = match side {
      Side::Outgoing => keys.rev().chain([max]).find_map(search),
      Side::Incoming => keys.chain([max]).find_map(search),
    }
    .ok_or_else(|| match side {
      Side::Outgoing => "The outgoing clip has too little footage for this duration.".to_owned(),
      Side::Incoming => "The incoming clip has too little footage for this duration.".to_owned(),
    })?;
    let after_ms = edge(distance);
    let source = match side {
      Side::Outgoing => self.source.start..after_ms,
      Side::Incoming => after_ms..self.source.end,
    };
    let (_, duration) = Curve::compile(&source, &self.speed)?;
    let removed_output_ms = (self.body.end - self.body.start)
      .checked_sub(duration)
      .ok_or("The new edge would lengthen the shot.")?;
    Ok(TrimEdge {
      before_ms,
      after_ms,
      removed_output_ms,
    })
  }
}

impl Timeline {
  /// Check only the two affected curves. Preview and commit both compile
  /// the complete proposed timeline independently before using the result.
  pub(crate) fn trim_plan(&self, row: usize, next: Transition) -> Result<TrimPlan, String> {
    next.validate()?;
    if next.alignment.is_overlap() {
      return Err("Choose start, center or end to trim for a transition.".into());
    }
    let (left_room, right_room) = self.edit_room(row).ok_or("Choose an interior edit.")?;
    let left = &self.rows[row];
    let right = &self.rows[row + 1];
    let outgoing = left.make_room(Side::Outgoing, next.tail_ms())?;
    let incoming = right.make_room(Side::Incoming, next.head_ms())?;
    let a = left_room
      .checked_sub(outgoing.removed_output_ms)
      .ok_or("The outgoing trim would reach the previous transition.")?;
    let b = right_room
      .checked_sub(incoming.removed_output_ms)
      .ok_or("The incoming trim would reach the next transition.")?;
    let handles = Handles::between(left, outgoing.after_ms, right, incoming.after_ms);
    let edit = EditPoint {
      row,
      transition: Transition::default(),
      end_ms: left.body.end - outgoing.removed_output_ms,
      handles,
      limits: Limits::new(a, b, handles),
    }
    .with(next)?;
    let duration_ms = self
      .duration_ms()
      .checked_sub(outgoing.removed_output_ms)
      .and_then(|v| v.checked_sub(incoming.removed_output_ms))
      .and_then(|v| v.checked_add(left.outgoing.ripple_ms()))
      .ok_or("The proposed timeline is too long.")?;
    Ok(TrimPlan {
      edit,
      outgoing,
      incoming,
      previous_cut_ms: self.cut_ms(row + 1),
      duration_ms,
      timeline_delta_ms: i128::from(duration_ms) - i128::from(self.duration_ms()),
    })
  }

  pub(crate) fn can_make_room(&self, point: EditPoint, alignment: Alignment) -> bool {
    !alignment.is_overlap()
      && (point.limits.get(alignment) > 0
        || self
          .trim_plan(
            point.row,
            Transition {
              kind: TransitionKind::Dissolve,
              curve: TransitionCurve::default(),
              alignment,
              duration_ms: if alignment == Alignment::Center { 2 } else { 1 },
            },
          )
          .is_ok())
  }

  pub(crate) fn trim_limits(&self, row: usize) -> Limits {
    Limits {
      overlap: 0,
      start: self.trim_limit(row, Alignment::Start),
      center: self.trim_limit(row, Alignment::Center),
      end: self.trim_limit(row, Alignment::End),
    }
  }

  /// A larger request always needs at least as much extra source and
  /// leaves at most as much of each retained shot available for blending.
  pub(crate) fn trim_limit(&self, row: usize, alignment: Alignment) -> u64 {
    let Some((left, right)) = self.edit_room(row) else {
      return 0;
    };
    if alignment.is_overlap() {
      return 0;
    }
    let mut hi = Limits::new(left, right, Handles::default()).get(alignment);
    let first = if alignment == Alignment::Center { 2 } else { 1 };
    let mut lo = first - 1;
    while lo < hi {
      let n = lo + (hi - lo).div_ceil(2);
      let next = Transition {
        alignment,
        duration_ms: n,
        kind: TransitionKind::Dissolve,
        curve: TransitionCurve::default(),
      };
      if self.trim_plan(row, next).is_ok() {
        lo = n;
      } else {
        hi = n - 1;
      }
    }
    if lo < first { 0 } else { lo }
  }

  pub(crate) fn preview_trim(&self, plan: TrimPlan) -> Result<Self, String> {
    self.rebuild_edit(plan.edit.row, plan.edit.transition, Some(plan))
  }
}
