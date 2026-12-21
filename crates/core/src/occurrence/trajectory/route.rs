//! Resolve a single filming of a subject. A scene may occur several
//! times inside one placement. Keep the clocks down to the chosen lens.
use super::{FilmRoute, PathScope};
use crate::{
  Error, Id, Object, Occurrence, Project, Span, Time, Timing, invalid, occurrence::Trace,
};

pub(super) struct Filming {
  pub owner: Id,
  pub span: Span,
  pub step: Time,
  clock: Clock,
}

enum Clock {
  Placed(Box<Occurrence>),
  Source { offset: Time },
}

impl Filming {
  pub fn resolve(p: &Project, scope: &PathScope) -> Result<Self, Error> {
    match scope {
      PathScope::Placement {
        sequence,
        placement,
        inside,
      } => {
        let cut = p.placement(sequence, placement)?;
        let root = Occurrence::placed(sequence, cut);
        let (owner, clock) = match inside {
          None => (cut.shot.clone(), root),
          Some(film) => (film.shot.clone(), find_film(p, root, &cut.shot, film)?),
        };
        Ok(Self {
          owner,
          span: clock.span,
          step: p.sequence(sequence)?.frame_duration,
          clock: Clock::Placed(Box::new(clock)),
        })
      }
      PathScope::Source { id } => {
        let (owner, offset, duration) = match &p.get(id)?.object {
          Object::Clip(c) => {
            p.shot(&c.source)?;
            (c.source.clone(), c.span.start, c.span.duration)
          }
          Object::Shot(s) => (id.clone(), Time::ZERO, s.duration),
          o => {
            let stage = o
              .stage()
              .ok_or_else(|| invalid(id, "select a scene, a shot or a clip of a shot"))?;
            (id.clone(), Time::ZERO, stage.duration)
          }
        };
        Ok(Self {
          owner,
          span: Span {
            start: Time::ZERO,
            duration,
          },
          step: Time::new(1, 30)?,
          clock: Clock::Source { offset },
        })
      }
    }
  }

  pub fn timing(&self, at: Time) -> Result<Timing, Error> {
    match &self.clock {
      Clock::Placed(o) => o
        .input_timing(at)?
        .ok_or_else(|| invalid(&self.owner, "time outside the filmed shot")),
      Clock::Source { offset } => {
        if self.span.local(at)?.is_none() {
          return Err(invalid(&self.owner, "time outside the source"));
        }
        Ok(Timing {
          input: offset.sample_plus(at)?,
          speed: 1.,
          holding: false,
          interval: None,
        })
      }
    }
  }

  pub fn enabled(&self) -> bool {
    !matches!(&self.clock,Clock::Placed(o) if !o.enabled)
  }
}

fn find_film(
  p: &Project,
  root: Occurrence,
  shot: &Id,
  film: &FilmRoute,
) -> Result<Occurrence, Error> {
  p.shot(&film.shot)?;
  let mut clock = None;
  let mut ambiguous = false;
  let mut walker = Trace {
    project: p,
    origin: shot,
    remaining: 65_536,
    visit: &mut |id, item| {
      if item.post.is_some() || !film.via.starts_with(&item.layers) {
        return false;
      }
      if id == &film.shot && item.layers == film.via {
        ambiguous |= clock.replace(item.clone()).is_some();
        return false;
      }
      true
    },
  };
  walker.record(shot, root)?;
  if ambiguous {
    return Err(invalid(
      &film.shot,
      "more than one filmed use at this layer path",
    ));
  }
  clock.ok_or_else(|| {
    invalid(
      &film.shot,
      "filmed use is absent from this placement and layer path",
    )
  })
}
