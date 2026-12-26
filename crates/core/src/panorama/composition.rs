//! Author the lens separately from subject tracking. Sample only the
//! requested instants and return ordinary, editable shot-local keys.
mod geometry;
use crate::{
  Animation, Camera, Channel, Easing, Edit, Error, Horizon, Id, Key, Motion, Panorama,
  PanoramaAngles, PanoramaProfile, PanoramaTracking, Project, Projection, Property, Shot, Time,
  TrackedPerson, invalid,
};
use geometry::{Framing, Lens, tangent};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanoramaKey {
  /// The time the camera reaches this pose in the shot.
  pub at: Time,
  pub aim: PanoramaAim,
  #[serde(default = "monotone")]
  pub easing: Easing,
}

fn monotone() -> Easing {
  Easing::Monotone
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PanoramaAim {
  /// A direction in the recording's locked coordinates.
  Angle {
    yaw: f64,
    pitch: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    horizontal_fov: Option<f64>,
    #[serde(default)]
    roll: f64,
  },
  Person {
    person: u32,
    /// Place the measured center bearing here, from the top left.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    anchor: Option<[f64; 2]>,
    /// A different shot time anticipates a turn or delays a pan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sample_at: Option<Time>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    horizontal_fov: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target_height: Option<f64>,
    #[serde(default)]
    roll: f64,
  },
  /// Repeat the previous pose, letting the action move through it.
  Hold {},
}

#[derive(Clone, Debug, Serialize)]
pub struct PanoramaPlan {
  pub source: Id,
  pub profile: PanoramaProfile,
  pub replaces_motion: bool,
  pub releases_follow: bool,
  pub keys: Vec<PlannedAngle>,
  pub edits: Vec<Edit>,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct PlannedAngle {
  pub at: Time,
  pub source_at: Time,
  pub yaw: f64,
  pub pitch: f64,
  pub roll: f64,
  pub horizontal_fov: f64,
  pub panorama_angles: PanoramaAngles,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub subject: Option<FramedPerson>,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct FramedPerson {
  pub person: u32,
  /// Original recording time of the observation used to aim this key.
  pub observed_at: Time,
  pub center: [f64; 2],
  /// Left, top, right, bottom. Intentionally preserve overrun.
  pub bounds: [f64; 4],
  pub height: f64,
}

#[derive(Clone, Copy)]
struct Projected {
  center: [f64; 2],
  bounds: [f64; 4],
  height: f64,
}

struct Planner<'a> {
  project: &'a Project,
  id: &'a Id,
  shot: &'a Shot,
  tracking: Option<&'a PanoramaTracking>,
  profile: PanoramaProfile,
}

fn nearest(previous: f64, next: f64) -> f64 {
  let delta = next - previous;
  if delta.abs() <= 180. {
    next
  } else {
    previous + (delta + 180.).rem_euclid(360.) - 180.
  }
}

fn valid_fov(deg: f64) -> bool {
  (1.0..=170.).contains(&deg)
}

impl Planner<'_> {
  fn source_at(&self, at: Time) -> Result<Time, Error> {
    let input = self.shot.timing(at)?.input;
    Ok(self.project.sample(&self.shot.source, input)?.at)
  }

  /// Estimate lateral movement in shot time, accounting for roll,
  /// retiming, the rear meridian and changes of tracking number. Leave
  /// less space when slowing down, holding still or crossing a gap.
  fn moving_anchor(&self, at: Time, body: TrackedPerson, roll: f64) -> [f64; 2] {
    let center = [0.5; 2];
    if self.profile.lead_room == 0. {
      return center;
    }
    let view = Panorama::rotation(body.yaw, body.pitch, roll).inverse();
    let lateral = |sample: Time| -> Option<f64> {
      let tracking = self.tracking?;
      let frame = tracking.sample(self.source_at(sample).ok()?)?;
      let seen = frame.people.iter().find(|p| p.id == body.id && p.visible)?;
      let direction = Panorama::ray(view, seen.yaw, seen.pitch);
      (direction.x > 0.5).then_some(direction.y)
    };
    let step = Time::millis(300);
    let before = at.sample_since(step).ok().and_then(lateral);
    let after = at
      .sample_plus(step)
      .ok()
      .filter(|&t| t < self.shot.duration)
      .and_then(lateral);
    let movement = match (before, after) {
      (Some(a), Some(b)) => (b - a) * 0.5,
      (Some(a), None) => -a,
      (None, Some(b)) => b,
      _ => return center,
    };
    // Sub-degree changes can be detector noise. Ease towards full
    // lead room by six degrees of movement in the sample window.
    let t = ((movement.abs() - 1_f64.to_radians().sin())
      / (6_f64.to_radians().sin() - 1_f64.to_radians().sin()))
    .clamp(0., 1.);
    let shift = self.profile.lead_room * t * t * (3. - 2. * t);
    [0.5 - shift.copysign(movement), 0.5]
  }

  fn pose(
    &self,
    key: PanoramaKey,
    previous: Option<Lens>,
  ) -> Result<(Lens, Option<FramedPerson>), Error> {
    let fail = |why: &str| invalid(self.id, format!("panorama key at {}: {why}", key.at));
    match key.aim {
      PanoramaAim::Hold {} => Ok((
        previous.ok_or_else(|| fail("a hold needs a preceding pose"))?,
        None,
      )),
      PanoramaAim::Angle {
        yaw,
        pitch,
        roll,
        horizontal_fov,
      } => {
        let horizontal_fov = horizontal_fov.unwrap_or(self.profile.horizontal_fov);
        if !valid_fov(horizontal_fov)
          || !(-90.0..=90.).contains(&pitch)
          || !yaw.is_finite()
          || !roll.is_finite()
        {
          return Err(fail(
            "expected a finite angle, pitch from -90 to 90 and horizontal FOV from 1 to 170 degrees",
          ));
        }
        Ok((
          Lens {
            yaw,
            pitch,
            roll,
            fov: horizontal_fov,
          },
          None,
        ))
      }
      PanoramaAim::Person {
        person,
        anchor,
        sample_at,
        horizontal_fov,
        target_height,
        roll,
      } => {
        let at = sample_at.unwrap_or(key.at);
        if at >= self.shot.duration {
          return Err(fail("sample_at must be inside the shot, before its end"));
        }
        if !roll.is_finite() || !anchor.iter().flatten().all(|n| (0.0..=1.).contains(n)) {
          return Err(fail(
            "expected a finite roll and normalized anchor coordinates",
          ));
        }
        let tracking = self
          .tracking
          .ok_or_else(|| fail("no tracking pass on the original recording"))?;
        let observed_at = self.source_at(at)?;
        let subject = tracking.subject(person);
        let body = tracking
          .sample(observed_at)
          .and_then(|frame| {
            frame
              .people
              .into_iter()
              .find(|p| p.id == subject && p.visible)
          })
          .ok_or_else(|| {
            fail(&format!(
              "no visible observation for person {person} at recording time {observed_at}"
            ))
          })?;
        let framing = Framing {
          person: body,
          anchor: anchor.unwrap_or_else(|| self.moving_anchor(at, body, roll)),
          roll,
          gate: self.shot.size,
          correction: self.profile.correction,
        };
        let fit = |framing: Framing| {
          Ok(match (horizontal_fov, target_height) {
            (Some(fov), None) if valid_fov(fov) => framing.at_fov(fov),
            (None, Some(height)) if height > 0. && height <= 1. => framing.at_height(height),
            (None, None) => framing.suggested_height(self.profile.target_height),
            _ => {
              return Err(fail(
                "choose horizontal_fov from 1 to 170 degrees or target_height in (0, 1]",
              ));
            }
          })
        };
        let mut result = fit(framing)?;
        // An implicit lead must never prevent an otherwise possible
        // composition. A requested anchor, by contrast, is exact.
        if result.is_none() && anchor.is_none() && framing.anchor != [0.5; 2] {
          result = fit(Framing {
            anchor: [0.5; 2],
            ..framing
          })?;
        }
        let (lens, projected) = result.ok_or_else(|| {
          fail("the lens cannot frame this observation at the requested position and size")
        })?;
        Ok((
          lens,
          Some(FramedPerson {
            person: subject,
            observed_at,
            center: projected.center,
            bounds: projected.bounds,
            height: projected.height,
          }),
        ))
      }
    }
  }
}

impl Project {
  /// A read-only proposal. The caller reviews the result and applies
  /// the changes together against the same working token.
  pub fn plan_panorama(&self, id: &Id, keys: &[PanoramaKey]) -> Result<PanoramaPlan, Error> {
    self.plan_panorama_with(id, keys, PanoramaProfile::edit())
  }

  pub fn plan_panorama_with(
    &self,
    id: &Id,
    keys: &[PanoramaKey],
    profile: PanoramaProfile,
  ) -> Result<PanoramaPlan, Error> {
    if !profile.valid() {
      return Err(invalid(id, "invalid panorama profile"));
    }
    let shot = self.shot(id)?;
    let media = self
      .panorama_media(&shot.source)
      .ok_or_else(|| invalid(id, "expected a shot of a panorama recording or trim"))?;
    let source = self
      .shot_original(id)
      .ok_or_else(|| invalid(id, "missing panorama recording"))?
      .clone();
    let base = shot
      .camera
      .for_panorama(media.water_calibration().is_some())
      .panorama()
      .ok_or_else(|| invalid(id, "missing panorama camera"))?;
    let planner = Planner {
      project: self,
      id,
      shot,
      tracking: media.panorama_tracking(),
      profile,
    };
    if keys.is_empty()
      || keys.windows(2).any(|p| p[0].at >= p[1].at)
      || keys.last().is_some_and(|k| k.at > shot.duration)
    {
      return Err(invalid(
        id,
        "provide strictly increasing panorama keys within the shot",
      ));
    }
    let mut angles = Vec::with_capacity(keys.len());
    let mut previous: Option<Lens> = None;
    for key in keys {
      let (mut lens, subject) = planner.pose(*key, previous)?;
      if let Some(prior) = previous {
        lens.yaw = nearest(prior.yaw, lens.yaw);
        lens.roll = nearest(prior.roll, lens.roll);
      } else if subject.is_some() {
        lens.yaw = nearest(0., lens.yaw);
      }
      previous = Some(lens);
      angles.push(PlannedAngle {
        at: key.at,
        source_at: planner.source_at(key.at)?,
        yaw: lens.yaw,
        pitch: lens.pitch,
        roll: lens.roll,
        horizontal_fov: lens.fov,
        panorama_angles: profile.correction.at_fov(lens.fov).angles(shot.size),
        subject,
      });
    }
    let zoom = |a: &PlannedAngle| tangent(base.horizontal_fov) / tangent(a.horizontal_fov);
    let first = angles[0];
    let camera = Camera {
      yaw: first.yaw,
      pitch: first.pitch,
      roll: first.roll,
      zoom: zoom(&first),
      projection: Projection::Panorama(Panorama {
        horizon: Horizon::Locked,
        correction: Some(profile.correction),
        follow: None,
        auto_zoom: None,
        ..base
      }),
      ..Default::default()
    };
    let mut channels = Vec::new();
    for property in [
      Property::Yaw,
      Property::Pitch,
      Property::Roll,
      Property::Zoom,
    ] {
      let values: Vec<_> = keys
        .iter()
        .zip(&angles)
        .map(|(k, a)| Key {
          at: k.at,
          easing: k.easing,
          value: match property {
            Property::Yaw => a.yaw,
            Property::Pitch => a.pitch,
            Property::Roll => a.roll,
            Property::Zoom => zoom(a),
            _ => unreachable!(),
          },
        })
        .collect();
      if values.iter().any(|v| v.value != values[0].value) {
        channels.push(Channel {
          target: None,
          property,
          keys: values,
        });
      }
    }
    let motion = (!channels.is_empty()).then_some(Motion::Inline {
      animation: Animation {
        duration: shot.duration,
        channels,
      },
    });
    let mut edits = Vec::new();
    if camera != shot.camera {
      edits.push(Edit::SetCamera {
        id: id.clone(),
        camera,
      });
    }
    let replaces_motion = shot.motion.is_some() && shot.motion != motion;
    if shot.motion != motion {
      edits.push(Edit::SetMotion {
        id: id.clone(),
        layer: None,
        motion,
      });
    }
    if !edits.is_empty() {
      self.edit(&edits)?;
    }
    Ok(PanoramaPlan {
      source,
      profile,
      keys: angles,
      edits,
      replaces_motion,
      releases_follow: base.follow.is_some(),
    })
  }
}
