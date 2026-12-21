//! Direct trims are independent of sequence usage and of the current
//! search. Build the ranges once when the source index changes.
use super::*;
use std::sync::Arc;

#[derive(Debug)]
pub struct SelectionSpan {
  pub id: Id,
  pub start: Time,
  pub end: Time,
  furthest_end: Time,
}

#[derive(Default)]
pub struct ClipRanges {
  items: Vec<SelectionSpan>,
  /// Union of overlapping ranges for the recording ruler.
  pub coverage: Arc<[(Time, Time)]>,
}

pub struct Nearby<'a> {
  pub first: usize,
  pub items: &'a [SelectionSpan],
  pub previous: Option<Time>,
  pub next: Option<Time>,
}

impl ClipRanges {
  pub(super) fn push(&mut self, id: Id, start: Time, end: Time) {
    self.items.push(SelectionSpan {
      id,
      start,
      end,
      furthest_end: end,
    });
  }

  pub(super) fn prepare(&mut self) {
    self
      .items
      .sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.id.cmp(&b.id)));
    let mut runs: Vec<(Time, Time)> = vec![];
    for item in &mut self.items {
      if let Some((_, end)) = runs.last_mut()
        && item.start < *end
      {
        *end = (*end).max(item.end);
        item.furthest_end = *end;
      } else {
        runs.push((item.start, item.end));
      }
    }
    self.coverage = runs.into();
  }

  pub fn len(&self) -> usize {
    self.items.len()
  }

  /// Prefer the latest start under the cursor. If a shorter nested clip
  /// has ended, find a longer covering trim without scanning the file.
  pub fn nearby(&self, at: Time) -> Nearby<'_> {
    let items = &self.items;
    let next = items.partition_point(|item| item.start <= at);
    let previous = items.partition_point(|item| item.start < at).checked_sub(1);
    let focus = next
      .checked_sub(1)
      .filter(|&i| at < items[i].end)
      .unwrap_or_else(|| items.partition_point(|item| item.furthest_end <= at));
    let count = items.len().min(4);
    let first = focus.saturating_sub(1).min(items.len() - count);
    Nearby {
      first,
      items: &items[first..first + count],
      previous: previous.map(|i| items[i].start),
      next: items.get(next).map(|item| item.start),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn direct_clips_keep_their_identity_when_their_coverage_overlaps() {
    let mut ranges = ClipRanges::default();
    let time = Time::seconds;
    for (name, start, end) in [
      ("wide", 0, 40),
      ("early", 3, 6),
      ("same", 3, 7),
      ("short", 10, 12),
      ("late", 13, 18),
      ("end", 40, 43),
      ("after", 50, 55),
    ]
    .into_iter()
    .rev()
    {
      ranges.push(name.parse().unwrap(), time(start), time(end));
    }
    ranges.prepare();
    assert_eq!(ranges.len(), 7);
    assert_eq!(
      &*ranges.coverage,
      &[
        (time(0), time(40)),
        (time(40), time(43)),
        (time(50), time(55))
      ]
    );
    let first = ranges.nearby(time(0));
    assert_eq!(first.previous, None);
    assert_eq!(first.next, Some(time(3)));
    let same = ranges.nearby(time(3));
    assert_eq!(same.previous, Some(time(0)));
    assert_eq!(same.next, Some(time(10)));
    assert_eq!(same.items[0].id.as_str(), "early");
    assert_eq!(same.items[1].id.as_str(), "same");
    assert_eq!(ranges.nearby(time(16)).first, 3);
    assert_eq!(ranges.nearby(time(18)).items[0].id.as_str(), "wide");
    assert_eq!(ranges.nearby(time(41)).previous, Some(time(40)));
    assert_eq!(ranges.nearby(time(48)).next, Some(time(50)));
    let last = ranges.nearby(time(55));
    assert_eq!(last.next, None);
    assert_eq!(last.items.last().unwrap().id.as_str(), "after");
  }
}
