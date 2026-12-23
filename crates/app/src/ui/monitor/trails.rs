//! Scene-only graphics. Reproject the whole path into the current
//! observer, including when it follows one part across the stage.
use super::*;
use crate::preview::Trail;
use review_render::Guides;

const PART: u32 = 0x75e4ff;
const LENS: u32 = 0xffbe72;

type Segment = (Point, Point);

fn on_screen(p: Point) -> bool {
  p.into_iter().all(|v| (0.0..=1.).contains(&v))
}

/// Keep very distant subjects out of the stroke tessellator, even
/// when just one end of their movement enters a magnified viewport.
fn clip((start, end): Segment) -> Option<Segment> {
  let (mut low, mut high) = (0_f64, 1_f64);
  for (a, b) in start.into_iter().zip(end) {
    if !a.is_finite() || !b.is_finite() {
      return None;
    }
    let delta = f64::from(b) - f64::from(a);
    if delta == 0. {
      if !(0.0..=1.0).contains(&a) {
        return None;
      }
      continue;
    }
    let left = -f64::from(a) / delta;
    let right = (1. - f64::from(a)) / delta;
    low = low.max(left.min(right));
    high = high.min(left.max(right));
    if low >= high {
      return None;
    }
  }
  let lerp = |t: f64| {
    std::array::from_fn(|i| {
      (f64::from(start[i]) * (1. - t) + f64::from(end[i]) * t).clamp(0., 1.) as f32
    })
  };
  Some((lerp(low), lerp(high)))
}

#[derive(Default)]
struct Stroke {
  before: Vec<Segment>,
  after: Vec<Segment>,
  arrows: Vec<Segment>,
  distance: f32,
  first: Option<Point>,
  width: f32,
  height: f32,
}

impl Stroke {
  fn push(&mut self, from: Point, to: Point, future: bool) {
    let Some((a, b)) = clip((from, to)) else {
      return;
    };
    let (dx, dy) = ((b[0] - a[0]) * self.width, (b[1] - a[1]) * self.height);
    let length = dx.hypot(dy);
    if length < 0.001 {
      return;
    }
    let (u, v) = (dx / length, dy / length);
    let offset = |along: f32, side: f32| {
      [
        a[0] + (u * along - v * side) / self.width,
        a[1] + (v * along + u * side) / self.height,
      ]
    };
    // Use screen-space marks so their size does not change on orbit.
    if future {
      let mut x = -(self.distance % 9.);
      while x < length {
        if x + 5. > 0. {
          self
            .after
            .push((offset(x.max(0.), 0.), offset((x + 5.).min(length), 0.)));
        }
        x += 9.;
      }
    } else {
      self.before.push((a, b));
    }
    let mut arrow = (28. - self.distance).rem_euclid(72.);
    while arrow < length {
      for side in [-3., 3.] {
        self
          .arrows
          .push((offset(arrow - 5., side), offset(arrow, 0.)));
      }
      arrow += 72.;
    }
    self.distance += length;
  }

  fn paint(self, window: &mut Window, rect: Rect, color: u32) {
    let base = color << 8;
    for (lines, alpha, width) in [
      (&self.before, 255, 2.),
      (&self.after, 213, 1.65),
      (&self.arrows, 255, 1.9),
    ] {
      path(window, rect, lines.iter().copied(), 0x0b1522cb, width + 2.);
      path(window, rect, lines.iter().copied(), base | alpha, width);
    }
    if self.distance > 14.
      && let Some(a) = self.first
    {
      let center = pos(rect, a);
      let area = Bounds::new(center - point(px(3.3), px(3.3)), size(px(6.6), px(6.6)));
      window.paint_quad(fill(area, rgba(base | 255)).corner_radii(px(3.3)));
    }
  }
}

