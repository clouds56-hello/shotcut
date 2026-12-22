//! Show either the authored or proposed shot over the upright source. Clip the mask and
//! outline independently so an off-frame edge never looks like an
//! authored crop on the boundary of the input.
use super::*;

const IMAGE: Outline = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];

fn visible_gate(gate: Outline) -> Vec<Point> {
  let mut points = gate.to_vec();
  let mut out = Vec::with_capacity(8);
  for axis in [0, 1] {
    for side in [0., 1.] {
      let Some(mut prev) = points.last().copied() else {
        return points;
      };
      let inside = |p: Point| {
        if side == 0. {
          p[axis] >= 0.
        } else {
          p[axis] <= 1.
        }
      };
      for &p in &points {
        if inside(prev) != inside(p) {
          let t = (side - prev[axis]) / (p[axis] - prev[axis]);
          let mut v = prev;
          v[axis] = side;
          let j = 1 - axis;
          v[j] += (p[j] - prev[j]) * t;
          out.push(v);
        }
        if inside(p) {
          out.push(p);
        }
        prev = p;
      }
      std::mem::swap(&mut points, &mut out);
      out.clear();
    }
  }
  points
}

fn segment((mut a, mut b): (Point, Point)) -> Option<(Point, Point)> {
  for axis in [0, 1] {
    if a[axis] > b[axis] {
      std::mem::swap(&mut a, &mut b);
    }
    if b[axis] < 0. || a[axis] > 1. {
      return None;
    }
    let j = 1 - axis;
    if a[axis] < 0. {
      a[j] += (b[j] - a[j]) * (-a[axis] / (b[axis] - a[axis]));
      a[axis] = 0.;
    }
    if b[axis] > 1. {
      b[j] += (a[j] - b[j]) * ((b[axis] - 1.) / (b[axis] - a[axis]));
      b[axis] = 1.;
    }
  }
  Some((a, b))
}

