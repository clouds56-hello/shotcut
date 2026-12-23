//! On-demand person observations on the source clock. The analysis camera
//! looks down the run, independently of any previous tracking or shot edit.
use crate::{MediaRoot, Video, native::failure};
use anyhow::{Result, ensure};
use review_core::{
  Camera, Horizon, Id, MediaKind, Object, Panorama, PanoramaTracking, Project, Projection, Size,
  Span, Stitch, Time,
};
use review_render::{Pixels, Renderer};
mod associate;
mod framing;
#[cfg(test)]
mod tests;

fn delta(from: f64, to: f64) -> f64 {
  (to - from + 180.).rem_euclid(360.) - 180.
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
struct Body {
  x: f32,
  y: f32,
  width: f32,
  height: f32,
  score: f32,
}
unsafe extern "C" {
  fn rv_detect_people(
    bytes: *const u8,
    width: i32,
    height: i32,
    forward: i32,
    out: *mut Body,
    capacity: i32,
    error: *mut u8,
  ) -> i32;
}

#[derive(Clone, Copy, Debug)]
struct Detection {
  pub yaw: f64,
  pub pitch: f64,
  pub width: f64,
  pub height: f64,
  pub score: f64,
  pub color: [u8; 3],
}
#[derive(Debug)]
struct Observation {
  pub at: Time,
  pub heading: f64,
  pub people: Vec<Detection>,
}

const SIZE: Size = Size {
  width: 1152,
  height: 648,
};
const PITCH: f64 = -13.;
const FOV: f64 = 105.;

fn ray(x: f64, y: f64) -> [f64; 2] {
  let f = 2. * (FOV.to_radians() / 2.).tan();
  let right = (x - 0.5) * f;
  let down = (y - 0.5) * f * SIZE.height as f64 / SIZE.width as f64;
  let (s, c) = PITCH.to_radians().sin_cos();
  let forward = c + s * down;
  [
    right.atan2(forward).to_degrees(),
    (s - c * down).atan2(right.hypot(forward)).to_degrees(),
  ]
}

fn garment(pixels: &Pixels, b: Body) -> [u8; 3] {
  let mut samples = vec![];
  for i in -3..=3 {
    for j in -4..=1 {
      let x = ((b.x + b.width * i as f32 / 13.) * pixels.size.width as f32) as u32;
      let y = ((b.y + b.height * j as f32 / 18.) * pixels.size.height as f32) as u32;
      let p = pixels.pixel(x.min(pixels.size.width - 1), y.min(pixels.size.height - 1));
      samples.push([p[0], p[1], p[2]]);
    }
  }
  std::array::from_fn(|i| {
    samples.sort_unstable_by_key(|p| p[i]);
    samples[samples.len() / 2][i]
  })
}

fn detect(pixels: &Pixels, heading: f64, forward: bool) -> Result<Vec<Detection>> {
  let mut bodies = [Body::default(); 64];
  let mut error = [0; 512];
  ensure!(
    pixels.size == SIZE && pixels.rgba.len() == (SIZE.width * SIZE.height * 4) as usize,
    "invalid tracking image"
  );
  // SAFETY: The pixel buffer covers the specified gate. The output and
  // message have fixed capacities and live for the synchronous call.
  let n = unsafe {
    rv_detect_people(
      pixels.rgba.as_ptr(),
      SIZE.width as i32,
      SIZE.height as i32,
      i32::from(forward),
      bodies.as_mut_ptr(),
      bodies.len() as i32,
      error.as_mut_ptr(),
    )
  };
  if n < 0 {
    return Err(failure(&error));
  }
  let bounds = &mut bodies[..n as usize];
  bounds.sort_by(|a, b| b.score.total_cmp(&a.score));
  let mut out = Vec::<Detection>::new();
  for b in bounds {
    let (x, y, w, h) = (b.x as f64, b.y as f64, b.width as f64, b.height as f64);
    if !(0.0..=1.).contains(&x)
      || !(0.0..=1.).contains(&y)
      || !(0.01..=1.).contains(&h)
      || !(0.001..=1.).contains(&w)
      || !b.score.is_finite()
    {
      continue;
    }
    let [offset, pitch] = ray(x, y);
    let yaw = heading + offset;
    let width = ray(x + 0.5 * w, y)[0] - ray(x - 0.5 * w, y)[0];
    let height = ray(x, y - 0.5 * h)[1] - ray(x, y + 0.5 * h)[1];
    if out.iter().any(|d| {
      (d.yaw - yaw).abs() < (d.width + width) * 0.33
        && (d.pitch - pitch).abs() < (d.height + height) * 0.28
    }) {
      continue;
    }
    out.push(Detection {
      yaw,
      pitch,
      width,
      height,
      score: b.score as f64,
      color: garment(pixels, *b),
    });
  }
  Ok(out)
}

/// Analyze without changing the project. Only angles, local subject numbers
/// and framing are saved. Detection pixels and color samples stay ephemeral.
pub fn analyze_panorama(
  root: &MediaRoot,
  project: &Project,
  id: &Id,
  span: Option<Span>,
) -> Result<PanoramaTracking> {
  let Object::Media(input) = &project.get(id)?.object else {
    anyhow::bail!("choose a panorama recording")
  };
  let MediaKind::Panorama {
    duration,
    frame_duration,
    water,
    ..
  } = input.media
  else {
    anyhow::bail!("choose a panorama recording")
  };
  let bounds = span.unwrap_or(Span {
    start: Time::ZERO,
    duration,
  });
  let end = bounds.end()?;
  ensure!(
    bounds.duration > Time::ZERO && end <= duration,
    "tracking interval outside recording"
  );
  let root = root.select(input.folder.as_ref());
  root.verify(input, &input.path, false)?;
  let mut video = Video::open(&root.resolve(&input.path)?)?;
  ensure!(
    video.kind()?.same_panorama_format(&input.media),
    "panorama description changed, inspect the source again"
  );
  let mut renderer = Renderer::new()?;
  let mut picture = project.source_picture(id, bounds.start)?;
  picture.size = SIZE;
  picture.camera = Camera {
    projection: Projection::Panorama(Panorama {
      horizontal_fov: FOV,
      horizon: Horizon::Level,
      stitch: if water.is_some() {
        Stitch::Water
      } else {
        Stitch::Air
      },
      ..Default::default()
    }),
    pitch: PITCH,
    ..Default::default()
  };
  let mut samples = vec![];
  let mut previous = None;
  let step =
    frame_duration.times((1. / (5. * frame_duration.as_seconds())).round().max(1.) as u64)?;
  let mut t = bounds.start;
  while t < end {
    let input =
      video.frame_with_readout(renderer.gpu(), t, input.media.panorama_readout(), &mut None)?;
    let raw = input.level_bearing()?.to_degrees();
    let reference = previous.unwrap_or(0.);
    let heading = reference + delta(reference, raw);
    previous = Some(heading);
    // Reuse the two decoded fisheyes. Slight overlaps avoid cutting a
    // person in half as the pole turns through the edge of a view.
    let mut candidates = vec![];
    for yaw in [0., 90., -90., 180.] {
      picture.camera.yaw = yaw;
      let rendered = renderer.render(&picture, SIZE, &mut |_, _| Ok(input.clone()))?;
      candidates.extend(detect(
        &renderer.capture(&rendered)?,
        heading + yaw,
        yaw == 0.,
      )?);
    }
    candidates.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut people = Vec::<Detection>::new();
    for d in candidates {
      if people.iter().any(|p| {
        delta(d.yaw, p.yaw).abs() < (p.width + d.width) * 0.35
          && (p.pitch - d.pitch).abs() < (p.height + d.height) * 0.3
      }) {
        continue;
      }
      people.push(d);
      if people.len() == 24 {
        break;
      }
    }
    samples.push(Observation {
      at: t,
      heading,
      people,
    });
    t = t.plus(step)?;
  }
  Ok(framing::solve(bounds, &samples, step.as_seconds()))
}