/// Keep the measured detail visible, especially on short paired monitors.
pub(super) fn crosshair(window: &mut Window, rect: Rect, p: Point) {
  let w = f32::from(rect.size.width).max(1.);
  let h = f32::from(rect.size.height).max(1.);
  let r = if h < 140. { 3.5 } else { 5. };
  let tip = |i: usize, distance: f32| {
    let angle = std::f32::consts::TAU * i as f32 / 16.;
    [
      p[0] + distance * angle.cos() / w,
      p[1] + distance * angle.sin() / h,
    ]
  };
  let ring = (0..16).map(|i| (tip(i, r), tip(i + 1, r)));
  let arms = (0..4).map(|i| (tip(i * 4, r), tip(i * 4, r * 2.1)));
  let lines = ring.chain(arms).filter_map(clip);
  path(window, rect, lines.clone(), 0x081323e0, 3.1);
  path(window, rect, lines, 0x75e4ffff, 1.3);
}

pub(super) fn draw(window: &mut Window, rect: Rect, guides: &Guides, trail: &Trail) {
  let data = &trail.data;
  for lens in [false, true] {
    if lens && !guides.include_camera || !lens && !trail.show_part {
      continue;
    }
    let mut stroke = Stroke {
      width: f32::from(rect.size.width).max(1.),
      height: f32::from(rect.size.height).max(1.),
      ..Default::default()
    };
    let project = |sample: &review_core::PathSample| {
      if lens {
        sample.camera.map(|c| guides.camera_marker(c))
      } else {
        sample
          .point
          .as_ref()
          .filter(|p| p.active)
          .map(|p| match &data.target {
            Some(anchor) => guides.project_layer(&anchor.layer, p.world),
            None => guides.project(p.world),
          })
      }
    };
    let current = trail.exact().and_then(project);
    let mut previous = None;
    for (sample, link) in data.samples.iter().zip(&data.connect) {
      let point = project(sample);
      if sample.at == data.span.start
        && let Some(p) = point
        && on_screen(p)
      {
        stroke.first = Some(p)
      }
      let connect = if lens { link.camera } else { link.point };
      if connect && let (Some((at, a)), Some(b)) = (previous, point) {
        if at < trail.at && sample.at > trail.at {
          // The live point can sit between two decimated times. The
          // solid and dashed strokes meet at the actual projected mark.
          if let Some(mid) = current {
            stroke.push(a, mid, false);
            stroke.push(mid, b, true);
          }
        } else {
          stroke.push(a, b, sample.at > trail.at);
        }
      }
      previous = point.map(|p| (sample.at, p));
    }
    stroke.paint(window, rect, if lens { LENS } else { PART });
    if !lens && let Some(p) = current.filter(|&p| on_screen(p)) {
      if trail.marked {
        crosshair(window, rect, p);
        continue;
      }
      let center = pos(rect, p);
      for (r, ink) in [(5., 0x0c1520f5), (3.6, 0xeef9ffff), (2.25, 0x12839aff)] {
        let area = Bounds::new(center - point(px(r), px(r)), size(px(r * 2.), px(r * 2.)));
        window.paint_quad(fill(area, rgba(ink)).corner_radii(px(r)));
      }
    }
  }
}

impl Review {
  pub(crate) fn can_show_trails(&self) -> bool {
    let m = &self.model;
    m.observing()
      && if m.source.is_some() {
        m.viewpoints() == crate::model::Viewpoints::Film || self.preview.inspected_part(m).is_some()
      } else {
        [false, true].into_iter().any(|reference| {
          m.position_at(reference, self.preview.front_slot(m))
            .is_some_and(|p| p.is_ok())
        })
      }
  }
}

impl Review {
  pub(super) fn show_paths(&self) -> bool {
    self.model.motion_trails && self.model.guides && self.can_show_trails()
  }

