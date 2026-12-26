//! Subject visibility on the saved side of a personal panorama
//! comparison. The monitor and the timeline use the same taking gate.
use super::scan::Scan;
use crate::{
  job::Job,
  model::{Look, Model},
};
use review_core::{Horizon, Id, Project, SubjectFraming, Time};
use serde_json::{Value, json};
use std::sync::atomic::Ordering;

#[derive(PartialEq, Eq)]
struct Key {
  sequence: Id,
  anchor: Id,
  person: u32,
}
impl Key {
  fn of(m: &Model) -> Option<Self> {
    let person = m.compared_person()?;
    Some(Self {
      sequence: m.sequence.clone()?,
      anchor: m.look.as_ref()?.placement.clone()?,
      person,
    })
  }
}
#[derive(Default)]
pub(crate) struct Crossings(Scan<Key, Report>);

#[derive(Debug, Clone, Copy, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum State {
  In,
  Edge,
  Out,
  Gap,
  Lost,
  Untracked,
  /// A body-relative view needs the recording's attitude at render time.
  Unknown,
}
impl From<SubjectFraming> for State {
  fn from(value: SubjectFraming) -> Self {
    match value {
      SubjectFraming::Inside { .. } => Self::In,
      SubjectFraming::Clipped { .. } => Self::Edge,
      SubjectFraming::Outside => Self::Out,
      SubjectFraming::Gap => Self::Gap,
      SubjectFraming::Lost => Self::Lost,
      SubjectFraming::Untracked => Self::Untracked,
    }
  }
}
impl State {
  fn in_frame(self) -> Option<bool> {
    match self {
      Self::In | Self::Edge => Some(true),
      Self::Out => Some(false),
      _ => None,
    }
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct Crossing {
  pub at: Time,
  pub entering: bool,
}

pub(crate) struct Run {
  pub start: Time,
  pub end: Time,
  pub state: State,
}

#[derive(Default)]
pub(crate) struct Report {
  pub runs: Vec<Run>,
  pub crossings: Vec<Crossing>,
}

impl Report {
  fn append(&mut self, start: Time, end: Time, state: State) {
    if let Some(last) = self.runs.last_mut()
      && last.end == start
    {
      if last.state == state {
        last.end = end;
        return;
      }
      // Only adjacent measured pictures can establish an entry or exit.
      if let (Some(before), Some(entering)) = (last.state.in_frame(), state.in_frame())
        && before != entering
      {
        self.crossings.push(Crossing {
          at: start,
          entering,
        });
      }
    }
    self.runs.push(Run { start, end, state });
  }

  pub fn previous(&self, at: Time) -> Option<Crossing> {
    let i = self.crossings.partition_point(|c| c.at < at);
    self.crossings.get(i.checked_sub(1)?).copied()
  }
  pub fn next(&self, at: Time) -> Option<Crossing> {
    self
      .crossings
      .get(self.crossings.partition_point(|c| c.at <= at))
      .copied()
  }
  pub fn state(&self, at: Time) -> Option<State> {
    let i = self.runs.partition_point(|r| r.end <= at);
    self.runs.get(i).filter(|r| r.start <= at).map(|r| r.state)
  }

  pub(crate) fn measure(
    project: &Project,
    sequence: &Id,
    look: &Look,
    person: u32,
    mut cancelled: impl FnMut() -> bool,
  ) -> anyhow::Result<Self> {
    let mut report = Self::default();
    let step = project.sequence(sequence)?.frame_duration;
    let cuts = project.cut_list(sequence)?;
    let duration = project.duration(sequence)?.unwrap_or_default();
    for (i, cut) in cuts.iter().enumerate() {
      if cancelled() {
        break;
      }
      if !look.covers(Some(&cut.placement), &cut.shot) {
        continue;
      }
      // Exclude the blend at either end. Each underlying angle may
      // contain a different person with the same recording-local number.
      let mut start = cut.span.start;
      if let Some(t) = &cut.transition {
        start = start.plus(t.duration)?;
      }
      let mut end = cut.span.end()?;
      if let Some(next) = cuts.get(i + 1) {
        end = end.min(next.span.start);
      }
      let mut first = start.index_ceil(step)?;
      let stop = end.index_ceil(step)?;
      if first >= stop {
        continue;
      }
      let shot = project.shot(&cut.shot)?;
      let media = project.panorama_media(&shot.source);
      let locked = shot
        .camera
        .recorded_panorama(media.is_some_and(|m| m.water_calibration().is_some()))
        .panorama()
        .is_some_and(|p| p.horizon == Horizon::Locked);
      if !locked {
        report.append(
          step.times(first)?,
          step.times(stop)?.min(duration),
          State::Unknown,
        );
        continue;
      }
      // Work in small pages of actual output samples. A fractional cut
      // never resets the sequence grid, even on a retimed hold.
      while first < stop {
        if cancelled() {
          return Ok(report);
        }
        let limit = first.saturating_add(128).min(stop);
        let times = (first..limit)
          .map(|j| step.times(j)?.sample_since(cut.span.start))
          .collect::<Result<Vec<_>, _>>()?;
        let page = project.panorama_framing(&cut.shot, person, &times)?;
        for (n, sample) in (first..limit).zip(page.samples) {
          report.append(
            step.times(n)?,
            step.times(n + 1)?.min(duration),
            sample.framing.into(),
          );
        }
        first = limit;
      }
    }
    Ok(report)
  }
}

impl Crossings {
  pub fn poll(&mut self, m: &Model) -> bool {
    self.0.poll(m, Key::of(m), |k, project, cancel| {
      let look = m.look.clone().expect("a bound panorama inspection");
      let sequence = k.sequence.clone();
      let person = k.person;
      Job::start(move || {
        Report::measure(&project, &sequence, &look, person, || {
          cancel.load(Ordering::Acquire)
        })
      })
    })
  }

  pub fn reading(&self, m: &Model) -> Option<Result<&Report, &str>> {
    self.0.reading(m, Key::of(m).as_ref())
  }

  pub fn status(&self, m: &Model) -> Value {
    let Some(person) = m.compared_person() else {
      return Value::Null;
    };
    let report = match self.reading(m) {
      None => return json!({"state":"scanning","person":person}),
      Some(Err(message)) => return json!({"state":"error","person":person,"message":message}),
      Some(Ok(r)) => r,
    };
    let at = m.current();
    json!({"state":"ready","person":person,"count":report.crossings.len(),
      "framing":report.state(at),"previous":report.previous(at),"next":report.next(at)})
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn an_edge_is_still_visible_and_unobserved_intervals_are_not_exits() {
    let mut r = Report::default();
    let s = Time::seconds;
    for (i, state) in [
      State::In,
      State::In,
      State::Edge,
      State::Out,
      State::Edge,
      State::In,
    ]
    .into_iter()
    .enumerate()
    {
      r.append(s(i as u64), s(i as u64 + 1), state);
    }
    assert_eq!(r.runs.len(), 5);
    assert_eq!(r.runs[0].end, s(2));
    assert_eq!(r.state(s(2)), Some(State::Edge));
    let exit = Crossing {
      at: s(3),
      entering: false,
    };
    let entry = Crossing {
      at: s(4),
      entering: true,
    };
    assert_eq!(r.previous(s(3)), None);
    assert_eq!(r.next(s(3)), Some(entry));
    assert_eq!(r.previous(s(4)), Some(exit));
    assert_eq!(r.next(s(4)), None);
    let mut i = 6;
    for gap in [State::Gap, State::Lost, State::Untracked, State::Unknown] {
      for state in [gap, State::Out, gap, State::Edge] {
        r.append(s(i), s(i + 1), state);
        i += 1;
      }
    }
    r.append(s(i + 1), s(i + 2), State::Out);
    assert_eq!(r.state(s(i)), None);
    assert_eq!(r.state(s(i + 2)), None);
    assert_eq!(r.crossings, [exit, entry]);
  }
}
