use super::{Detection, FOV, Observation, PITCH, SIZE, delta, detect, framing, travel};
use crate::{MediaRoot, Video};
use anyhow::{Context, Result, ensure};
use review_core::{
  Camera, Horizon, Id, MediaKind, Object, Panorama, PanoramaTracking, Picture, Project, Projection,
  Span, Stitch, Time,
};
use review_render::{Input, Renderer};

fn detect_views(
  renderer: &mut Renderer,
  picture: &mut Picture,
  input: &Input,
  heading: f64,
  guide: Option<travel::Motion>,
) -> Result<Vec<Detection>> {
  // Keep all four views. The high-resolution crops follow the sector
  // containing the run, including when it is behind the mount.
  let sector = guide.map_or(0., |v| (delta(heading, v.heading) / 90.).round() * 90.);
  let mut candidates = vec![];
  for yaw in [0., 90., -90., 180.] {
    picture.camera.yaw = yaw;
    let rendered = renderer.render(picture, SIZE, &mut |_, _| Ok(input.clone()))?;
    candidates.extend(detect(
      &renderer.capture(&rendered)?,
      heading + yaw,
      super::Scan::Sector {
        detailed: delta(yaw, sector).abs() < 1.,
      },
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
  Ok(people)
}

/// Analyze without changing the project. Only angles, local subject numbers
/// and framing are saved. Detection pixels and color samples stay ephemeral.
pub fn analyze_panorama(
  root: &MediaRoot,
  project: &Project,
  id: &Id,
  span: Option<Span>,
  reuse_people: bool,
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
  let previous_pass = if reuse_people {
    let pass = input
      .media
      .panorama_tracking()
      .context("analyze people before requesting reuse")?;
    ensure!(
      span.is_none_or(|s| s == pass.span),
      "reusing people requires the original tracking interval"
    );
    Some(pass)
  } else {
    None
  };
  let bounds = previous_pass.map(|p| p.span).or(span).unwrap_or(Span {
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
      // Detector coordinates are inverted with a pinhole model.
      correction: Some(review_core::PanoramaCorrection::Perspective),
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
  let step =
    frame_duration.times((1. / (5. * frame_duration.as_seconds())).round().max(1.) as u64)?;
  let pair_step =
    frame_duration.times((1. / (30. * frame_duration.as_seconds())).round().max(1.) as u64)?;
  if let Some(pass) = previous_pass {
    let mut expected = bounds.start;
    for f in pass.frames.iter() {
      ensure!(
        f.at == expected,
        "reusing people requires the original sample grid"
      );
      expected = expected.plus(step)?;
    }
    ensure!(expected >= end, "incomplete tracking interval");
  }

  let mut samples = Vec::new();
  let mut motion = Vec::new();
  let mut previous = None;
  let mut t = bounds.start;
  let readout = input.media.panorama_readout();
  while t < end {
    let eye = video.frame_with_readout(renderer.gpu(), t, readout, &mut None)?;
    let next = t.plus(pair_step)?;
    let guide = if water.is_none() && pair_step < step && next < end {
      let second = video.frame_with_readout(renderer.gpu(), next, readout, &mut None)?;
      travel::observe(&mut renderer, &picture, &eye, &second)?
    } else {
      None
    };
    motion.push(guide);
    if previous_pass.is_none() {
      let raw = eye.level_bearing()?.to_degrees();
      let reference = previous.unwrap_or(0.);
      let heading = reference + delta(reference, raw);
      previous = Some(heading);
      let people = detect_views(&mut renderer, &mut picture, &eye, heading, guide)?;
      samples.push(Observation {
        at: t,
        heading,
        people,
      });
    }
    t = t.plus(step)?;
  }
  let frames = previous_pass.map_or_else(
    || framing::people(&samples, step.as_seconds()),
    |p| p.frames.to_vec(),
  );
  Ok(framing::direct(
    bounds,
    frames,
    step.as_seconds(),
    &motion,
    previous_pass,
  ))
}
