//! A long bed can span thousands of short cues. Index each subtree by its
//! latest end as well as its first start, then restore authored mix order.
use crate::{Span, Time, TimeError};
use std::{ops::Range, sync::Arc};

#[derive(Clone, Debug, PartialEq)]
struct Entry {
  position: usize,
  start: Time,
  end: Time,
  latest: Time,
}

fn build(rows: &mut [Entry]) -> Time {
  if rows.is_empty() {
    return Time::ZERO;
  }
  let (before, rest) = rows.split_at_mut(rows.len() / 2);
  let (root, after) = rest.split_first_mut().unwrap();
  root.latest = root.end.max(build(before)).max(build(after));
  root.latest
}

fn collect(rows: &[Entry], at: Time, until: Option<Time>, out: &mut Vec<usize>) {
  if rows.is_empty() {
    return;
  }
  let past = |t| until.map_or(t > at, |end| t >= end);
  let mid = rows.len() / 2;
  let node = &rows[mid];
  if node.latest <= at || past(rows[0].start) {
    return;
  }
  collect(&rows[..mid], at, until, out);
  if !past(node.start) {
    if at < node.end {
      out.push(node.position);
    }
    collect(&rows[mid + 1..], at, until, out);
  }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SoundIndex(Arc<[Entry]>);

impl SoundIndex {
  pub fn new(spans: impl IntoIterator<Item = Span>) -> Result<Self, TimeError> {
    let mut rows = spans
      .into_iter()
      .enumerate()
      .map(|(position, span)| {
        Ok(Entry {
          position,
          start: span.start,
          end: span.end()?,
          latest: Time::ZERO,
        })
      })
      .collect::<Result<Vec<_>, TimeError>>()?;
    rows.sort_unstable_by_key(|r| (r.start, r.position));
    build(&mut rows);
    Ok(Self(rows.into()))
  }

  pub fn at(&self, at: Time) -> Vec<usize> {
    let mut result = Vec::new();
    collect(&self.0, at, None, &mut result);
    result.sort_unstable();
    result
  }

  pub fn during(&self, range: Range<Time>, out: &mut Vec<usize>) {
    out.clear();
    if range.start < range.end {
      collect(&self.0, range.start, Some(range.end), out);
      out.sort_unstable();
    }
  }
}
