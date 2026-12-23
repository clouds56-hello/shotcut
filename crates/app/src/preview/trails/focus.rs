//! Read a marked point on the working shot's focus axis. A curve belongs
//! to one placement. The exact value comes only from the displayed frame.
use super::{
  Choice, Model, MotionPath, PathScope, Preview, Project, Subject, Time, Trails, at_time,
};
use review_core::{Id, Lens, PointDepth};
use serde::Serialize;

#[derive(Clone, Copy, Debug, Serialize)]
pub(crate) struct Reading {
  pub at: Time,
  pub eye_distance: f64,
  pub focus_distance: f64,
  pub focus_offset: f64,
  pub aperture: f64,
  pub blur_radius_px: f64,
}

impl Reading {
  fn measured(at: Time, gate: Option<[f64; 2]>, depth: PointDepth, lens: Lens) -> Option<Self> {
    if !gate?.iter().all(|p| (0.0..=1.0).contains(p)) {
      return None;
    }
    Some(Self {
      at,
      eye_distance: depth.eye_distance?,
      focus_distance: lens.focus_distance,
      focus_offset: depth.focus_offset?,
      aperture: lens.aperture,
      blur_radius_px: depth.blur_radius_px?,
    })
  }

  fn on_plane(self) -> bool {
    self.focus_offset.abs() <= 1e-9
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
  OnPlane,
  Bracket,
  Nearest,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub(crate) struct Cue {
  pub kind: Kind,
  pub start: Time,
  pub end: Time,
  pub at: Time,
  pub focus_offset: f64,
}

impl Cue {
  fn new(kind: Kind, a: Reading, b: Reading) -> Self {
    let pick = if a.focus_offset.abs() <= b.focus_offset.abs() {
      a
    } else {
      b
    };
    Self {
      kind,
      start: a.at,
      end: b.at,
      at: pick.at,
      focus_offset: pick.focus_offset,
    }
  }
}

#[derive(Clone, Copy)]
pub(crate) struct Sample {
  pub reading: Reading,
  pub join: bool,
  focus_link: bool,
}

pub(crate) struct Plot {
  pub samples: Vec<Sample>,
  pub depth_range: [f64; 2],
  pub cues: Vec<Cue>,
}

impl Plot {
  pub(super) fn build(graph: &Project, path: &MotionPath) -> Option<Self> {
    let shot = graph.shot(path.shot.as_ref()?).ok()?;
    shot.camera.lens?;
    let source = graph.get(&path.source).ok()?.object.stage()?.size;
    let mut samples = Vec::with_capacity(path.samples.len());
    let mut previous = false;
    for (s, link) in path.samples.iter().zip(&path.connect) {
      let value = s.point.as_ref().filter(|p| p.active).and_then(|p| {
        let camera = s.camera?;
        let depth = camera.point_depth(p.world, source, shot.size);
        Reading::measured(s.at, p.gate, depth, camera.lens?)
      });
      if let Some(reading) = value {
        samples.push(Sample {
          reading,
          join: previous && link.camera && link.point,
          focus_link: link.focus,
        });
      }
      previous = value.is_some();
    }
    Self::from_samples(samples)
  }

  /// A bracket identifies two observed samples on opposite sides of
  /// focus. Never synthesize an in-between frame or bridge a hidden part,
  /// a held focus step or a closed aperture.
  fn from_samples(samples: Vec<Sample>) -> Option<Self> {
    let mut depth_range = [samples.first()?.reading.eye_distance; 2];
    let mut cues = Vec::<Cue>::new();
    let mut previous: Option<Reading> = None;
    let mut nearest: Option<Reading> = None;
    for s in &samples {
      let b = s.reading;
      depth_range[0] = depth_range[0].min(b.eye_distance);
      depth_range[1] = depth_range[1].max(b.eye_distance);
      if b.aperture <= 0. {
        previous = None;
        continue;
      }
      if nearest.is_none_or(|n| b.focus_offset.abs() < n.focus_offset.abs()) {
        nearest = Some(b);
      }
      let left = previous.filter(|_| s.join && s.focus_link);
      if b.on_plane() {
        if let Some(last) = cues.last_mut()
          && left.is_some_and(Reading::on_plane)
        {
          last.end = b.at;
        } else {
          cues.push(Cue::new(Kind::OnPlane, b, b));
        }
      } else if let Some(a) = left
        && !a.on_plane()
        && a.focus_offset.is_sign_positive() != b.focus_offset.is_sign_positive()
      {
        let cue = Cue::new(Kind::Bracket, a, b);
        if cues.last().is_none_or(|last| last.at != cue.at) {
          cues.push(cue);
        }
      }
      previous = Some(b);
    }
    if cues.is_empty()
      && let Some(n) = nearest
    {
      cues.push(Cue::new(Kind::Nearest, n, n));
    }
    Some(Self {
      samples,
      depth_range,
      cues,
    })
  }
}

#[derive(Serialize)]
pub(crate) struct MarkedFocus<'a> {
  side: &'static str,
  pub placement: &'a Id,
  shot: &'a Id,
  scene: &'a Id,
  target: &'a review_core::Anchor,
  span: review_core::Span,
  pub sparse: bool,
  samples: usize,
  depth_range: [f64; 2],
  pub display_range: [f64; 2],
  pub current: Option<Reading>,
  pub cues: &'a [Cue],
  #[serde(skip)]
  pub points: &'a [Sample],
}

impl MarkedFocus<'_> {
  pub fn cue(&self, at: Time, forward: bool) -> Option<Cue> {
    if forward {
      self.cues.iter().find(|c| c.at > at).or(self.cues.first())
    } else {
      self
        .cues
        .iter()
        .rev()
        .find(|c| c.at < at)
        .or(self.cues.last())
    }
    .copied()
  }
}

