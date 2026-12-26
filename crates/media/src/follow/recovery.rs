//! Search a narrow, locked view around a reviewed gap. The predicted
//! position guides the detector only. Never save that position as a hit.
use super::{Detection, Scan, delta, detect, framing::rounded, reconnect::Endpoint};
use crate::{MediaRoot, Video};
use anyhow::{Result, ensure};
use review_core::{
  Camera, Easing, FollowFrame, Horizon, Id, Key, KeyCurve, MediaKind, Object, Panorama,
  PanoramaReadout, Picture, Project, Projection, Size, Stitch, Time, TrackedPerson,
};
use review_render::Renderer;

pub(super) const SIZE: Size = Size {
  width: 448,
  height: 252,
};

pub(super) struct Search {
  video: Video,
  renderer: Renderer,
  picture: Picture,
  readout: Option<PanoramaReadout>,
}

impl Search {
  pub fn open(root: &MediaRoot, project: &Project, id: &Id) -> Result<Self> {
    let Object::Media(input) = &project.get(id)?.object else {
      anyhow::bail!("choose a panorama recording")
    };
    let MediaKind::Panorama { water, .. } = input.media else {
      anyhow::bail!("choose a panorama recording")
    };
    let root = root.select(input.folder.as_ref());
    root.verify(input, &input.path, false)?;
    let video = Video::open(&root.resolve(&input.path)?)?;
    ensure!(
      video.kind()?.same_panorama_format(&input.media),
      "panorama description changed, inspect the source again"
    );
    let mut picture = project.source_picture(id, Time::ZERO)?;
    picture.size = SIZE;
    picture.camera = Camera {
      projection: Projection::Panorama(Panorama {
        correction: Some(review_core::PanoramaCorrection::Perspective),
        horizon: Horizon::Locked,
        stitch: if water.is_some() {
          Stitch::Water
        } else {
          Stitch::Air
        },
        ..Default::default()
      }),
      ..Default::default()
    };
    Ok(Self {
      renderer: Renderer::new()?,
      picture,
      video,
      readout: input.media.panorama_readout(),
    })
  }

  pub fn find(&mut self, at: Time, center: Window) -> Result<Vec<Detection>> {
    let image = self
      .video
      .frame_with_readout(self.renderer.gpu(), at, self.readout, &mut None)?;
    let (yaw, pitch) = (center.yaw, center.pitch);
    let fov = (center.height * 6.).clamp(18., 100.);
    self.picture.camera.yaw = yaw;
    self.picture.camera.pitch = pitch;
    // A small leaning figure can disappear at one detector scale.
    // Check a second field of view only after a completely empty result.
    // A contested match must still go through the ambiguity checks.
    let alternative = if fov < 72. { fov * 1.4 } else { fov * 0.8 };
    for angle in [fov, alternative] {
      if let Projection::Panorama(ref mut lens) = self.picture.camera.projection {
        lens.horizontal_fov = angle;
      }
      let rendered = self
        .renderer
        .render(&self.picture, SIZE, &mut |_, _| Ok(image.clone()))?;
      let found = detect(
        &self.renderer.capture(&rendered)?,
        yaw,
        Scan::Close { pitch, fov: angle },
      )?;
      if !found.is_empty() {
        return Ok(found);
      }
    }
    Ok(vec![])
  }
}

#[derive(Clone, Copy)]
pub(super) struct Window {
  yaw: f64,
  pitch: f64,
  height: f64,
}

impl Window {
  fn between(a: TrackedPerson, b: TrackedPerson, t: f64) -> Self {
    Self {
      yaw: a.yaw + delta(a.yaw, b.yaw) * t,
      pitch: a.pitch + (b.pitch - a.pitch) * t,
      height: a.height * (b.height / a.height).powf(t),
    }
  }
  // Score in units of body height. Reject a close tie rather than
  // extending a track into a crossing or a body already spoken for.
  fn choose(
    self,
    bodies: &[Detection],
    others: &[TrackedPerson],
    colors: &[[u8; 3]],
  ) -> Option<Detection> {
    let mut ranked = Vec::new();
    for d in bodies {
      let x = delta(self.yaw, d.yaw).abs() / self.height;
      let y = (d.pitch - self.pitch).abs() / self.height;
      let scale = (d.height / self.height).ln().abs();
      if x > 0.95 || y > 0.65 || scale > 0.51 || d.score < 0.42 || d.width < 0.01 || d.height < 0.01
      {
        continue;
      }
      let color = colors
        .iter()
        .map(|&c| super::associate::difference(c.map(f64::from), d.color))
        .reduce(f64::min)
        .unwrap_or_default();
      if color > 1.22 {
        continue;
      }
      let score = x.hypot(1.35 * y) + scale * 0.8 + color * 0.4 + (1. - d.score) * 0.25;
      ranked.push((score, *d));
    }
    ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
    let &(score, d) = ranked.first()?;
    if score > 1.24 || ranked.get(1).is_some_and(|r| r.0 - score < 0.32) {
      return None;
    }
    if others.iter().any(|p| {
      p.visible
        && delta(p.yaw, d.yaw).abs() < (p.width + d.width) * 0.34
        && (p.pitch - d.pitch).abs() < (p.height + d.height) * 0.29
    }) {
      return None;
    }
    Some(d)
  }
}

