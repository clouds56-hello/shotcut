//! Brief changes in a single input. Work on premultiplied thumbnails so
//! invisible colors cannot create a signal. Keep the samples for the
//! neighboring-frame preview, never for export or color measurement.
use super::*;

pub(crate) const WIDTH: usize = 128;
pub(crate) const HEIGHT: usize = WIDTH * 9 / 16;
const RENDER_WIDTH: u32 = WIDTH as u32 * 2;
const TILE: usize = 8;
const COLUMNS: usize = WIDTH / TILE;
const TILES: usize = COLUMNS * (HEIGHT / TILE);

// A two-frame event needs the first unchanged frame on each side plus a
// second one to judge the surrounding motion at an excerpt boundary.
pub(crate) const CONTEXT: u64 = 4;

pub(crate) struct Change {
  /// Half-open indices in the input strip, not the source file.
  pub frames: Range<usize>,
  /// Approximate bounds of the returning detail, in input coordinates.
  pub region: [f32; 4],
  /// Strength of the return in the most affected tile.
  pub peak: f32,
  pub transparent: bool,
}

pub(crate) struct Report {
  pub pictures: Vec<Arc<[u8]>>,
  pub mean: Vec<f32>,
  pub changes: Vec<Change>,
}

impl Report {
  pub fn layer(input: LayerInput, frames: Range<u64>, stop: &AtomicBool) -> Result<Self, String> {
    let pictures = input.inspect(frames, RENDER_WIDTH, stop, thumbnail)?;
    Self::measure(pictures, stop)
  }

  pub fn primary(mut plan: Plan, frames: Range<u64>, stop: &AtomicBool) -> Result<Self, String> {
    // The left V1 monitor keeps shot looks, retiming and transitions.
    // It has neither the outer composition nor its final output look.
    plan.recipe.scene = None;
    plan.recipe.look = Default::default();
    let mut renderer = Renderer::preview(&plan, RENDER_WIDTH)?;
    let mut pictures = Vec::new();
    for n in frames {
      let frame = renderer.sample(clock::frame_start(n), View::Program, stop)?;
      pictures.push(thumbnail(&frame));
    }
    Self::measure(pictures, stop)
  }

  fn measure(pictures: Vec<Arc<[u8]>>, stop: &AtomicBool) -> Result<Self, String> {
    let mut edges = Vec::with_capacity(pictures.len());
    for pair in pictures.windows(2) {
      check(stop)?;
      edges.push(Difference::between(&pair[0], &pair[1]));
    }
    // Each value describes the arrival of this frame. The first sample
    // has no predecessor inside the checked range.
    let mean = (!pictures.is_empty())
      .then_some(0.)
      .into_iter()
      .chain(edges.iter().map(|d| d.mean))
      .collect();
    // Exact one- and two-frame holes matter even during a fast move, where
    // the pictures just before and just after a hole can be quite different.
    let empty: Vec<_> = pictures
      .iter()
      .map(|p| p.iter().skip(3).step_by(4).all(|&a| a == 0))
      .collect();
    let mut changes: Vec<Change> = Vec::new();
    for start in 1..edges.len() {
      check(stop)?;
      let entry = &edges[start - 1];
      if empty[start - 1] || changes.last().is_some_and(|c| c.frames.end > start) {
        continue;
      }
      if empty[start] {
        let end = start + 1 + usize::from(empty[start + 1]);
        if end < empty.len() && !empty[end] {
          let peak = entry
            .tiles
            .iter()
            .chain(&edges[end - 1].tiles)
            .copied()
            .fold(0., f32::max);
          changes.push(Change {
            frames: start..end,
            region: [0., 0., 1., 1.],
            peak,
            transparent: true,
          });
        }
        continue;
      }
      if !entry.noticeable() {
        continue;
      }
      for end in start + 1..=(start + 2).min(edges.len()) {
        if empty[end] {
          break;
        }
        let exit = &edges[end - 1];
        if !exit.noticeable() {
          continue;
        }
        let outside = Difference::between(&pictures[start - 1], &pictures[end]);
        if let Some(change) = candidate(start..end, &edges, outside) {
          changes.push(change);
          break;
        }
      }
    }
    Ok(Self {
      pictures,
      mean,
      changes,
    })
  }
}

fn thumbnail(frame: &Frame) -> Arc<[u8]> {
  debug_assert_eq!(
    (frame.width, frame.height),
    (RENDER_WIDTH, HEIGHT as u32 * 2)
  );
  let mut result = Vec::with_capacity(WIDTH * HEIGHT * 4);
  for lines in frame.bgra.as_chunks::<{ WIDTH * 16 }>().0 {
    let (top, bottom) = lines.split_at(WIDTH * 8);
    for (a, b) in top.as_chunks::<8>().0.iter().zip(bottom.as_chunks::<8>().0) {
      for i in 0..4 {
        let total = a[i] as u16 + b[i] as u16 + a[i + 4] as u16 + b[i + 4] as u16;
        // Box filtering must not convert a single faint pixel into a hole.
        let sample = ((total + 2) / 4) as u8;
        result.push(sample.max(u8::from(i == 3 && total != 0)));
      }
    }
  }
  result.into()
}

