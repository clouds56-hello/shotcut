//! Show the proposed shot over the upright source. Clip the mask and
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

/// Below one display stroke a rectangle would read as a solid line
/// through the subject. Preserve its extent with two caps and a light
/// dashed span. Do not infer width or height for the missing dimension.
fn guide_segments([l, t, r, b]: [f32; 4], [w, h]: [f32; 2]) -> Vec<(Point, Point)> {
  let width = (r - l) * w;
  let height = (b - t) * h;
  if width >= 2. && height >= 2. {
    return ring([[l, t], [r, t], [r, b], [l, b]]).collect();
  }
  let x = (l + r) * 0.5;
  let y = (t + b) * 0.5;
  let dx = 5. / w.max(1.);
  let dy = 5. / h.max(1.);
  let horizontal = |at| ([x - dx, at], [x + dx, at]);
  let vertical = |at| ([at, y - dy], [at, y + dy]);
  let mut lines = Vec::new();
  let mut line = |pair| lines.extend(segment(pair));
  if width < 2. && height < 2. {
    line(horizontal(y));
    line(vertical(x));
    return lines;
  }
  let tall = height > width;
  let (start, end) = if tall { (t, b) } else { (l, r) };
  for at in [start, end] {
    line(if tall { horizontal(at) } else { vertical(at) });
  }
  let pos = |f: f32| {
    let at = start + f * (end - start);
    if tall { [x, at] } else { [at, y] }
  };
  let count = (width.max(height) / 9.).ceil().clamp(1., 512.) as usize;
  for i in 0..count {
    let a = i as f32 / count as f32;
    let b = (i as f32 + 0.55) / count as f32;
    line((pos(a), pos(b)));
  }
  lines
}

pub(super) fn draw(window: &mut Window, rect: Rect, frame: &review_core::SuggestedFrame) {
  let point = |p: [f64; 2]| p.map(|v| v as f32);
  let gate = frame.corners.map(point);
  let target = frame.subject.map(|rect_uv| {
    guide_segments(
      rect_uv.map(|v| v as f32),
      [f32::from(rect.size.width), f32::from(rect.size.height)],
    )
  });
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
    if frame.outside {
      0xff866fff
    } else {
      0x5bf1d5ff
    },
    1.65,
  );
  if let Some(target) = target {
    path(window, rect, target.iter().copied(), 0x1a1009bf, 3.2);
    path(window, rect, target, 0xffc268ff, 1.4);
  }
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
}