  pub(super) fn path_reading(&self, reference: bool, width: f32) -> Div {
    let m = &self.model;
    let display = row()
      .max_w(px(width))
      .h(px(crate::timeline::Heights::READING))
      .justify_center()
      .gap_2()
      .overflow_hidden()
      .flex_none();
    let Some(t) = self.trails.get(m, &self.preview, reference) else {
      return display.child(
        if !self.preview.image(reference).is_some_and(Result::is_ok) {
          div()
        } else if reference
          && let Some(id) = &m.source
          && let Some(other) = &m.reference
          && !crate::model::Viewpoints::of(&other.project, id)
            .modes()
            .contains(&Mode::Scene)
        {
          txt("No camera path in A", SOFT, 11.)
        } else if let Some(e) = self.trails.path_message(m, &self.preview, reference) {
          txt(e.to_owned(), AMBER, 11.)
        } else {
          txt("Reading motion…", SOFT, 11.)
        },
      );
    };
    let project = m
      .reference
      .as_ref()
      .filter(|_| reference)
      .map_or_else(|| self.preview.shown_project(m), |a| &a.project);
    let label = t
      .data
      .target
      .as_ref()
      .map(|x| crate::model::part_name(project, &t.data.source, &x.layer));
    let sample = t.exact();
    let part = sample.and_then(|v| v.point.as_ref());
    let gate = part.and_then(|p| p.gate);
    let state = if t.unmatched {
      Some("No match")
    } else if label.is_some() && !t.show_part {
      Some("Hidden")
    } else if part.is_some_and(|v| !v.active) {
      Some("Inactive")
    } else if gate.is_some_and(|uv| uv.iter().any(|p| !(0.0..=1.).contains(p))) {
      Some("Outside frame")
    } else if part.is_some() && gate.is_none() && t.data.shot.is_some() {
      Some("Behind camera")
    } else if sample.is_some_and(|s| s.timing.holding) {
      Some("Source held")
    } else if part.is_some_and(|p| p.timing.is_some_and(|v| v.holding)) {
      Some("Layer input held")
    } else {
      None
    };
    let camera = sample.and_then(|s| s.camera);
    display
      .when_some(
        label.filter(|_| width >= 173. || gate.is_none() && state.is_none()),
        |b, name| b.child(txt(name, PART, 11.).max_w(px((width - 134.).clamp(34., 165.)))),
      )
      .when_some(state, |b, value| b.child(txt(value, AMBER, 11.)))
      .when_some(gate.filter(|_| state.is_none()), |b, [x, y]| {
        let (x, y) = (x * 100., y * 100.);
        let values = if width < 92. && (x >= 99.95 || y >= 99.95) {
          mono(format!("X{x:.0}% Y{y:.0}%"), SOFT, 10.)
        } else if width < 116. {
          mono(format!("X{x:.1}% Y{y:.1}%"), SOFT, 10.)
        } else {
          mono(format!("X {x:.1}%  Y {y:.1}%"), SOFT, 11.)
        };
        b.when(width > 315., |b| b.child(txt("Frame", DIM, 11.)))
          .child(values.flex_none())
      })
      .when_some(
        camera.filter(|_| t.data.target.is_none() && !t.unmatched),
        |b, c| {
          b.when(m.reference.is_none(), |b| {
            b.child(mono(camera::zoom_label(c.zoom), LENS, 11.))
          })
          .when(t.fixed, |b| b.child(txt("Fixed position", SOFT, 11.)))
        },
      )
      .when(t.data.sparse && width > 375., |b| {
        b.child(txt("Sampled", DIM, 10.))
      })
  }

