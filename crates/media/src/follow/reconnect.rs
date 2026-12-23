//! Connect only tracks a reviewer has identified as the same person.
//! A fresh detection gets its own number. Existing bounds, cuts and
//! automatic framing can therefore be checked against the previous pass.
use super::{delta, framing, recovery};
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

// Smooth the joined observations on the same clock as a normal pass. Do
// not pull on a different skier or interpolate across an unobserved span.
fn refit(frames: &mut [FollowFrame], numbers: &[u32]) {
  let mut hits = vec![];
  for (i, f) in frames.iter().enumerate() {
    if let Some(j) = f
      .people
      .iter()
      .position(|p| p.visible && numbers.contains(&p.id))
    {
      hits.push((i, j));
    }
  }
  for run in hits.chunk_by(|a, b| b.0 == a.0 + 1) {
    if run.len() < 2 {
      continue;
    }
    let step = frames[run[1].0].at.as_seconds() - frames[run[0].0].at.as_seconds();
    if !(0.001..=1.).contains(&step)
      || run.windows(2).any(|w| {
        let dt = frames[w[1].0].at.as_seconds() - frames[w[0].0].at.as_seconds();
        (dt - step).abs() > 1e-6
      })
    {
      continue;
    }
    let mut yaw = Vec::with_capacity(run.len());
    let mut pitch = Vec::with_capacity(run.len());
    for &(i, j) in run {
      let p = frames[i].people[j];
      let last = yaw.last().copied().unwrap_or(p.yaw);
      yaw.push(last + delta(last, p.yaw));
      pitch.push(p.pitch);
    }
    let yaw = framing::path(yaw, step, 95., 0.28);
    let pitch = framing::path(pitch, step, 45., 0.36);
    for (k, &(i, j)) in run.iter().enumerate() {
      let body = &mut frames[i].people[j];
      body.aim_yaw = framing::rounded(yaw[k]);
      body.aim_pitch = framing::rounded(pitch[k]);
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
}
