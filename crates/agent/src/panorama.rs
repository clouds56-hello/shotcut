//! Inspect a lens without a document, a viewer or any local settings.
use super::{Error, Result};
use review_core::{
  Camera, Panorama, PanoramaCorrection, PanoramaPreset, PanoramaProfile, Projection, Size,
  ZoomResponse,
};
use serde_json::{Value, json};

pub(super) fn profile(
  preset: PanoramaPreset,
  correction: PanoramaCorrection,
  horizontal_fov: Option<f64>,
  target_height: Option<f64>,
  lead_room: Option<f64>,
) -> Result<PanoramaProfile> {
  let base = preset.profile();
  let profile = PanoramaProfile {
    preset,
    correction,
    horizontal_fov: horizontal_fov.unwrap_or(base.horizontal_fov),
    target_height: target_height.unwrap_or(base.target_height),
    lead_room: lead_room.unwrap_or(base.lead_room),
  };
  if !profile.valid() {
    return Err(Error::Invalid(
      "expected horizontal_fov in 1–170, target_height in 0.05–0.9 and lead_room in 0–0.35",
    ));
  }
  Ok(profile)
}

pub(super) fn defaults(
  profile: PanoramaProfile,
  zoom: Option<f64>,
  gate: Option<Size>,
) -> Result<Value> {
  let gate = gate.unwrap_or(Panorama::GATE);
  if !(1..=16384).contains(&gate.width) || !(1..=16384).contains(&gate.height) {
    return Err(Error::Invalid(
      "panorama gate dimensions must be between 1 and 16384",
    ));
  }
  let lens = Panorama {
    correction: Some(profile.correction),
    horizontal_fov: profile.horizontal_fov,
    ..Panorama::default()
  };
  let camera = Camera {
    zoom: zoom.unwrap_or(1.),
    projection: Projection::Panorama(lens),
    ..Camera::default()
  };
  let id = "panorama".parse().map_err(Error::Invalid)?;
  let camera = camera.checked_panorama(&id, Projection::Orthographic)?;
  let angles = lens.mapping(camera.zoom).angles(gate);
  let preview = PanoramaProfile::preview();
  let edit = PanoramaProfile::edit();
  Ok(json!({
    "preview": preview,
    "edit": edit,
    "presets": {
      "ski_follow": PanoramaPreset::SkiFollow.profile(),
      "ski_cinematic": PanoramaPreset::SkiCinematic.profile(),
      "wide_landscape": PanoramaPreset::WideLandscape.profile(),
    },
    "auto_zoom": preview.zoom(ZoomResponse::Smooth),
    "response": {"ahead":ZoomResponse::Smooth,"pick":ZoomResponse::Quick},
    "auto": {
      "start_fov":PanoramaCorrection::START_FOV,
      "full_fov":PanoramaCorrection::FULL_FOV,
      "max_panini":PanoramaCorrection::MAX_AUTO,
      "curve":"smoothstep"
    },
    "resolved": {
      "profile": profile, "camera":camera, "gate":gate,
      "algorithm":if angles.panini > 0. { "panini" } else { "perspective" },
      "panorama_angles":angles
    }
  }))
}