  pub(super) fn trail_legend(&self, width: f32, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let pose = self.displayed_angle();
    let pair = m.reference.is_some();
    let mark = m
      .motion_point
      .as_ref()
      .filter(|_| self.preview.inspected_part(m).is_some());
    let delta = self.trails.point_offset(m, &self.preview);
    // Reserve this space through an inactive interval so the other
    // controls stay still at the first and last frame of a layer.
    let compare = mark.is_some() && pair && m.viewpoints() == crate::model::Viewpoints::Film;
    let coordinates = mark.is_some() && width > if pair { 800. } else { 890. };
    let extra = if coordinates {
      155.
    } else if mark.is_some() {
      29.
    } else {
      0.
    } + if compare { 181. } else { 0. };
    let angles = width - extra > if pair { 468. } else { 735. };
    let room = width - extra - if angles { 356. } else { 208. };
    let depth = if !pair && m.expanded_layer.is_some() {
      let reserve = if room < 300. { 105. } else { 185. };
      self.layer_depth_label(false, (room - reserve).min(205.))
    } else {
      None
    };
    let path_width = room - depth.as_ref().map_or(0., |(_, used)| *used + 8.);
    row()
      .h(px(self.layout.heights(m).legend()))
      .px_2()
      .gap_2()
      .justify_center()
      .flex_none()
      .overflow_hidden()
      .when(pose.include_camera, |v| {
        v.child(Icon::Camera.draw(LENS, 14.))
          .when(width > 528. || (pair && !compare), |b| b.child(txt("Camera", LENS, 11.)))
      })
      .when_some(depth, |v, (label, _)| v.child(label))
      .when(!pair, |v| {
        v.child(self.path_reading(false, path_width.max(96.)))
      })
      .when_some(mark, |row, mark| {
        let [u, v] = mark.uv.map(|p| p * 100.);
        let help = format!(
          "Clear point at {u:.1}%, {v:.1}% of the layer and restore its default path    Shift-P"
        );
        row
          .child(
            self.trace_control(
              "clear-motion-point",
              div().flex_none().child(
                button(
                  cx,
                  "clear-motion-point",
                  Icon::Locate,
                  help,
                  true,
                  Action::ClearMotionPoint {},
                )
                .size(px(19.)),
              ),
            ),
          )
          .when(coordinates, |r| {
            r.child(mono(format!("UV {u:.1}% {v:.1}%"), PART, 10.5).flex_none())
          })
      })
      .when(compare, |row| {
        let value = match delta {
          Some(delta) => {
            let (xy, unit, space) = match (delta.pixels, delta.size) {
              (Some(xy), Some(size)) => (
                xy, "px", format!("{} × {} shot pixels", size.width, size.height),
              ),
              _ => (
                delta.normalized.map(|x| x * 100.), "%", "percent of frame width and height".to_owned(),
              ),
            };
            let [x, y] = xy.map(|v| if v.abs() < 0.05 { 0. } else { v });
            let label = format!("B−A  X{x:+.1} Y{y:+.1} {unit}");
            let help = format!("Point displacement in {space}, current minus reference. Positive X is right and positive Y is down.");
            self.trace_control("point-offset", div().flex_none().child(
              icons::hinted(mono(label, TEXT, 10.5), "point-offset", help.clone()).aria_label(help)
            ))
          }
          None => txt("B−A   —", DIM, 11.),
        };
        row.child(div().w(px(172.)).flex_none().flex().justify_center().child(value))
      })
      .child(rule())
      .child(txt("━━  Past", TEXT, 11.))
      .child(txt("┄┄  Ahead", SOFT, 11.))
      .when(angles, |v| {
        v.child(rule()).child(mono(
          format!(
            "{:.0}°  {:.0}°   Zoom {:.0}%",
            pose.yaw,
            pose.pitch,
            pose.zoom * 100.
          ),
          SOFT,
          11.,
        ))
      })
  }
}
#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn clip_crossing_and_reversed_trails_before_tessellation() {
    let a = ([1., 0.5], [0., 0.5]);
    assert_eq!(clip(([500., 0.5], [-900., 0.5])), Some(a));
    assert_eq!(clip(([-2., 0.5], [-3., 1.])), None);
    assert_eq!(clip(([0., f32::NAN], [1., 1.])), None);
    assert_eq!(clip(([-1., -1.], [3., 3.])), Some(([0., 0.], [1., 1.])));
  }
}
