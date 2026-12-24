//! A manual reframe is scoped to a single use of a picture in the
//! monitor. A repeated shot or a different side of a blend must keep
//! its own camera, even if playback was running during the gesture.
use super::{Content, Id, Picture};
use review_core::{Camera, PanoramaFollow, Project};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Look {
  pub placement: Option<Id>,
  pub shot: Id,
  pub camera: Camera,
}

/// A longer analysis can add observations. A reviewer can also hide a
/// previously interpolated box during a short crossing. Keep the pick
/// when the original bounds are still there and the same lock can run
/// through that instant. An erased box or a different person releases it.
fn retains_pick(
  prev: &review_core::PanoramaTracking,
  now: &review_core::PanoramaTracking,
  id: u32,
) -> bool {
  if prev == now {
    return true;
  }
  if prev.span != now.span || !now.supports(PanoramaFollow::Person(id)) {
    return false;
  }
  let before = prev.subject(id);
  let after = now.subject(id);
  let mut updated = now.frames.iter();
  let mut matched = false;
  for f in prev.frames.iter() {
    let Some(p) = f
      .people
      .iter()
      .find(|p| p.visible && prev.subject(p.id) == before)
    else {
      continue;
    };
    let Some(frame) = updated.find(|entry| entry.at >= f.at) else {
      return false;
    };
    let Some(q) = frame.people.iter().find(|q| q.id == p.id) else {
      return false;
    };
    if frame.at != f.at
      || now.subject(q.id) != after
      || (p.yaw, p.pitch, p.width, p.height) != (q.yaw, q.pitch, q.width, q.height)
    {
      return false;
    }
    if !q.visible
      && !now
        .sample(f.at)
        .is_some_and(|pose| pose.people.iter().any(|p| p.id == after && !p.visible))
    {
      return false;
    }
    matched = true;
  }
  matched
}

impl Look {
  pub fn matches(&self, placement: Option<&Id>, shot: &Id) -> bool {
    self.placement.as_ref() == placement && &self.shot == shot
  }
  /// Only called after checking that the authored shot and time mapping
  /// still match. A local tracking number alone is not an identity.
  pub(super) fn compatible(&self, old: &Project, next: &Project) -> bool {
    let input = next.shot(&self.shot).map_or(&self.shot, |s| &s.source);
    let (Some(a), Some(b)) = (old.panorama_media(input), next.panorama_media(input)) else {
      return false;
    };
    if a.water_calibration().is_some() != b.water_calibration().is_some() {
      return false;
    }
    match self.camera.panorama().and_then(|lens| lens.follow) {
      None => true,
      Some(PanoramaFollow::Ahead) => b.panorama_tracking().is_some(),
      Some(PanoramaFollow::Person(id)) => {
        let (Some(prev), Some(now)) = (a.panorama_tracking(), b.panorama_tracking()) else {
          return false;
        };
        retains_pick(prev, now, id)
      }
    }
  }

  pub fn apply(
    &self,
    project: &Project,
    placement: Option<&Id>,
    picture: &mut Picture,
  ) -> anyhow::Result<()> {
    if self.matches(placement, &picture.shot) && matches!(picture.content, Content::Panorama { .. })
    {
      picture.camera = project.panorama_view_in(self.camera, &picture.content, picture.size)?;
    }
    Ok(())
  }
}

impl Look {
  pub fn dragged(&self, dx: f32, dy: f32, width: f32) -> Camera {
    let mut camera = self.camera.with_follow(None);
    let Some(lens) = camera.panorama() else {
      return camera;
    };
    let scale = lens.fov_at(camera.zoom) / f64::from(width.max(1.));
    let x = scale * f64::from(dx);
    let y = scale * f64::from(dy);
    let (s, c) = camera.roll.to_radians().sin_cos();
    camera.yaw = (camera.yaw - x * c + y * s + 180.).rem_euclid(360.) - 180.;
    camera.pitch = (camera.pitch + y * c + x * s).clamp(-90., 90.);
    camera
  }
  pub fn zoomed(&self, delta: f32) -> Camera {
    let mut camera = self.camera.with_auto_zoom(None);
    let Some(lens) = camera.panorama() else {
      return camera;
    };
    let tangent = (lens.horizontal_fov.to_radians() * 0.5).tan();
    let zoom = camera.zoom * (f64::from(delta) * 0.006).exp();
    camera.zoom = zoom.clamp(
      tangent / 75_f64.to_radians().tan(),
      tangent / 5_f64.to_radians().tan(),
    );
    camera
  }
}