/// Work in the displayed gate, including for a rolled lens. A narrow
/// source measurement stays a capped line. Only real, visible endpoints
/// get caps. Never close a missing side on the border of the picture.
fn projected_segments(corners: Outline, [w, h]: [f32; 2]) -> Vec<(Point, Point)> {
  let [a, b, c, d] = corners;
  let delta = |a: Point, b: Point| [(b[0] - a[0]) * w, (b[1] - a[1]) * h];
  let distance = |a, b| {
    let [dx, dy] = delta(a, b);
    dx.hypot(dy)
  };
  let midpoint = |a: Point, b: Point| [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
  let width = distance(a, b).max(distance(d, c));
  let height = distance(a, d).max(distance(b, c));
  if width >= 2. && height >= 2. {
    return ring(corners).filter_map(segment).collect();
  }

  let (start, end) = if height > width {
    (midpoint(a, b), midpoint(d, c))
  } else {
    (midpoint(a, d), midpoint(b, c))
  };
  let inside = |p: Point| p.iter().all(|v| (0.0..=1.).contains(v));
  let mut lines = Vec::new();
  let offset = |[x, y]: Point, dx: f32, dy: f32| [x + dx / w.max(1.), y + dy / h.max(1.)];
  let mut mark = |p: Point, dx: f32, dy: f32| {
    if inside(p) {
      lines.extend(segment((offset(p, -dx, -dy), offset(p, dx, dy))));
    }
  };
  if width.max(height) < 2. {
    let center = midpoint(start, end);
    mark(center, 5., 0.);
    mark(center, 0., 5.);
    return lines;
  }

  let Some((from, to)) = segment((start, end)) else {
    return lines;
  };
  let [dx, dy] = delta(start, end);
  let span = dx.hypot(dy);
  if span <= f32::EPSILON || !span.is_finite() {
    return lines;
  }
  for p in [start, end] {
    mark(p, 5. * dy / span, -5. * dx / span);
  }
  let pos = |t: f32| {
    [
      from[0] + (to[0] - from[0]) * t,
      from[1] + (to[1] - from[1]) * t,
    ]
  };
  let count = (distance(from, to) / 9.).ceil().clamp(1., 512.);
  for i in 0..count as usize {
    let a = i as f32 / count;
    let b = (i as f32 + 0.55) / count;
    lines.push((pos(a), pos(b)));
  }
  lines
}

fn guide_segments([l, t, r, b]: [f32; 4], size: [f32; 2]) -> Vec<(Point, Point)> {
  projected_segments([[l, t], [r, t], [r, b], [l, b]], size)
}

/// Keep the direction visible when the whole recorded mark leaves one
/// side of the image. The pointer is inset and never crosses a letterbox.
fn offscreen(corners: Outline, [w, h]: [f32; 2]) -> Vec<(Point, Point)> {
  if w < 22. || h < 22. {
    return Vec::new();
  }
  let center = corners
    .into_iter()
    .fold([0., 0.], |[x, y], [u, v]| [x + u * 0.25, y + v * 0.25]);
  let mut lines = Vec::new();
  for axis in 0..2 {
    let perp = 1 - axis;
    let dim = [w, h];
    let low = corners.iter().all(|p| p[axis] < 0.);
    if !low && !corners.iter().all(|p| p[axis] > 1.) {
      continue;
    }
    let point = |inset: f32, across: f32| {
      let mut v = center;
      let distance = inset / dim[axis];
      v[axis] = if low { distance } else { 1. - distance };
      v[perp] = (v[perp] * dim[perp]).clamp(8., dim[perp] - 8.) / dim[perp] + across / dim[perp];
      v
    };
    for shift in [-4., 4.] {
      lines.push((point(7., shift), point(3., 0.)));
    }
  }
  lines
}

pub(super) fn subject(window: &mut Window, rect: Rect, guide: &crate::preview::ProjectedGuide) {
  let [x, y] = guide.extent;
  let size = size(rect.size.width * x, rect.size.height * y);
  let gate = Rect::new(pos(rect, [(1. - x) * 0.5, (1. - y) * 0.5]), size);
  let dimensions = [f32::from(size.width), f32::from(size.height)];
  let mut lines = projected_segments(guide.corners, dimensions);
  if lines.is_empty() && guide.outside {
    lines = offscreen(guide.corners, dimensions);
  }
  let color = if guide.outside {
    0xffc268ff
  } else {
    0x63e6cbff
  };
  window.with_content_mask(Some(gpui::ContentMask { bounds: gate }), |window| {
    path(window, gate, lines.iter().copied(), 0x0a1220e0, 3.4);
    path(window, gate, lines, color, 1.55);
  });
}

pub(super) fn draw(window: &mut Window, rect: Rect, frame: &review_core::SuggestedFrame) {
  gate(window, rect, frame.corners, frame.outside);
  if let Some(rect_uv) = frame.subject {
    let target = guide_segments(
      rect_uv.map(|v| v as f32),
      [f32::from(rect.size.width), f32::from(rect.size.height)],
    );
    path(window, rect, target.iter().copied(), 0x1a1009bf, 3.2);
    path(window, rect, target, 0xffc268ff, 1.4);
  }
}

pub(super) fn gate(window: &mut Window, rect: Rect, corners: [[f64; 2]; 4], outside: bool) {
  let gate = corners.map(|p| p.map(|v| v as f32));
  if !gate.iter().flatten().all(|v| v.is_finite()) {
    return;
  }
  // GPUI fills nested contours using even-odd parity.
  let mut mask = PathBuilder::fill();
  let clipped = visible_gate(gate);
  for outline in [IMAGE.as_slice(), clipped.as_slice()] {
    if outline.len() >= 3 {
      mask.move_to(pos(rect, outline[0]));
      for &p in &outline[1..] {
        mask.line_to(pos(rect, p));
      }
      mask.close();
    }
  }
  if let Ok(p) = mask.build() {
    window.paint_path(p, rgba(0x070b138c));
  }
  let visible = || ring(gate).filter_map(segment);
  path(window, rect, visible(), 0x09141bd8, 3.75);
  path(
    window,
    rect,
    visible(),
    if outside { 0xff866fff } else { 0x5bf1d5ff },
    1.65,
  );
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn narrow_measures_keep_their_endpoints_inside_the_source() {
    let lines = guide_segments([0., 0.1, 0.001, 1.], [320., 180.]);
    assert_eq!(lines[0].0[1], 0.1);
    assert_eq!(lines[1].0[1], 1.);
    assert!(lines[0].0[0] == 0. && lines[0].1[0] > 0.001);
    assert!(
      lines[2..]
        .iter()
        .all(|(a, b)| a[0] == 0.0005 && a[0] == b[0] && a[1] < b[1])
    );
    let wide = guide_segments([0.1, 0.499, 0.75, 0.501], [320., 180.]);
    assert_eq!(wide[0].0[0], 0.1);
    assert_eq!(wide[1].0[0], 0.75);
    assert_eq!(
      guide_segments([0.5, 0.5, 0.501, 0.501], [320., 180.]).len(),
      2
    );
    assert_eq!(guide_segments([0.1, 0.2, 0.7, 0.9], [320., 180.]).len(), 4);
  }

  #[test]
  fn crop_guide_leaves_an_outside_edge_open() {
    let diamond = [[0.5, -0.25], [1.25, 0.5], [0.5, 1.25], [-0.25, 0.5]];
    let points = visible_gate(diamond);
    assert_eq!(points.len(), 8);
    assert!(points.iter().flatten().all(|v| (0.0..=1.).contains(v)));
    let lines = ring(diamond).filter_map(segment).collect::<Vec<_>>();
    assert_eq!(lines.len(), 4);
    assert!(lines.iter().all(|(a, b)| a[0] != b[0] && a[1] != b[1]));
    let enclosing = [[-5., -2.], [3., -2.], [3., 2.], [-5., 2.]];
    assert_eq!(ring(enclosing).filter_map(segment).count(), 0);
    assert_eq!(visible_gate(enclosing).len(), 4);
    assert_eq!(visible_gate(IMAGE), IMAGE);
  }
  #[test]
  fn projection_respects_rotation_clipping_and_unseen_endpoints() {
    let dim = [400., 200.];
    let quad = [[0.30, -0.3], [0.301, -0.3], [0.601, 0.6], [0.60, 0.6]];
    let lines = projected_segments(quad, dim);
    assert!(lines.len() > 3);
    // One cap centered at the bottom. All remaining pieces follow
    // the oblique source line, with no cap invented at the top.
    let (s, t) = lines[0];
    assert!(((s[0] + t[0]) * 0.5 - 0.6005).abs() < 1e-5);
    assert!(((s[1] + t[1]) * 0.5 - 0.6).abs() < 1e-5);
    // Clipping can reverse a segment. Measure the cap in display pixels.
    let x = (t[0] - s[0]) * dim[0];
    let y = (t[1] - s[1]) * dim[1];
    assert!((x.hypot(y) - 10.).abs() < 1e-4);
    assert!((x * 120. + y * 180.).abs() < 0.01);
    for &(a, b) in &lines[1..] {
      assert!(a[0] < b[0] && a[1] < b[1]);
      for p in [a, b] {
        assert!(p[1] >= 0. && p[1] <= 0.6);
        assert!((p[0] - (0.4005 + p[1] / 3.)).abs() < 1e-5);
      }
    }
    let absent = [[-0.4, 0.2], [-0.3, 0.2], [-0.3, 0.9], [-0.4, 0.9]];
    assert!(projected_segments(absent, dim).is_empty());
    let arrow = offscreen(absent, dim);
    assert_eq!(arrow.len(), 2);
    assert!(
      arrow
        .iter()
        .all(|(a, b)| b[0] > 0. && b[0] < a[0] && a[0] < 0.02)
    );
    assert!(offscreen(quad, dim).is_empty());
  }
}
