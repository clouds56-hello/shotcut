//! Compare a tracked box with the taking gate. The visible part of a
//! cropped box is useful for picking, but cannot give the subject's size.
use super::{Horizon, Panorama, PanoramaFollow, PanoramaMapping, TrackedPerson};
use crate::{Error, Id, Project, Size, Time, invalid};
use euclid::default::Rotation3D;
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SubjectFraming {
  /// Unclipped bounds in the taking picture, excluding display bars.
  Inside {
    height: f64,
    bounds: [f64; 4],
  },
  /// The complete box spans an edge. Its projection may be unbounded.
  Clipped {
    bounds: Option<[f64; 4]>,
  },
  Outside,
  /// A short interpolation can aim the lens but cannot measure a body.
  Gap,
  /// No reliable observation of this person during the pass.
  Lost,
  /// The recording time falls outside the tracking pass.
  Untracked,
}

impl SubjectFraming {
  /// The view takes locked recording directions into camera space.
  pub fn measure(
    person: Option<&TrackedPerson>,
    view: Rotation3D<f64>,
    gate: Size,
    fov: f64,
  ) -> Self {
    Self::measure_in(
      person,
      view,
      gate,
      PanoramaMapping::perspective((fov.to_radians() * 0.5).tan()),
    )
  }

  /// Measure in the same map that produced the displayed picture.
  pub fn measure_in(
    person: Option<&TrackedPerson>,
    view: Rotation3D<f64>,
    gate: Size,
    mapping: PanoramaMapping,
  ) -> Self {
    let Some(p) = person else { return Self::Lost };
    if !p.visible {
      return Self::Gap;
    }
    let aspect = f64::from(gate.width) / f64::from(gate.height);
    let half = mapping.half_width();
    let Some(plane) = p.bounds_in(aspect, |yaw, pitch| mapping.project(view, yaw, pitch)) else {
      // Near the tangent plane a corner can be behind the camera.
      // Test the frustum before the perspective divide, retaining
      // possible partial intersections without reporting a height.
      let mut rejected = [true; 5];
      for [yaw, pitch] in p.contour() {
        let ray = Panorama::ray(view, yaw, pitch);
        let w = mapping.depth(ray) * half;
        let h = w / aspect;
        let beyond = [
          ray.x <= 0.,
          ray.y <= -w,
          ray.y >= w,
          ray.z <= -h,
          ray.z >= h,
        ];
        for (side, outside) in rejected.iter_mut().zip(beyond) {
          *side &= outside;
        }
      }
      return if rejected.contains(&true) {
        Self::Outside
      } else {
        Self::Clipped { bounds: None }
      };
    };
    let bounds = plane.map(|x| 0.5 + 0.5 * x / half);
    let [l, t, r, b] = bounds;
    if r <= 0. || b <= 0. || l >= 1. || t >= 1. {
      Self::Outside
    } else if bounds.iter().all(|v| (-1e-9..=1. + 1e-9).contains(v)) {
      Self::Inside {
        height: b - t,
        bounds,
      }
    } else {
      Self::Clipped {
        bounds: Some(bounds),
      }
    }
  }
}

#[derive(Clone, Debug, Serialize)]
pub struct PanoramaFraming {
  pub source: Id,
  pub person: u32,
  pub samples: Vec<FramingSample>,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct FramingSample {
  pub at: Time,
  pub source_at: Time,
  pub framing: SubjectFraming,
}

impl Project {
  /// Check the *evaluated* move, including intervals between planned
  /// poses. The subject number belongs to this shot's recording only.
  pub fn panorama_framing(
    &self,
    id: &Id,
    person: u32,
    times: &[Time],
  ) -> Result<PanoramaFraming, Error> {
    let shot = self.shot(id)?;
    let source = self
      .shot_original(id)
      .ok_or_else(|| invalid(id, "expected a shot of a panorama recording or trim"))?;
    let tracking = self
      .panorama_media(&shot.source)
      .and_then(|media| media.panorama_tracking())
      .ok_or_else(|| invalid(id, "no panorama tracking pass on this shot"))?;
    if !tracking.supports(PanoramaFollow::Person(person)) {
      return Err(invalid(id, "unknown tracked person on this recording"));
    }
    if !(1..=4096).contains(&times.len()) || times.iter().any(|&t| t >= shot.duration) {
      return Err(invalid(
        id,
        "provide 1 to 4096 sample times inside the shot",
      ));
    }
    let person = tracking.subject(person);
    let mut samples = Vec::with_capacity(times.len());
    for &at in times {
      let input = shot.timing(at)?.input;
      let source_at = self.sample(&shot.source, input)?.at;
      let framing = if let Some(sample) = tracking.sample(source_at) {
        let camera = self.camera_at(shot, at)?;
        let lens = camera
          .panorama()
          .filter(|v| v.horizon == Horizon::Locked)
          .ok_or_else(|| {
            invalid(
              id,
              "use a locked horizon for offline framing or inspect this angle in the monitor",
            )
          })?;
        let body = sample.people.iter().find(|p| p.id == person);
        let view = Panorama::rotation(camera.yaw, camera.pitch, camera.roll).inverse();
        SubjectFraming::measure_in(body, view, shot.size, lens.mapping(camera.zoom))
      } else {
        SubjectFraming::Untracked
      };
      samples.push(FramingSample {
        at,
        source_at,
        framing,
      });
    }
    Ok(PanoramaFraming {
      source: source.clone(),
      person,
      samples,
    })
  }
}