// The same angular interval can be traversed at very different speeds.
// Only adjacent sightings from the corresponding end of the reviewed
// track can influence the search. Never borrow a different rider's turn.
fn turn_curve(frames: &[FollowFrame], a: Endpoint, b: Endpoint) -> Option<KeyCurve> {
  let neighbor = |i: usize, end: Endpoint| {
    let f = frames.get(i)?;
    if (f.at.as_seconds() - frames[end.index].at.as_seconds()).abs() > 0.45 {
      return None;
    }
    let p = f.people.iter().find(|p| p.visible && p.id == end.body.id)?;
    Some((f.at, p.yaw))
  };
  let (start, before) = neighbor(a.index.checked_sub(1)?, a)?;
  let (end, after) = neighbor(b.index + 1, b)?;
  let turn = delta(a.body.yaw, b.body.yaw);
  let key = |at, value| Key {
    at,
    value,
    easing: Easing::Monotone,
  };
  // Unwrap each side independently so passing the rear seam cannot
  // reverse an endpoint tangent. Only use this curve to aim the detector.
  KeyCurve::at(
    &[
      key(start, delta(a.body.yaw, before)),
      key(frames[a.index].at, 0.),
      key(frames[b.index].at, turn),
      key(end, turn + delta(b.body.yaw, after)),
    ],
    1,
  )
}

pub(super) fn measure(
  frames: &[FollowFrame],
  a: Endpoint,
  b: Endpoint,
  mut find: impl FnMut(Time, Window) -> Result<Vec<Detection>>,
) -> Result<Vec<(usize, TrackedPerson)>> {
  let start = frames[a.index].at.as_seconds();
  let seconds = frames[b.index].at.as_seconds() - start;
  // Beyond a short gap the search corridor no longer gives
  // enough information to tell a crossing from a continuation.
  if seconds <= 0.
    || seconds > 6.
    || delta(a.body.yaw, b.body.yaw).abs() > 110.
    || (a.body.height / b.body.height).ln().abs() > 1.
    || b.index - a.index > 180
  {
    return Ok(vec![]);
  }
  let mut colors = Vec::with_capacity(2);
  for end in [a, b] {
    let target = Window::between(end.body, end.body, 0.);
    let found = find(frames[end.index].at, target)?;
    let Some(body) = target.choose(&found, &[], &[]) else {
      return Ok(vec![]);
    };
    if delta(body.yaw, end.body.yaw).abs() > end.body.height * 0.35
      || (body.pitch - end.body.pitch).abs() > end.body.height * 0.35
    {
      return Ok(vec![]);
    }
    colors.push(body.color);
  }
  let turn = turn_curve(frames, a, b);
  let mut result = vec![];
  for (i, f) in frames.iter().enumerate().take(b.index).skip(a.index + 1) {
    let t = (f.at.as_seconds() - start) / seconds;
    let mut target = Window::between(a.body, b.body, t);
    if let Some(curve) = turn {
      // A noisy last box cannot redirect a search across the whole slope.
      let limit = target.height * 1.5;
      let offset = delta(a.body.yaw, b.body.yaw) * (curve.progress(t) - t);
      target.yaw += offset.clamp(-limit, limit);
    }
    let found = find(f.at, target)?;
    let Some(d) = target.choose(&found, &f.people, &colors) else {
      continue;
    };
    let yaw = rounded(target.yaw + delta(target.yaw, d.yaw));
    let pitch = rounded(d.pitch);
    result.push((
      i,
      TrackedPerson {
        id: 0,
        visible: true,
        yaw,
        pitch,
        width: rounded(d.width),
        height: rounded(d.height),
        aim_yaw: yaw,
        aim_pitch: pitch,
      },
    ));
  }
  if result.len() * 4 < (b.index - a.index - 1) * 3 {
    result.clear();
  }
  Ok(result)
}

#[cfg(test)]
mod tests {
  use super::*;

  fn body(yaw: f64, id: u32) -> TrackedPerson {
    TrackedPerson {
      id,
      yaw,
      pitch: -9.,
      width: 4.,
      height: 10.,
      aim_yaw: yaw,
      aim_pitch: -9.,
      visible: true,
    }
  }

  fn detection(yaw: f64) -> Detection {
    Detection {
      yaw,
      pitch: -9.,
      width: 4.,
      height: 10.,
      score: 0.83,
      color: [170, 180, 190],
    }
  }

