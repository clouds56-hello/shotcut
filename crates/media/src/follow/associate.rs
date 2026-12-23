//! Associate short stretches of detections in the locked sphere. The
//! detector may report a different crop, order or side of the seam at any
//! sample. Only the resulting local track numbers leave this module.
use super::{Detection, Observation, delta};

#[derive(Clone, Copy)]
pub(super) struct Hit {
  pub index: usize,
  pub body: Detection,
}

pub(super) struct Track {
  pub hits: Vec<Hit>,
  velocity: [f64; 2],
  coat: [f64; 3],
}

const MAX_MISS: f64 = 2.1;

pub(super) fn difference(a: [f64; 3], b: [u8; 3]) -> f64 {
  let d = std::array::from_fn::<_, 3, _>(|i| a[i] - f64::from(b[i]));
  let light = d.iter().sum::<f64>() / 3.;
  // Snow glare affects lightness much more than the color difference.
  let chroma = d
    .into_iter()
    .map(|v| (v - light).powi(2))
    .sum::<f64>()
    .sqrt();
  chroma / 44. + light.abs() / 112.
}

impl Track {
  fn tail(&self) -> Hit {
    *self.hits.last().expect("a track starts at a detection")
  }

  fn cost(&self, b: Detection, dt: f64) -> Option<f64> {
    let a = self.tail().body;
    let scale = (a.height / b.height).ln().abs();
    let color = difference(self.coat, b.color);
    if scale > 0.82 + dt * 0.25
      || color > 2.25
      || (dt > 0.45 && color > 0.88)
      || (dt > 1.3
        && (self.hits.len() < 5 || color > 0.48 || scale > 0.47 || delta(a.yaw, b.yaw).abs() > 32.))
    {
      return None;
    }
    let dy = delta(a.yaw, b.yaw);
    let dp = b.pitch - a.pitch;
    let predict = dt.min(0.65);
    let h = a.height.min(b.height).clamp(3., 32.);
    let x = (dy - self.velocity[0] * predict).abs() / (0.26 * h + 21. * dt);
    let y = (dp - self.velocity[1] * predict).abs() / (0.19 * h + 6. * dt);
    let cost = x.hypot(y) + 0.78 * scale + 0.85 * color + 0.43 * dt;
    (cost < 2.28).then_some(cost)
  }

  fn append(&mut self, mut next: Hit, dt: f64) {
    let start = self.tail().body;
    let turn = delta(start.yaw, next.body.yaw);
    next.body.yaw = start.yaw + turn;
    let v = [
      (turn / dt).clamp(-100., 100.),
      ((next.body.pitch - start.pitch) / dt).clamp(-45., 45.),
    ];
    for (a, b) in self.velocity.iter_mut().zip(v) {
      *a = 0.4 * *a + 0.6 * b;
    }
    for (a, b) in self.coat.iter_mut().zip(next.body.color) {
      *a = 0.72 * *a + 0.28 * f64::from(b);
    }
    self.hits.push(next);
  }
}

pub(super) fn link(samples: &[Observation]) -> Vec<Track> {
  let mut active: Vec<usize> = vec![];
  let mut tracks: Vec<Track> = vec![];
  for (index, sample) in samples.iter().enumerate() {
    let age = |t: &Track| sample.at.as_seconds() - samples[t.tail().index].at.as_seconds();
    active.retain(|&n| age(&tracks[n]) <= MAX_MISS);
    let mut links = vec![];
    for &n in &active {
      let track = &tracks[n];
      let dt = age(track);
      for (i, &b) in sample.people.iter().enumerate() {
        if let Some(cost) = track.cost(b, dt) {
          links.push((cost, n, i, dt));
        }
      }
    }
    links.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut used = vec![false; sample.people.len()];
    for (_, n, i, dt) in links {
      if used[i] || tracks[n].tail().index == index {
        continue;
      }
      tracks[n].append(
        Hit {
          index,
          body: sample.people[i],
        },
        dt,
      );
      used[i] = true;
    }
    for (i, &body) in sample.people.iter().enumerate() {
      if used[i] {
        continue;
      }
      active.push(tracks.len());
      tracks.push(Track {
        hits: vec![Hit { index, body }],
        velocity: [0.; 2],
        coat: body.color.map(f64::from),
      });
    }
  }
  tracks.retain(|t| t.hits.len() >= 2 || (samples.len() == 1 && t.tail().body.score >= 0.62));
  tracks
}