pub(super) fn working<'a>(m: &'a Model, p: &Preview) -> Option<Choice<'a>> {
  let marked = if m.observing() {
    m.motion_trails
  } else {
    m.picture_point()
  };
  if !m.lens_open()
    || m.source.is_some()
    || m.reference_only()
    || p.held.is_some()
    || !m.visible_guides()
    || !marked
  {
    return None;
  }
  m.motion_point.as_ref()?;
  let want = at_time(m, false, m.at)?.path()?;
  let cut = m.timeline_cut()?;
  if want.subject != Subject::Point
    || !matches!(&want.scope,PathScope::Placement{placement,..} if *placement==cut.placement)
  {
    return None;
  }
  let shot = m.project.shot(&cut.shot).ok()?;
  shot.camera.lens?;
  let layer = &want.target.as_ref()?.layer;
  m.visibility
    .mask(&m.project, &shot.source)
    .visible(layer)
    .then_some(want)
}

impl Trails {
  fn measured(&self, m: &Model, p: &Preview, placement: &Id) -> Option<Reading> {
    if p.current_slot()? != m.at {
      return None;
    }
    let lens = p
      .shown_optics(false)
      .iter()
      .find(|l| l.placement.as_ref() == Some(placement))?
      .camera
      .lens?;
    if m.observing() {
      let trail = self.get(m, p, false)?;
      let point = trail.exact()?.point.as_ref()?;
      Reading::measured(m.at, point.gate, trail.point_depth(p, false)?, lens)
    } else {
      let point = p.shown_motion_point(m, false)?;
      Reading::measured(m.at, point.gate, point.depth?, lens)
    }
  }

  pub(crate) fn marked_focus(&self, m: &Model, p: &Preview) -> Option<MarkedFocus<'_>> {
    let want = working(m, p)?;
    let pane = &self.panes[0];
    if !want.matches(pane.key.as_ref()?) {
      return None;
    }
    let path = pane.data.as_ref()?.as_ref().ok()?;
    let PathScope::Placement { placement, .. } = &path.scope else {
      return None;
    };
    let plot = pane.focus.get()?.as_ref()?;
    let [lo, hi] = m.camera_track.optics.plots()?.focus.range?;
    let [near, far] = plot.depth_range;
    Some(MarkedFocus {
      side: "b",
      placement,
      shot: path.shot.as_ref()?,
      scene: &path.source,
      target: path.target.as_ref()?,
      span: path.span,
      sparse: path.sparse,
      samples: plot.samples.len(),
      depth_range: plot.depth_range,
      display_range: [lo.min(near), hi.max(far)],
      current: self.measured(m, p, placement),
      cues: &plot.cues,
      points: &plot.samples,
    })
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn point(seconds: u64, delta: f64) -> Sample {
    Sample {
      reading: Reading {
        at: Time::seconds(seconds),
        eye_distance: 100. + delta,
        focus_distance: 100.,
        focus_offset: delta,
        aperture: 5.,
        blur_radius_px: delta.abs() * 0.01,
      },
      join: seconds > 0,
      focus_link: true,
    }
  }

  #[test]
  fn group_on_plane_holds_and_choose_the_nearer_sample_in_each_bracket() {
    let points = [31., -5., -3., 2., 0., 0., 0., 30., -35.]
      .into_iter()
      .enumerate()
      .map(|(i, d)| point(i as u64, d))
      .collect();
    let plot = Plot::from_samples(points).unwrap();
    assert_eq!(plot.depth_range, [65., 131.]);
    let cues = plot.cues;
    assert_eq!(
      cues.iter().map(|c| c.at).collect::<Vec<_>>(),
      [1, 3, 4, 7].map(Time::seconds)
    );
    assert_eq!(cues[0].kind, Kind::Bracket);
    assert_eq!(cues[2].kind, Kind::OnPlane);
    assert_eq!(cues[2].end, Time::seconds(6));
    assert_eq!(cues[3].focus_offset, 30.);
  }

  #[test]
  fn gaps_and_closed_apertures_never_produce_focus_crossings() {
    let mut points = vec![
      point(0, 20.),
      point(1, -2.),
      point(2, 4.),
      point(3, 0.),
      point(4, -21.),
    ];
    points[1].join = false;
    points[2].focus_link = false;
    points[3].reading.aperture = 0.;
    let plot = Plot::from_samples(points.clone()).unwrap();
    assert_eq!(plot.cues.len(), 1);
    assert_eq!(plot.cues[0].kind, Kind::Nearest);
    assert_eq!(plot.cues[0].at, Time::seconds(1));
    for p in &mut points {
      p.reading.aperture = 0.;
    }
    let closed = Plot::from_samples(points).unwrap();
    assert_eq!(closed.depth_range, [79., 120.]);
    assert!(closed.cues.is_empty());
    assert!(Plot::from_samples(vec![]).is_none());
  }
}
