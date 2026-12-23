//! Read the taking camera and the subject in the same pose. This
//! inspection needs neither media access nor a rendered frame.
mod continuity;
mod route;
mod sampling;
use crate::{
  Anchor, Camera, Error, Id, Layer, Object, Project, Projection, Shot, Size, Span, Time, Timing,
  invalid,
};
use route::Filming;
use serde::{Deserialize, Serialize};

/// A recorded shot can be trimmed and used several times in a composite.
/// Only the lens and native scene of this shot are measured. The outer
/// shot sees a flat recording of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilmRoute {
  pub shot: Id,
  pub via: Vec<Id>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PathScope {
  Placement {
    sequence: Id,
    placement: Id,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    inside: Option<FilmRoute>,
  },
  Source {
    id: Id,
  },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PathRequest {
  pub scope: PathScope,
  /// Defaults to the point tracked by the shot camera, if any.
  pub target: Option<Anchor>,
  /// Keep the solved camera but do not choose its tracking point as
  /// the inspected subject. Incompatible with an explicit target.
  #[serde(default)]
  pub camera_only: bool,
  /// Optional exact time on the sequence or source clock.
  pub at: Option<Time>,
  /// Maximum number of regular samples, apart from the exact time.
  pub samples: Option<u16>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MotionPath {
  pub scope: PathScope,
  pub span: Span,
  pub step: Time,
  pub sparse: bool,
  pub shot: Option<Id>,
  pub source: Id,
  pub target: Option<Anchor>,
  pub samples: Vec<PathSample>,
  /// One entry per sample. The first has no predecessor.
  pub connect: Vec<PathLinks>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PathSample {
  pub at: Time,
  pub shot_at: Option<Time>,
  /// Shot source time (scene time when a point is selected).
  /// Speeds include any enclosing clock and refer to the requested scope.
  pub timing: Timing,
  pub camera: Option<Camera>,
  /// The camera's own anchor can differ from the selected part.
  pub tracked: Option<[f64; 3]>,
  /// A parallel camera has a gate but no finite eye.
  pub eye: Option<[f64; 3]>,
  pub point: Option<PathPoint>,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize)]
pub struct PathLinks {
  pub camera: bool,
  pub point: bool,
  /// The focal distance can jump independently of both the taking
  /// camera's pose and the point being inspected.
  pub focus: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PathPoint {
  pub world: [f64; 3],
  /// Top-left normalized projection. Coordinates outside the gate are
  /// deliberate. A point behind the lens has no such coordinate.
  pub gate: Option<[f64; 2]>,
  /// Artwork enabled, in its span and nontransparent. This does not
  /// attempt to decide occlusion or guess the viewer's solo controls.
  pub active: bool,
  pub local: Option<Time>,
  pub timing: Option<Timing>,
}

fn combined(outer: Timing, inner: Timing) -> Timing {
  Timing {
    input: inner.input,
    speed: inner.speed * outer.speed,
    holding: inner.holding || outer.holding,
    // A layer-local interval would be misleading in the containing clock.
    interval: None,
  }
}

struct Plan<'a> {
  project: &'a Project,
  scope: Filming,
  shot: Option<&'a Shot>,
  input: Id,
  target: Option<(&'a Anchor, &'a Layer, Size)>,
}

impl<'a> Plan<'a> {
  fn resolve(project: &'a Project, request: &'a PathRequest) -> Result<Self, Error> {
    let scope = Filming::resolve(project, &request.scope)?;
    let shot = match &project.get(&scope.owner)?.object {
      Object::Shot(shot) => Some(shot.as_ref()),
      _ => None,
    };
    let input = shot.map_or(&scope.owner, |s| &s.source).clone();
    let target = match (request.camera_only, request.target.as_ref()) {
      (true, Some(_)) => {
        return Err(invalid(
          &input,
          "choose either camera_only or a layer target",
        ));
      }
      (true, None) => None,
      (false, target) => target.or_else(|| shot?.tracking.as_ref().map(|t| &t.target)),
    };
    let target = if let Some(target) = target {
      let entry = &project.get(&input)?.object;
      let stage = entry.stage().ok_or_else(|| {
        invalid(
          &input,
          "select the shot filming the original scene to inspect a layer",
        )
      })?;
      let layer = stage
        .layers
        .iter()
        .find(|l| l.id == target.layer)
        .ok_or_else(|| invalid(&input, format!("missing path target '{}'", target.layer)))?;
      target.check_position(&input, entry.lighting().is_some(), layer)?;
      Some((target, layer, stage.size))
    } else if shot.is_none() {
      return Err(invalid(
        &input,
        "select a layer to inspect a camera-free scene",
      ));
    } else {
      None
    };
    Ok(Self {
      project,
      scope,
      shot,
      input,
      target,
    })
  }

  fn sample(&self, at: Time, frame: Option<&crate::Picture>) -> Result<PathSample, Error> {
    let local = self.scope.timing(at)?;
    let input = match self.shot {
      Some(shot) => combined(local, shot.timing(local.input)?),
      None => local,
    };
    if let Some(picture) = frame
      && (picture.shot != self.scope.owner || picture.at != local.input)
    {
      return Err(invalid(
        &self.scope.owner,
        "picture and path time do not match",
      ));
    }
    let plane = self.target.and_then(|(target, _, _)| {
      let crate::Content::Scene {
        scene, at, layers, ..
      } = &frame?.content
      else {
        return None;
      };
      (scene == &self.input && *at == input.input)
        .then(|| layers.iter().find(|l| l.layer == target.layer))
        .flatten()
    });
    // Drawing already solved visible layers and the taking camera. Only
    // the headless query and an absent controller need a fresh pose.
    let pose = (self.target.is_some() && plane.is_none()
      || frame.is_none() && self.shot.is_some_and(Shot::needs_pose))
    .then(|| self.project.scene_pose(&self.input, input.input))
    .transpose()?;
    let camera = match (self.shot, frame) {
      (None, _) => None,
      (Some(_), Some(picture)) => Some(picture.camera),
      (Some(shot), None) => Some(self.project.camera_with_pose(
        shot,
        local.input,
        pose.as_ref(),
      )?),
    };
    let tracked = match frame {
      Some(picture) => picture.target,
      None => pose
        .as_ref()
        .zip(self.shot.and_then(|s| s.tracking.as_ref()))
        .map(|(pose, tracking)| pose.point(&tracking.target))
        .transpose()?,
    };
    let eye = camera.and_then(|c| match c.projection {
      Projection::Perspective { distance } => Some(c.world([0., 0., distance])),
      Projection::Orthographic | Projection::Panorama(_) => None,
    });
    let point = if let Some((anchor, layer, size)) = self.target {
      let (world, on) = if let Some(p) = plane {
        (anchor.locate(p.transform, p.mesh.as_ref())?, p.opacity > 0.)
      } else {
        let pose = pose.as_ref().expect("an unpainted target has a pose");
        let part = pose
          .get(&anchor.layer)
          .ok_or_else(|| invalid(&self.input, "missing layer pose"))?;
        (
          anchor.locate(part.world, part.mesh.as_ref())?,
          part.opacity > 0.,
        )
      };
      let gate = camera
        .zip(self.shot)
        .and_then(|(c, s)| c.project(world, size, s.size));
      let local = layer.span.local(input.input)?;
      let active = self.scope.enabled() && layer.visible && local.is_some() && on;
      let source = local
        .map(|t| layer.timing(t))
        .transpose()?
        .map(|t| combined(input, t));
      Some(PathPoint {
        world,
        gate,
        active,
        local,
        timing: source,
      })
    } else {
      None
    };
    Ok(PathSample {
      at,
      shot_at: self.shot.map(|_| local.input),
      timing: input,
      camera,
      tracked,
      eye,
      point,
    })
  }
}

impl Project {
  /// Resolve one exact reading from the unmodified picture for that
  /// instant. Useful when a sparse trail skips the displayed frame.
  pub fn picture_motion(
    &self,
    request: &PathRequest,
    picture: &crate::Picture,
  ) -> Result<PathSample, Error> {
    let at = request
      .at
      .ok_or_else(|| invalid(&picture.shot, "an exact picture time is required"))?;
    Plan::resolve(self, request)?.sample(at, Some(picture))
  }

  pub fn motion_path(&self, request: &PathRequest) -> Result<MotionPath, Error> {
    Ok(
      self
        .motion_path_while(request, || true)?
        .expect("an unconditional request cannot be cancelled"),
    )
  }

  /// An obsolete native request can release its graph between poses.
  pub fn motion_path_while(
    &self,
    request: &PathRequest,
    current: impl Fn() -> bool,
  ) -> Result<Option<MotionPath>, Error> {
    if !current() {
      return Ok(None);
    }
    let plan = Plan::resolve(self, request)?;
    let continuity = continuity::Continuity::new(&plan)?;
    let (times, sparse) = plan.scope.times(
      request.samples.unwrap_or(144),
      request.at,
      continuity.pose_cost,
    )?;
    let mut samples = Vec::with_capacity(times.len());
    let mut connect = Vec::with_capacity(times.len());
    for time in times {
      if !current() {
        return Ok(None);
      }
      let sample = plan.sample(time, None)?;
      connect.push(match samples.last() {
        Some(previous) => continuity.between(previous, &sample)?,
        None => PathLinks::default(),
      });
      samples.push(sample);
    }
    Ok(Some(MotionPath {
      scope: request.scope.clone(),
      span: plan.scope.span,
      step: plan.scope.step,
      sparse,
      shot: plan.shot.map(|_| plan.scope.owner),
      source: plan.input,
      target: plan.target.map(|(a, _, _)| a.clone()),
      samples,
      connect,
    }))
  }
}
