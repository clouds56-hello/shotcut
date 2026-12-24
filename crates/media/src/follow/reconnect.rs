//! Connect only tracks a reviewer has identified as the same person.
//! A fresh detection gets its own number. Existing bounds, cuts and
//! automatic framing can therefore be checked against the previous pass.
use super::{framing, recovery};
use crate::MediaRoot;
use anyhow::{Context, Result, ensure};
use review_core::{FollowFrame, Id, Object, PanoramaTracking, Project, TrackedPerson};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(super) struct Endpoint {
  pub index: usize,
  pub body: TrackedPerson,
}

struct Run {
  numbers: Vec<u32>,
  first: Endpoint,
  last: Endpoint,
}

fn runs(pass: &PanoramaTracking, people: &[u32]) -> Result<Vec<Run>> {
  ensure!(
    people.len() >= 2,
    "choose at least two tracks in chronological order"
  );
  let mut runs = Vec::<Run>::new();
  for &id in people {
    let numbers = pass
      .subjects
      .iter()
      .find(|g| g.contains(&id))
      .cloned()
      .unwrap_or_else(|| vec![id]);
    let mut hits = pass.frames.iter().enumerate().filter_map(|(index, frame)| {
      let body = *frame
        .people
        .iter()
        .find(|p| p.visible && numbers.contains(&p.id))?;
      Some(Endpoint { index, body })
    });
    let first = hits
      .next()
      .context("choose a visible person from this pass")?;
    ensure!(
      runs.last().is_none_or(|r| r.last.index < first.index),
      "choose different nonoverlapping subjects in chronological order"
    );
    let last = hits.next_back().unwrap_or(first);
    runs.push(Run {
      numbers,
      first,
      last,
    });
  }
  Ok(runs)
}

/// Only a recovery request needs access to the original. A connection alone
/// keeps a loss visible in the monitor, even with the recording offline.
pub fn reconnect_panorama(
  root: Option<&MediaRoot>,
  project: &Project,
  id: &Id,
  people: &[u32],
) -> Result<PanoramaTracking> {
  let Object::Media(input) = &project.get(id)?.object else {
    anyhow::bail!("choose a panorama recording")
  };
  let mut pass = input
    .media
    .panorama_tracking()
    .context("analyze people before reconnecting tracks")?
    .clone();
  let selected = runs(&pass, people)?;
  let missing = selected
    .windows(2)
    .any(|p| p[0].last.index + 1 < p[1].first.index);
  let mut search = if let Some(root) = root
    && missing
  {
    Some(recovery::Search::open(root, project, id)?)
  } else {
    None
  };
  let mut highest = pass
    .frames
    .iter()
    .flat_map(|f| &f.people)
    .map(|p| p.id)
    .max()
    .unwrap_or_default();
  let mut group = selected[0].numbers.clone();
  for pair in selected.windows(2) {
    let (left, right) = (pair[0].last, pair[1].first);
    if let Some(search) = &mut search
      && left.index + 1 < right.index
    {
      let found = recovery::measure(&pass.frames, left, right, |at, center| {
        search.find(at, center)
      })?;
      if !found.is_empty() {
        highest = highest
          .checked_add(1)
          .context("no person numbers available")?;
        for (i, mut body) in found {
          body.id = highest;
          Arc::make_mut(&mut pass.frames)[i].people.push(body);
        }
        group.push(highest);
      }
    }
    group.extend_from_slice(&pair[1].numbers);
  }
  pass.subjects.retain(|prior| !group.contains(&prior[0]));
  if root.is_some() {
    refit(Arc::make_mut(&mut pass.frames), &group);
  }
  pass.subjects.push(group);
  Ok(pass)
}