struct Difference {
  mean: f32,
  tiles: [f32; TILES],
}

const GLOBAL: f32 = 7.;
const LOCAL: f32 = 40.;

impl Difference {
  fn between(left: &Arc<[u8]>, right: &Arc<[u8]>) -> Self {
    let mut tiles = [0u32; TILES];
    if !Arc::ptr_eq(left, right) {
      let a = left.as_chunks::<4>().0;
      let b = right.as_chunks::<4>().0;
      for (i, (p, q)) in a.iter().zip(b).enumerate() {
        let rgb = u32::from(p[0].abs_diff(q[0]))
          + u32::from(p[1].abs_diff(q[1]))
          + u32::from(p[2].abs_diff(q[2]));
        let alpha = 3 * u32::from(p[3].abs_diff(q[3]));
        let index = (i / (WIDTH * TILE)) * COLUMNS + (i % WIDTH) / TILE;
        tiles[index] += rgb.max(alpha);
      }
    }
    Self {
      mean: tiles.iter().sum::<u32>() as f32 / (WIDTH * HEIGHT * 3) as f32,
      tiles: tiles.map(|v| v as f32 / (TILE * TILE * 3) as f32),
    }
  }

  fn noticeable(&self) -> bool {
    self.mean >= GLOBAL || self.tiles.iter().any(|v| *v >= LOCAL)
  }
}

