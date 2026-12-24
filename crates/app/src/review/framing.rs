//! One cancellable scan per monitor. Keep the native view small even
//! when the timeline contains many short, disjoint guides.
use super::scan::Scan;
use crate::{job::Job, model::Model};
use review_core::{FramingRange, FramingRanges, Id, Time};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;

#[derive(Default)]
pub struct FramingReview(Scan<Id, Report>);

pub struct Report {
  pub data: FramingRanges,
  /// Timeline paint only. Retain both active placements in data.
  pub spans: Vec<(Time, Time)>,
  placements: BTreeMap<Id, Worst>,
}

#[derive(serde::Serialize)]
pub struct Outside<'a> {
  pub count: usize,
  pub peak: &'a FramingRange,
}

struct Worst {
  count: usize,
  index: usize,
}

impl Report {
  fn new(data: FramingRanges) -> Self {
    let mut spans: Vec<_> = data.ranges.iter().map(|r| (r.start, r.end)).collect();
    spans.sort_unstable();
    let mut merged = Vec::<(Time, Time)>::new();
    for (start, end) in spans {
      if let Some(last) = merged.last_mut()
        && last.1 >= start
      {
        last.1 = last.1.max(end);
      } else {
        merged.push((start, end));
      }
    }
    // One peak per placement for the ordered review. Repeated
    // uses have independent intervals. At equal distances keep the
    // earliest reading on the output clock.
    let mut placements = BTreeMap::<Id, Worst>::new();
    for (index, range) in data.ranges.iter().enumerate() {
      let Some(id) = &range.placement else {
        continue;
      };
      let hit = placements
        .entry(id.clone())
        .or_insert(Worst { count: 0, index });
      hit.count += 1;
      if range.pixels > data.ranges[hit.index].pixels {
        hit.index = index;
      }
    }
    Self {
      data,
      spans: merged,
      placements,
    }
  }

  pub fn worst(&self, placement: &Id) -> Option<Outside<'_>> {
    let hit = self.placements.get(placement)?;
    Some(Outside {
      count: hit.count,
      peak: &self.data.ranges[hit.index],
    })
  }

  pub fn nearby(&self, m: &Model) -> Nearby<'_> {
    let ranges = &self.data.ranges;
    let at = m.current();
    let first = ranges.partition_point(|r| r.peak_at < at);
    let place = m
      .inspected_cut()
      .filter(|_| m.source.is_none())
      .map(|c| &c.placement);
    // At a dissolve the same tick can have two peaks. Inspect each
    // side in order, even when the seek itself will not move the head.
    let end = first + ranges[first..].partition_point(|r| r.peak_at == at);
    let exact = ranges[first..end]
      .iter()
      .position(|r| r.placement.as_ref() == place)
      .map(|i| i + first);
    let previous = exact.unwrap_or(end);
    Nearby {
      current: exact.map(|i| i + 1),
      previous: previous.checked_sub(1).and_then(|i| ranges.get(i)),
      next: ranges.get(exact.map_or(first, |i| i + 1)),
    }
  }
}

pub struct Nearby<'a> {
  pub current: Option<usize>,
  pub previous: Option<&'a FramingRange>,
  pub next: Option<&'a FramingRange>,
}

impl FramingReview {
  fn owner(m: &Model) -> Option<&Id> {
    if !m.shot_camera_pair() {
      return None;
    }
    m.source.as_ref().or(m.sequence.as_ref())
  }

  pub fn poll(&mut self, m: &Model) -> bool {
    self
      .0
      .poll(m, Self::owner(m).cloned(), |id, project, cancel| {
        let id = id.clone();
        Job::start(move || {
          let data = project.framing_ranges_while(&id, 0, |_| !cancel.load(Ordering::Acquire))?;
          Ok(Report::new(data))
        })
      })
  }
  pub fn reading(&self, m: &Model) -> Option<Result<&Report, &str>> {
    self.0.reading(m, Self::owner(m))
  }

  pub fn report(&self, m: &Model) -> Option<&Report> {
    self.reading(m)?.ok()
  }

  pub fn status(&self, m: &Model) -> Value {
    let Some(id) = Self::owner(m) else {
      return Value::Null;
    };
    let report = match self.reading(m) {
      None => return json!({"state":"scanning","id":id}),
      Some(Err(msg)) => return json!({"state":"error","id":id,"message":msg}),
      Some(Ok(report)) => report,
    };
    let d = &report.data;
    let n = report.nearby(m);
    json!({"state":"ready","id":id,"frames":d.frames,"total_frames":d.total_frames,"pictures":d.pictures,
      "measured":d.measured,"ranges":d.ranges.len(),"current":n.current,"previous":n.previous,"next":n.next})
  }
}
