//! Interpolate a camera direction across nearby observations on the sphere.
//! Reuse the editor's time-aware key curves after unwrapping the seam.
use super::{FollowFrame, PanoramaTracking};
use crate::Key;

pub(super) fn interpolate(track: &PanoramaTracking, next: usize, pose: &mut FollowFrame) {
  // KeyCurve only needs the current interval and its two neighbours.
  let start = next.saturating_sub(2);
  let end = (next + 2).min(track.frames.len());
  let at = pose.at;
  let direction = |id: Option<u32>| -> Option<(f64, f64)> {
    let key = Key {
      at,
      value: 0.,
      easing: track.easing,
    };
    let (mut yaw, mut pitch) = ([key; 4], [key; 4]);
    let mut count = 0;
    for i in start..end {
      let f = &track.frames[i];
      let (angle, tilt) = if let Some(id) = id {
        let Some(p) = f
          .people
          .iter()
          .find(|p| p.visible && track.subject(p.id) == id)
        else {
          // A partial segment keeps the nearest visible aim.
          // A missing neighbour only flattens the tangent at this end.
          if i == next || i + 1 == next {
            return None;
          }
          continue;
        };
        (p.aim_yaw, p.aim_pitch)
      } else {
        (f.yaw, f.pitch)
      };
      let angle = if count == 0 {
        angle
      } else {
        let previous = yaw[count - 1].value;
        previous + (angle - previous + 180.).rem_euclid(360.) - 180.
      };
      yaw[count] = Key {
        at: f.at,
        value: angle,
        ..key
      };
      pitch[count] = Key {
        at: f.at,
        value: tilt,
        ..key
      };
      count += 1;
    }
    Some((
      Key::sample(&yaw[..count], at)?,
      Key::sample(&pitch[..count], at)?,
    ))
  };
  if let Some(aim) = direction(None) {
    (pose.yaw, pose.pitch) = aim;
  }
  for p in &mut pose.people {
    if let Some(aim) = direction(Some(p.id)) {
      (p.aim_yaw, p.aim_pitch) = aim;
    }
  }
}