fn candidate(frames: Range<usize>, edges: &[Difference], outside: Difference) -> Option<Change> {
  let first = frames.start - 1;
  let last = frames.end - 1;
  let distance = |tile: Option<usize>, diff: &Difference| tile.map_or(diff.mean, |i| diff.tiles[i]);
  let strength = |tile: Option<usize>| {
    let at = |index: usize| distance(tile, &edges[index]);
    let jump = at(first).min(at(last));
    // The picture has to come back close to where it started. Reject
    // monotone ramps, two unrelated cuts and details moving at a steady rate.
    if distance(tile, &outside) > 0.40 * jump
      || first > 0 && at(first - 1) > 0.45 * jump
      || last + 1 < edges.len() && at(last + 1) > 0.45 * jump
      || last > first + 1 && at(first + 1) > 0.55 * jump
    {
      return 0.;
    }
    jump
  };
  // A moving edge can cross a single tile in one frame. A fast pan
  // or push-in also changes much of the surrounding image. Require
  // either a quiet neighborhood or an unusually strong return there.
  let motion = first
    .checked_sub(1)
    .and_then(|i| edges.get(i))
    .into_iter()
    .chain(edges.get(last + 1))
    .map(|d| d.mean)
    .fold(0., f32::max);
  let impulse = edges[first].mean.min(edges[last].mean);
  if motion > 2.5 && impulse < motion * 1.6 || outside.mean > (impulse * 0.7).max(3.) {
    return None;
  }
  let global = strength(None) >= GLOBAL;
  let strengths = std::array::from_fn::<_, TILES, _>(|i| strength(Some(i)));
  let peak = strengths.iter().copied().fold(0., f32::max);
  if !global && peak < LOCAL {
    return None;
  }
  let mut bounds = [WIDTH, HEIGHT, 0, 0];
  let threshold = if global { GLOBAL * 0.5 } else { LOCAL }
    .min(peak)
    .max(peak * 0.5);
  for (i, &value) in strengths.iter().enumerate() {
    if value < threshold {
      continue;
    }
    let x = i % COLUMNS * TILE;
    let y = i / COLUMNS * TILE;
    bounds[0] = bounds[0].min(x);
    bounds[1] = bounds[1].min(y);
    bounds[2] = bounds[2].max(x + TILE);
    bounds[3] = bounds[3].max(y + TILE);
  }
  let region = [
    bounds[0] as f32 / WIDTH as f32,
    bounds[1] as f32 / HEIGHT as f32,
    bounds[2] as f32 / WIDTH as f32,
    bounds[3] as f32 / HEIGHT as f32,
  ];
  Some(Change {
    frames,
    region,
    peak,
    transparent: false,
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  fn solid(pixel: [u8; 4]) -> Arc<[u8]> {
    pixel.repeat(WIDTH * HEIGHT).into()
  }

  fn scan(pictures: Vec<Arc<[u8]>>) -> Report {
    Report::measure(pictures, &AtomicBool::new(false)).unwrap()
  }

  #[test]
  fn catches_brief_changes_of_color_or_alpha_between_identical_frames() {
    let gray = solid([10, 10, 10, 255]);
    let red = solid([10, 10, 160, 255]);
    let translucent = solid([10, 10, 10, 100]);
    let report = scan(vec![
      gray.clone(),
      red,
      gray.clone(),
      gray.clone(),
      translucent.clone(),
      translucent,
      gray,
    ]);
    assert_eq!(report.mean, [0., 50., 50., 0., 155., 0., 155.]);
    assert_eq!(report.changes.len(), 2);
    assert_eq!(report.changes[0].frames, 1..2);
    assert_eq!(report.changes[0].peak, 50.);
    assert_eq!(report.changes[0].region, [0., 0., 1., 1.]);
    assert_eq!(report.changes[1].frames, 4..6);
  }

  #[test]
  fn locates_small_returning_details_in_premultiplied_color() {
    let original = solid([0, 0, 0, 255]);
    let mut detail = original.clone();
    let patch = Arc::make_mut(&mut detail);
    for y in HEIGHT - TILE..HEIGHT {
      for x in 2 * TILE..3 * TILE {
        patch[(y * WIDTH + x) * 4 + 1] = 180;
      }
    }
    let report = scan(vec![original.clone(), detail, original]);
    assert!(report.mean[1] < 1.);
    assert_eq!(report.changes.len(), 1);
    assert_eq!(report.changes[0].peak, 60.);
    assert_eq!(report.changes[0].region, [0.125, 8. / 9., 0.1875, 1.]);
  }

  #[test]
  fn does_not_report_ramps_cuts_fast_repeated_motion_or_missing_neighbors() {
    for values in [
      vec![],
      vec![0],
      vec![0, 200],
      vec![20, 20, 220, 220, 220, 20, 20],
      vec![0, 50, 100, 125, 155, 190, 220, 255],
      vec![120, 100, 120, 100, 120, 100, 120, 100],
      vec![90, 90, 94, 90, 90],
      vec![0, 180, 90, 60, 60],
    ] {
      let data = values.into_iter().map(|n| solid([n, n, n, 255])).collect();
      assert!(scan(data).changes.is_empty());
    }
    let moving = (0..12)
      .map(|i| {
        let mut frame = solid([0, 0, 0, 255]);
        for row in Arc::make_mut(&mut frame).as_chunks_mut::<{ WIDTH * 4 }>().0 {
          let x = i * 3;
          row[x * 4..(x + 12) * 4].fill(255);
        }
        frame
      })
      .collect();
    assert!(scan(moving).changes.is_empty());
  }

  #[test]
  fn blank_frames_stay_visible_during_motion_but_fades_and_long_gaps_belong_to_alpha() {
    let empty = solid([0, 0, 0, 0]);
    let dark = solid([10, 10, 10, 255]);
    let bright = solid([250, 250, 250, 255]);
    let a = scan(vec![
      empty.clone(),
      dark.clone(),
      bright.clone(),
      empty.clone(),
      dark.clone(),
      empty.clone(),
      empty.clone(),
      bright.clone(),
      empty.clone(),
      empty.clone(),
      empty.clone(),
      dark,
      bright,
      empty,
    ]);
    assert_eq!(a.changes.len(), 2);
    assert!(a.changes.iter().all(|c| c.transparent));
    assert_eq!(a.changes[0].frames, 3..4);
    assert_eq!(a.changes[1].frames, 5..7);
  }

  #[test]
  fn a_fast_pass_across_one_tile_is_not_a_return_of_the_surrounding_picture() {
    let pictures = (0..12)
      .map(|i| {
        let mut frame = solid([0, 0, 0, 255]);
        for row in Arc::make_mut(&mut frame).as_chunks_mut::<{ WIDTH * 4 }>().0 {
          let x = i * TILE;
          row[x * 4..(x + TILE) * 4].fill(255);
        }
        frame
      })
      .collect();
    let report = scan(pictures);
    assert!(report.mean[1] > 20.);
    assert!(report.changes.is_empty());
  }

  #[test]
  fn averages_a_two_by_two_area_and_releases_work_on_cancellation() {
    let width = RENDER_WIDTH as usize;
    let mut bgra = vec![0; width * width * 9 / 16 * 4];
    bgra[4..8].copy_from_slice(&[12, 24, 78, 132]);
    bgra[width * 4..width * 4 + 4].copy_from_slice(&[24, 36, 2, 124]);
    let frame = Frame {
      width: RENDER_WIDTH,
      height: RENDER_WIDTH * 9 / 16,
      bgra,
    };
    let reduced = thumbnail(&frame);
    assert_eq!(reduced.len(), WIDTH * HEIGHT * 4);
    assert_eq!(&reduced[..4], &[9, 15, 20, 64]);
    assert!(reduced[4..].iter().all(|&c| c == 0));
    let mut faint = frame;
    faint.bgra.fill(0);
    faint.bgra[7] = 1;
    assert_eq!(thumbnail(&faint)[3], 1);
    assert!(Report::measure(vec![reduced; 3], &AtomicBool::new(true)).is_err());
  }
}
