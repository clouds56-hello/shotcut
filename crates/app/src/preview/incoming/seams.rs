//! A prepared interval may end in the middle of a continuous shot.
//! Locate both edges on the real output grid once per active cut. A
//! monotone search handles speed ramps and runs of identical samples.
use review_core::{Cut, Id, Object, Occurrence, Project, Time};
use review_media::ProxyFiles;

pub(super) struct Seams {
  epoch: u64,
  placement: Id,
  times: Vec<Time>,
}

fn ceil(time: Time, step: Time) -> Option<u64> {
  let i = time.index_of(step).ok()?;
  i.checked_add(u64::from(step.times(i).ok()? < time))
}

fn edge(route: &Occurrence, step: Time, boundary: Time, strict: bool) -> Option<Time> {
  let end = route.span.end().ok()?;
  let mut lo = ceil(route.span.start, step)?;
  let mut hi = ceil(end, step)?;
  while lo < hi {
    let m = lo + (hi - lo) / 2;
    let input = route.input_time(step.times(m).ok()?).ok()??;
    if input < boundary || strict && input == boundary {
      lo = m + 1;
    } else {
      hi = m;
    }
  }
  let at = step.times(lo).ok()?;
  (at < end).then_some(at)
}

impl Seams {
  pub(super) fn build(
    epoch: u64,
    project: &Project,
    sequence: &Id,
    cut: &Cut,
    step: Time,
    files: &ProxyFiles,
  ) -> Self {
    let mut times = vec![];
    if let Ok(routes) = project.recording_routes(sequence, cut) {
      // This is speculative work on the rendering thread. An unusually
      // intricate scene can still open any extra readers on demand.
      let mut remaining = 256;
      'inputs: for (id, route) in routes {
        let Ok(Object::Media(media)) = project.get(&id).map(|e| &e.object) else {
          continue;
        };
        let end = route.span.end().unwrap_or(route.span.start);
        let last = ceil(end, step)
          .and_then(|i| i.checked_sub(1))
          .and_then(|n| step.times(n).ok())
          .and_then(|at| route.input_time(at).ok().flatten());
        let Some(last) = last else {
          continue;
        };
        for trim in files.windows(&id, media) {
          if trim.start > last {
            break;
          }
          if trim.end < route.offset || trim.end == route.offset && !trim.includes_end {
            continue;
          }
          if remaining == 0 {
            break 'inputs;
          }
          remaining -= 1;
          for (limit, strict) in [(trim.start, false), (trim.end, trim.includes_end)] {
            let Some(at) = edge(&route, step, limit, strict) else {
              continue;
            };
            let Some(now) = route.input_time(at).ok().flatten() else {
              continue;
            };
            let Some(before) = at.minus(step).ok() else {
              continue;
            };
            let from = route.input_time(before).ok().flatten();
            let local = |time| files.find(&id, media, time).map(|f| &f.path);
            if from.and_then(local) != local(now) {
              times.push(at);
            }
          }
        }
      }
    }
    times.sort_unstable();
    times.dedup();
    Self {
      epoch,
      placement: cut.placement.clone(),
      times,
    }
  }

  pub(super) fn on(&self, epoch: u64, cut: &Cut) -> bool {
    self.epoch == epoch && self.placement == cut.placement
  }
  pub(super) fn next(&self, at: Time) -> Option<Time> {
    let index = self.times.partition_point(|t| *t <= at);
    self.times.get(index).copied()
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use review_core::{ClockStep, Span};

  #[test]
  fn entry_and_exit_pick_the_first_relevant_frame_on_either_side_of_a_hold() {
    let ms = Time::millis;
    let route = Occurrence {
      sequence: "film".parse().unwrap(),
      placement: "take".parse().unwrap(),
      shot: None,
      post: None,
      grade: None,
      binding: None,
      layers: vec![],
      layer_owners: vec![],
      enabled: true,
      span: Span {
        start: ms(101),
        duration: ms(3000),
      },
      offset: ms(500),
      clocks: vec![ClockStep {
        start: ms(101),
        offset: ms(500),
        time_map: serde_json::from_value(serde_json::json!([
          {"at":ms(0),"input":ms(0)},{"at":ms(1000),"input":ms(1000)},
          {"at":ms(2000),"input":ms(1000)},{"at":ms(3000),"input":ms(2000)}
        ]))
        .unwrap(),
      }],
    };
    for (boundary, strict, expected) in [
      (500, false, 120),
      (1500, false, 1120),
      (1500, true, 2120),
      (1539, false, 2140),
      (1539, true, 2160),
    ] {
      assert_eq!(
        edge(&route, ms(20), ms(boundary), strict),
        Some(ms(expected))
      );
    }
    assert_eq!(edge(&route, ms(20), ms(2500), false), None);
  }
}
