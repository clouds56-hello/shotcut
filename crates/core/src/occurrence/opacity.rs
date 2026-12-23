//! Find a frame where the authored layers on one still's route have
//! nonzero opacity. This makes no promise about pixel coverage or depth.
use super::*;
use crate::{SceneOverrides, Shot, rig::OpacityTrack};

/// A bounded still-use query. Zero is only returned for constant zero or
/// after checking every sequence sample inside this route.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UseOpacity {
  Sample { at: Time },
  Zero,
  Unresolved,
}

enum Step<'a> {
  Film(&'a Shot),
  Trim(Time),
  Part(&'a Layer, OpacityTrack<'a>),
}

struct Path<'a> {
  start: Time,
  steps: Vec<Step<'a>>,
}

impl<'a> Path<'a> {
  fn trace(p: &'a Project, route: &'a Occurrence) -> Result<Self, Error> {
    let (mut source, start) = match &route.shot {
      Some(shot) => (
        shot,
        p.placement(&route.sequence, &route.placement)?.span.start,
      ),
      None => (&route.sequence, Time::ZERO),
    };
    let mut steps = Vec::new();
    for (owner, id) in route.layer_owners.iter().zip(&route.layers) {
      // An overlay uses the film clock before the source retime. Stop at
      // that exact owner, including for a film trimmed inside another film.
      while source != owner {
        match &p.get(source)?.object {
          Object::Shot(shot) => {
            steps.push(Step::Film(shot));
            source = &shot.source;
          }
          Object::Clip(clip) => {
            steps.push(Step::Trim(clip.span.start));
            source = &clip.source;
          }
          _ => return Err(invalid(owner, "disconnected input route")),
        }
      }
      let layer = p
        .get(owner)?
        .object
        .layer(id)
        .ok_or_else(|| invalid(owner, "missing route layer"))?;
      steps.push(Step::Part(layer, OpacityTrack::new(p, owner, layer)?));
      source = layer.picture_source();
    }
    Ok(Self { start, steps })
  }

  fn constant(&self) -> Option<bool> {
    let mut known = Some(true);
    for s in &self.steps {
      if let Step::Part(_, track) = s {
        match track.constant() {
          Some(0.) => return Some(false),
          None => known = None,
          _ => {}
        }
      }
    }
    known
  }

  fn opacity(&self, at: Time) -> Result<f64, Error> {
    let mut clock = at.sample_since(self.start)?;
    let mut instance: Option<(&SceneOverrides, Time)> = None;
    let mut opacity = 1.;
    for step in &self.steps {
      clock = match step {
        Step::Film(shot) => shot.timing(clock)?.input,
        Step::Trim(offset) => offset.sample_plus(clock)?,
        Step::Part(layer, track) => {
          let Some(local) = layer.span.local(clock)? else {
            return Ok(0.);
          };
          opacity *= track.at(clock, local, instance)?;
          if opacity == 0. || !layer.visible {
            return Ok(0.);
          }
          instance = layer.controls.as_ref().map(|values| (values, local));
          layer.timing(local)?.input
        }
      };
    }
    Ok(opacity)
  }
}

impl Project {
  /// Check a parked sequence instant without decoding images or solving
  /// geometry. Persistent eye switches participate, preview switches do not.
  pub fn route_opacity(&self, route: &Occurrence, at: Time) -> Result<Option<f64>, Error> {
    if route.span.local(at)?.is_none() {
      return Ok(None);
    }
    if !route.enabled {
      return Ok(Some(0.));
    }
    Path::trace(self, route)?.opacity(at).map(Some)
  }

  pub(crate) fn still_opacity(
    &self,
    route: &Occurrence,
    budget: &mut usize,
  ) -> Result<Option<UseOpacity>, Error> {
    if !route.enabled || route.layers.is_empty() || route.grade.is_some() {
      return Ok(None);
    }
    let path = Path::trace(self, route)?;
    if let Some(on) = path.constant() {
      return Ok((!on).then_some(UseOpacity::Zero));
    }
    let step = self.sequence(&route.sequence)?.frame_duration;
    let start = route.span.start;
    let end = route.span.end()?;
    let ceil = |t: Time| -> Result<u64, Error> {
      let i = t.index_of(step)?;
      Ok(i.saturating_add(u64::from(step.times(i)? < t)))
    };
    let first = ceil(start)?;
    let count = ceil(end)?.saturating_sub(first);
    // Charge for every ancestor. Keep one complex item or a very long
    // source from consuming the entire navigation budget.
    let cost = path.steps.len().max(1);
    let samples = count.min(1024).min((*budget / cost) as u64);
    if samples == 0 {
      return Ok(Some(UseOpacity::Unresolved));
    }
    let at = |index| step.times(first + index);
    let middle = count / 2;
    let mut best = (0., middle);
    for i in 0..samples {
      // Probe the midpoint first. For a long take distribute probes over
      // the whole interval. A skipped frame can never establish zero.
      let bucket = (samples / 2 + i) % samples;
      let index = (u128::from(bucket) * u128::from(count) / u128::from(samples)) as u64;
      *budget -= cost;
      let opacity = path.opacity(at(index)?)?;
      if opacity > best.0 || (opacity == best.0 && index.abs_diff(middle) < best.1.abs_diff(middle))
      {
        best = (opacity, index);
      }
      if best == (1., middle) {
        break;
      }
    }
    Ok(Some(if best.0 > 0. {
      UseOpacity::Sample { at: at(best.1)? }
    } else if samples == count {
      UseOpacity::Zero
    } else {
      UseOpacity::Unresolved
    }))
  }
}
