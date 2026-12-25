//! Free angles and pointer gestures belong to one placement. A follow
//! request can accompany one continuous take across changes of angle.
mod continuity;
use super::{Content, Id, Model, Picture};
use review_core::{Camera, PanoramaFollow, PanoramaView, PanoramaZoom, Project, ZoomResponse};
use std::{collections::BTreeMap, sync::Arc};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Look {
  pub placement: Option<Id>,
  pub shot: Id,
  pub camera: Camera,
  /// The anchor above stays fixed while the current shot changes.
  /// Rebuild membership from the project on refresh and handoff.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub through: Option<Arc<BTreeMap<Id, Id>>>,
  /// Only a manual monitor override can remember a suspended driver.
  /// The rendered camera and the saved shot never receive this field.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub held_auto_zoom: Option<PanoramaZoom>,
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

impl Model {
  /// Only a personal comparison has a single subject across angles.
  pub(crate) fn compared_person(&self) -> Option<u32> {
    if !self.panorama_pair() || self.source.is_some() {
      return None;
    }
    let look = self.look.as_ref()?;
    look.placement.as_ref()?;
    match look.camera.panorama()?.follow? {
      PanoramaFollow::Person(id) => Some(id),
      PanoramaFollow::Ahead => None,
    }
  }
}

impl Look {
  /// Pointer capture must never steer a different shot after a cut.
  pub fn matches(&self, placement: Option<&Id>, shot: &Id) -> bool {
    self.placement.as_ref() == placement && &self.shot == shot
  }
  pub fn zoom_settings(&self) -> Option<PanoramaZoom> {
    self.camera.panorama()?.auto_zoom.or(self.held_auto_zoom)
  }

  /// Resolve an inspection against the displayed lens. A second gesture
  /// can arrive before the first manual frame reaches the monitor.
  pub fn request_camera(
    &mut self,
    requested: Camera,
    previous: Option<&Self>,
  ) -> Result<(), review_core::Error> {
    let camera = requested.checked_panorama(&self.shot, self.camera.projection)?;
    if let Some(config) = camera.panorama().and_then(|p| p.auto_zoom) {
      self.camera = camera.with_auto_zoom(Some(config));
      self.held_auto_zoom = None;
    } else {
      self.held_auto_zoom = previous
        .filter(|v| v.covers(self.placement.as_ref(), &self.shot))
        .and_then(Self::zoom_settings)
        .or_else(|| self.zoom_settings());
      self.camera = camera;
    }
    Ok(())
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
    if self.covers(placement, &picture.shot)
      && let Content::Panorama { view, .. } = &mut picture.content
    {
      *view = if self
        .camera
        .panorama()
        .is_some_and(|lens| lens.follow.is_none())
      {
        PanoramaView::FreeLook
      } else {
        PanoramaView::Perspective
      };
      picture.camera = project.panorama_view_in(self.camera, &picture.content, picture.size)?;
    }
    Ok(())
  }
}

impl Look {
  /// A wide establishing shot or a tight detail has no bearing on the
  /// framing the reviewer wants when first picking a person. Respect a
  /// saved follow lens and any zoom already chosen in the monitor.
  pub fn follow_preview(&self, follow: PanoramaFollow, model: &Model) -> Camera {
    let camera = self.camera.with_follow(Some(follow));
    if model
      .look
      .as_ref()
      .is_some_and(|v| v.covers(self.placement.as_ref(), &self.shot))
    {
      return camera;
    }
    // An original or a trim starts in automatic inspection. A shot
    // with an authored follow has its own lens to preserve.
    if self.camera.panorama().is_some_and(|p| p.follow.is_some())
      && model.project.shot(&self.shot).is_ok()
    {
      return camera;
    }
    let response = match follow {
      PanoramaFollow::Person(_) => ZoomResponse::Quick,
      PanoramaFollow::Ahead => ZoomResponse::Smooth,
    };
    camera.with_auto_zoom(Some(PanoramaZoom {
      response,
      ..Default::default()
    }))
  }

  /// Positions are relative to the fitted gate center in gate widths.
  /// Keep the grabbed bearing under the pointer with roll held fixed.
  /// Near a pole the bearing is ambiguous, so turn in local axes.
  pub fn dragged(
    &self,
    displayed: review_core::PanoramaMapping,
    from: [f32; 2],
    to: [f32; 2],
  ) -> Camera {
    let mut camera = self.camera.with_follow(None);
    let Some(mapping) = PanoramaView::FreeLook.mapping(camera) else {
      return camera;
    };
    let roll = review_core::Panorama::rotation(0., 0., camera.roll);
    // The first drag can start on a wide perspective shot or follow.
    // The press belongs to that surface. Only the destination is free.
    let start = roll.transform_vector3d(displayed.ray(from.map(f64::from)));
    let end =
      roll.transform_vector3d(mapping.ray([f64::from(to[0].clamp(-0.5, 0.5)), f64::from(to[1])]));
    let anchor = review_core::Panorama::rotation(0., camera.pitch, 0.).transform_vector3d(start);
    // Pitch keeps the local right component, yaw keeps the anchor's
    // height. The remaining forward component fixes both angles. Limit
    // the solve before its slope becomes singular near a pole. Continue
    // any excess turn in local angles so a drag never reverses there.
    let horizontal_sq = anchor.x * anchor.x + anchor.y * anchor.y;
    const MIN_FORWARD: f64 = 0.2;
    let limit =
      (horizontal_sq - MIN_FORWARD.powi(2)).max(0.).sqrt() * (anchor.x / MIN_FORWARD).clamp(0., 1.);
    let angles = |ray: [f64; 3]| {
      let [x, y, z] = ray;
      let right = y.clamp(-limit, limit);
      let forward = (horizontal_sq - right * right).max(0.).sqrt();
      let excess = y.clamp(-1., 1.).asin() - right.asin();
      [
        right.atan2(forward) + excess,
        z.atan2(x) - anchor.z.atan2(forward),
      ]
    };
    let [a, b] = angles(start.to_array());
    let [x, y] = angles(end.to_array());
    camera.yaw = (camera.yaw + (a - x).to_degrees() + 180.).rem_euclid(360.) - 180.;
    camera.pitch = (camera.pitch + (y - b).to_degrees()).clamp(-90., 90.);
    camera
  }
  pub fn zoomed(&self, delta: f32) -> Camera {
    let mut camera = self.camera.with_auto_zoom(None);
    let Some(lens) = camera.panorama() else {
      return camera;
    };
    let tangent = (lens.horizontal_fov.to_radians() * 0.5).tan();
    let zoom = camera.zoom * (f64::from(delta) * 0.006).exp();
    // Extend the ordinary wheel range for a custom driver. A manual lens
    // outside both ranges can still return gradually on the first tick.
    let (near, far) = self
      .zoom_settings()
      .map_or((10., 150.), |c| (c.min_fov.min(10.), c.max_fov.max(150.)));
    let at = |fov: f64| tangent / (0.5 * fov.to_radians()).tan();
    camera.zoom = zoom.clamp(at(far).min(camera.zoom), at(near).max(camera.zoom));
    camera
  }
}
