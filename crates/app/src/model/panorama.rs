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
        // A revised framing pass may change aim, release and interpolation
        // while keeping every observation of the picked person intact.
        fn bounds(
          pass: &review_core::PanoramaTracking,
          id: u32,
        ) -> impl Iterator<Item = (review_core::Time, [f64; 4])> + '_ {
          pass.frames.iter().filter_map(move |f| {
            let p = f.people.iter().find(|p| p.visible && p.id == id)?;
            Some((f.at, [p.yaw, p.pitch, p.width, p.height]))
          })
        }
        prev == now || (prev.span == now.span && bounds(prev, id).eq(bounds(now, id)))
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
      picture.camera = project.panorama_view(self.camera, &picture.content)?;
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
    let mut camera = self.camera;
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
