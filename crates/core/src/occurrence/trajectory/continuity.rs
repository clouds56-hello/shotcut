//! An omitted key can change what may be drawn between two samples.
//! Evaluate boundaries on the clock that owns each curve. This stays
//! correct through ramps, repeated times and a trimmed recording.
use super::{PathLinks, PathSample, Plan};
use crate::{Channel, Easing, Error, Id, Motion, Property, Span, Time};

#[derive(Default)]
pub(super) struct Continuity<'a> {
  curves: Vec<Curve<'a>>,
  pub pose_cost: usize,
}

struct Curve<'a> {
  keys: &'a [crate::Key],
  opacity: bool,
  clock: Clock,
  affects: PathLinks,
}

#[derive(Clone, Copy)]
enum Clock {
  Shot,
  Input,
  Layer(Span),
  Role { span: Span, offset: Time },
}

impl<'a> Continuity<'a> {
  pub fn new(plan: &Plan<'a>) -> Result<Self, Error> {
    let p = plan.project;
    let mut out = Self::default();
    let bound = plan
      .shot
      .and_then(|s| s.focus_target.as_ref())
      .map(|a| &a.layer);
    if let Some(motion) = plan.shot.and_then(|s| s.motion.as_ref()) {
      let clock = match motion {
        Motion::Input { .. } => Clock::Input,
        _ => Clock::Shot,
      };
      for channel in &p.animation(motion)?.channels {
        if channel.property == Property::Aperture {
          continue;
        }
        let distance = channel.property == Property::FocusDistance;
        out.curves.push(Curve {
          keys: &channel.keys,
          opacity: false,
          clock,
          affects: PathLinks {
            camera: !distance,
            point: false,
            focus: distance || bound.is_some(),
          },
        });
      }
    }
    let target = plan.target.map(|(a, _, _)| &a.layer);
    let tracking = plan
      .shot
      .and_then(|s| s.tracking.as_ref())
      .map(|t| &t.target.layer);
    if target.is_none() && tracking.is_none() && bound.is_none() {
      return Ok(out);
    }
    let Some(stage) = p.get(&plan.input)?.object.stage() else {
      return Ok(out);
    };
    let inputs = |layer: Option<&'a Id>| {
      layer
        .map(|id| match p.rigs.get(&plan.input) {
          Some(rig) => rig.pose_inputs(stage, id),
          None => std::collections::BTreeSet::from([id]),
        })
        .unwrap_or_default()
    };
    let point = inputs(target);
    let camera = inputs(tracking);
    let focus = inputs(bound);
    let mut add = |id: &Id, channel: &'a Channel, clock: Clock| {
      let affects = if channel.property == Property::Opacity {
        // Visibility only suppresses the artwork. An invisible parent
        // still moves a child and can still drive the tracking mount.
        PathLinks {
          camera: false,
          point: target == Some(id),
          focus: false,
        }
      } else {
        PathLinks {
          camera: camera.contains(id),
          point: point.contains(id),
          focus: focus.contains(id),
        }
      };
      if affects.point || affects.camera || affects.focus {
        out.curves.push(Curve {
          keys: &channel.keys,
          opacity: channel.property == Property::Opacity,
          clock,
          affects,
        });
      }
    };
    out.pose_cost = stage.layers.len();
    for layer in &stage.layers {
      if let Some(motion) = &layer.motion {
        for channel in &p.animation(motion)?.channels {
          add(&layer.id, channel, Clock::Layer(layer.span));
        }
      }
    }
    for b in &stage.rig.bindings {
      let channels = &p.animation(&b.motion)?.channels;
      out.pose_cost = out.pose_cost.saturating_add(channels.len());
      for channel in channels {
        let id = &b.targets[channel.target.as_ref().expect("validated role")];
        add(
          id,
          channel,
          Clock::Role {
            span: b.span,
            offset: b.offset,
          },
        );
      }
    }
    for morph in &stage.rig.morphs {
      if morph.strength == 0. {
        continue;
      }
      let affects = PathLinks {
        point: morph.targets.keys().any(|id| point.contains(id)),
        camera: morph.targets.keys().any(|id| camera.contains(id)),
        focus: morph.targets.keys().any(|id| focus.contains(id)),
      };
      if affects.point || affects.camera || affects.focus {
        out.curves.push(Curve {
          keys: &morph.keys,
          opacity: false,
          clock: Clock::Input,
          affects,
        });
      }
    }
    Ok(out)
  }

  pub fn between(&self, a: &PathSample, b: &PathSample) -> Result<PathLinks, Error> {
    let mut links = PathLinks {
      camera: a.camera.is_some() && b.camera.is_some(),
      focus: [a.camera, b.camera]
        .into_iter()
        .all(|c| c.is_some_and(|c| c.lens.is_some())),
      point: [&a.point, &b.point]
        .into_iter()
        .all(|p| p.as_ref().is_some_and(|p| p.active)),
    };
    for curve in &self.curves {
      if (links.camera && curve.affects.camera
        || links.point && curve.affects.point
        || links.focus && curve.affects.focus)
        && curve.breaks(a, b)?
      {
        links.camera &= !curve.affects.camera;
        links.point &= !curve.affects.point;
        links.focus &= !curve.affects.focus;
      }
    }
    Ok(links)
  }
}

impl Curve<'_> {
  fn breaks(&self, a: &PathSample, b: &PathSample) -> Result<bool, Error> {
    let (start, end) = (a.timing.input, b.timing.input);
    let (left, right) = match self.clock {
      Clock::Shot => (a.shot_at.expect("filmed"), b.shot_at.expect("filmed")),
      Clock::Input => (start, end),
      Clock::Layer(span) => {
        let clamp = |at: Time| {
          at.max(span.start)
            .sample_since(span.start)
            .map(|v| v.min(span.duration))
        };
        (clamp(start)?, clamp(end)?)
      }
      Clock::Role { span, offset } => {
        if end < span.start || start >= span.end()? {
          return Ok(false);
        }
        // A binding can instantly take over or release a property.
        if start < span.start || end >= span.end()? {
          return Ok(true);
        }
        let at = |t: Time| t.sample_since(span.start)?.sample_plus(offset);
        (at(start)?, at(end)?)
      }
    };
    if left == right {
      return Ok(false);
    }
    let keys = self.keys;
    let first = keys.partition_point(|key| key.at <= left);
    let opacity = self.opacity;
    for (i, key) in keys
      .iter()
      .enumerate()
      .skip(first)
      .take_while(|(_, k)| k.at <= right)
    {
      if opacity {
        if key.value == 0. {
          return Ok(true);
        }
      } else if i > 0 && keys[i - 1].easing == Easing::Hold && keys[i - 1].value != key.value {
        return Ok(true);
      }
    }
    Ok(false)
  }
}