// Fit the same person continuously across small gaps. Long absences
// and abrupt changes of position separate independent camera moves.
fn refit(frames: &mut [FollowFrame], numbers: &[u32]) {
  let mut hits = Vec::new();
  let mut previous: Option<(usize, TrackedPerson)> = None;
  for (i, f) in frames.iter().enumerate() {
    if let Some(j) = f
      .people
      .iter()
      .position(|p| p.visible && numbers.contains(&p.id))
    {
      let body = f.people[j];
      let connected = previous.is_some_and(|(start, prev)| {
        i == start + 1
          || prev.can_fit_gap(
            &body,
            i - start - 1,
            f.at.as_seconds() - frames[start].at.as_seconds(),
          )
          || prev.can_cross_behind(&body, &frames[start..=i])
      });
      hits.push((i, j, connected, body));
      previous = Some((i, body));
    }
  }
  for run in hits.chunk_by(|_, &(_, _, connected, _)| connected) {
    if run.len() < 2 {
      continue;
    }
    let first = run[0].0;
    let last = run[run.len() - 1].0;
    let step = frames[first + 1].at.as_seconds() - frames[first].at.as_seconds();
    if !(0.001..=1.).contains(&step)
      || frames[first..=last]
        .windows(2)
        .any(|pair| (pair[1].at.as_seconds() - pair[0].at.as_seconds() - step).abs() > 1e-6)
    {
      continue;
    }
    let path = framing::fitted(run.iter().map(|&(i, _, _, p)| (i, p)), step);
    for &(i, j, _, _) in run {
      let body = &mut frames[i].people[j];
      let aim = &path[i - first];
      body.aim_yaw = framing::rounded(aim.aim_yaw);
      body.aim_pitch = framing::rounded(aim.aim_pitch);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use review_core::{Easing, Span, Time};

  fn tracking() -> PanoramaTracking {
    let frames = (0..10)
      .map(|i| {
        let id = match i {
          0..=2 => 7,
          3..=5 => 5,
          _ => 22,
        };
        let yaw = if i < 3 {
          175. + i as f64
        } else {
          -185. + i as f64
        };
        let body = TrackedPerson {
          id,
          visible: true,
          yaw,
          pitch: -11.,
          width: 4.,
          height: 9.,
          aim_yaw: yaw,
          aim_pitch: -11.,
        };
        let other = TrackedPerson {
          id: 3,
          yaw: -10.,
          aim_yaw: -9.,
          ..body
        };
        FollowFrame {
          at: Time::new(i, 5).unwrap(),
          heading: 0.,
          travel_yaw: Some(0.),
          leader: Some(3),
          people: vec![other, body],
          yaw: -10.,
          pitch: -10.,
        }
      })
      .collect::<Vec<_>>();
    PanoramaTracking {
      span: Span {
        start: Time::ZERO,
        duration: Time::seconds(2),
      },
      easing: Easing::Monotone,
      subjects: vec![vec![7, 5]],
      frames: frames.into(),
    }
  }

  #[test]
  fn existing_members_can_extend_a_subject_but_never_join_it_to_itself() -> Result<()> {
    let pass = tracking();
    let selected = runs(&pass, &[5, 22])?;
    assert_eq!(selected[0].numbers, [7, 5]);
    assert_eq!((selected[0].first.index, selected[0].last.index), (0, 5));
    for bad in [
      vec![],
      vec![5],
      vec![5, 7],
      vec![5, 5],
      vec![7, 3],
      vec![7, 81],
      vec![22, 7],
    ] {
      assert!(runs(&pass, &bad).is_err());
    }
    Ok(())
  }

  #[test]
  fn refitting_a_lock_smooths_the_seam_and_leaves_every_other_aim_intact() {
    let pass = tracking();
    let mut frames = pass.frames.to_vec();
    refit(&mut frames, &[7, 5, 22]);
    for (f, before) in frames.iter().zip(pass.frames.iter()) {
      assert_eq!(f.people[0], before.people[0]);
      assert_eq!(f.people[1].yaw, before.people[1].yaw);
      assert_eq!(
        (f.yaw, f.pitch, f.leader),
        (before.yaw, before.pitch, before.leader)
      );
    }
    for pair in frames.windows(2) {
      let step = pair[1].people[1].aim_yaw - pair[0].people[1].aim_yaw;
      assert!(step > 0. && step < 1.2);
    }
  }

  #[test]
  fn a_measured_obstruction_joins_both_camera_fits_and_preserves_the_missing_boxes() {
    let mut frames = tracking().frames.to_vec();
    for (i, f) in frames.iter_mut().enumerate() {
      let a = 174. + i as f64;
      let p = &mut f.people[1];
      p.yaw = a;
      p.aim_yaw = a;
      let cover = &mut f.people[0];
      cover.yaw = a;
      cover.height = 20.;
      if (3..=5).contains(&i) {
        f.people.pop();
      }
    }
    let mid = frames[3..=5].to_vec();
    let mut open = frames.clone();
    open[4].people[0].yaw = -115.;
    refit(&mut frames, &[7, 22]);
    refit(&mut open, &[7, 22]);
    assert_eq!(frames[3..=5], mid);
    let turn = |f: &[FollowFrame]| f[6].people[1].aim_yaw - f[2].people[1].aim_yaw;
    assert!((turn(&frames) - 4.).abs() < 0.2);
    assert!(turn(&open) > turn(&frames) + 0.8);
  }

  #[test]
  fn a_fast_crossing_uses_one_fit_without_inserting_a_box() {
    let mut frames = tracking().frames.to_vec();
    for (i, f) in frames.iter_mut().enumerate() {
      let p = &mut f.people[1];
      p.yaw = 128. + i as f64 * 12.;
      p.aim_yaw = if i < 5 { 142. } else { 230. };
    }
    frames[5].people.truncate(1);
    let hidden = frames[5].clone();
    refit(&mut frames, &[7, 5, 22]);
    assert_eq!(frames[5], hidden);
    let a = frames[4].people[1];
    let b = frames[6].people[1];
    assert!(a.can_bridge_gap(&b, 1, 0.4));
    assert!((b.aim_yaw - a.aim_yaw - 24.).abs() < 0.4);
    let first = frames[4].people[1];
    for f in &mut frames[6..] {
      f.people[1].yaw += 120.;
    }
    refit(&mut frames, &[7, 5, 22]);
    let left_only = frames[4].people[1];
    assert!(left_only.aim_yaw < first.aim_yaw - 5.);
    assert!(!left_only.can_bridge_gap(&frames[6].people[1], 1, 0.4));
  }
}