  fn frame(i: u64) -> FollowFrame {
    FollowFrame {
      at: Time::new(i, 5).unwrap(),
      heading: 7.,
      travel_yaw: Some(20.),
      leader: None,
      people: vec![],
      yaw: 20.,
      pitch: -10.,
    }
  }

  #[test]
  fn a_crossing_a_color_conflict_and_an_existing_observation_rule_out_a_match() {
    let gate = Window {
      yaw: 2.,
      pitch: -9.,
      height: 10.,
    };
    let left = detection(0.);
    let right = detection(4.);
    let colors = [left.color];
    for hits in [[left, right], [right, left]] {
      assert!(gate.choose(&hits, &[], &colors).is_none());
    }
    assert!(gate.choose(&[left], &[body(0., 2)], &colors).is_none());
    assert!(gate.choose(&[left], &[], &[[255, 0, 0]]).is_none());
    assert!(gate.choose(&[detection(19.)], &[], &colors).is_none());
    let mut expired = body(0., 3);
    expired.visible = false;
    assert_eq!(gate.choose(&[left], &[expired], &colors).unwrap().yaw, 0.);
  }

  #[test]
  fn only_measured_boxes_survive_a_seam_crossing_with_a_miss() -> Result<()> {
    let mut frames: Vec<_> = (0..=8).map(frame).collect();
    let a = Endpoint {
      index: 0,
      body: body(174., 1),
    };
    let b = Endpoint {
      index: 8,
      body: body(-174., 2),
    };
    frames[4].people.push(body(179., 3));
    let recovered = measure(&frames, a, b, |_, w| Ok(vec![detection(w.yaw - 1.)]))?;
    assert_eq!(recovered.len(), 6);
    for (i, p) in recovered {
      assert_ne!(i, 4);
      assert!((p.yaw - (173. + 1.5 * i as f64)).abs() < 0.001);
      assert!(p.visible);
    }
    // Seeing only the two endpoints is insufficient.
    let empty = measure(&frames, a, b, |at, w| {
      Ok(if at == frames[0].at || at == frames[8].at {
        vec![detection(w.yaw)]
      } else {
        vec![]
      })
    })?;
    assert!(empty.is_empty());
    Ok(())
  }

  #[test]
  fn a_skier_can_turn_across_the_seam_and_slow_down_during_a_reviewed_gap() -> Result<()> {
    let mut frames: Vec<_> = (0..=12).map(frame).collect();
    let a = Endpoint {
      index: 1,
      body: body(164., 1),
    };
    let b = Endpoint {
      index: 11,
      body: body(-154., 2),
    };
    frames[0].people.push(body(155.6, 1));
    frames[12].people.push(body(-154., 2));
    let search = |frames: &[FollowFrame]| {
      measure(frames, a, b, |at, w| {
        let t = (at.as_seconds() - 0.2) / 2.;
        let yaw = 164. + 42. * t * (2. - t);
        assert!((164. - 1e-8..=206. + 1e-8).contains(&(164. + delta(164., w.yaw))));
        Ok(vec![detection(yaw)])
      })
    };
    let hits = search(&frames)?;
    assert_eq!(hits.len(), 9);
    assert_eq!(hits[4].1.yaw, 195.5);
    // The motion of an unrelated skier cannot change the search path.
    frames[0].people[0].id = 3;
    assert!(search(&frames)?.is_empty());
    frames[0].people[0].id = 1;
    frames[12].people[0].visible = false;
    assert!(search(&frames)?.is_empty());
    Ok(())
  }

  #[test]
  fn a_steady_turn_respects_the_sample_times_and_ignores_stale_neighbors() {
    let mut frames: Vec<_> = (0..=4).map(frame).collect();
    let a = Endpoint {
      index: 1,
      body: body(-172., 1),
    };
    let b = Endpoint {
      index: 3,
      body: body(172., 2),
    };
    frames[0].at = Time::millis(100);
    frames[0].people.push(body(-168., 1));
    frames[4].at = Time::millis(900);
    frames[4].people.push(body(160., 2));
    let turn = turn_curve(&frames, a, b).unwrap();
    for t in [0.1, 0.42, 0.87] {
      assert!((turn.progress(t) - t).abs() < 1e-8);
    }
    frames[4].at = Time::seconds(2);
    assert!(turn_curve(&frames, a, b).is_none());
  }

  #[test]
  fn never_search_a_long_absence_or_extrapolate_around_a_half_turn() -> Result<()> {
    let frames: Vec<_> = (0..=40).map(frame).collect();
    let a = Endpoint {
      index: 0,
      body: body(0., 1),
    };
    for b in [
      Endpoint {
        index: 5,
        body: body(165., 2),
      },
      Endpoint {
        index: 40,
        body: body(3., 2),
      },
    ] {
      assert!(measure(&frames, a, b, |_, _| panic!("unbounded search"))?.is_empty());
    }
    Ok(())
  }
}
