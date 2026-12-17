use super::*;
use crate::{mesh::Animator, scene::Placement};
use gpu::Item;

#[derive(Default)]
struct Feed<'a> {
  stream: Option<decode::Stream>,
  animation: Option<Animator>,
  child: Option<Box<Renderer<'a>>>,
  frame: Option<Frame>,
  index: Option<usize>,
}

fn photo(path: &Path, width: u32) -> Result<Frame, String> {
  if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
    return Err("Missing or invalid scene artwork.".into());
  }
  let f = crate::media::photo(path, (width * 2).min(4096))
    .ok_or("Cannot decode scene artwork.")?
    .into_buffer();
  Ok(Frame {
    width: f.width(),
    height: f.height(),
    bgra: f.into_raw(),
  })
}

impl<'a> Feed<'a> {
  fn image(&self) -> Option<&Frame> {
    self
      .frame
      .as_ref()
      .or_else(|| self.stream.as_ref()?.frame())
  }

  fn sample(
    &mut self,
    mixer: &Context<'a>,
    placement: &Placement,
    local: u64,
    cancel: &AtomicBool,
  ) -> Result<(), String> {
    let b = mixer
      .bindings
      .entries
      .get(&placement.id)
      .ok_or("Missing layer binding.")?;
    let at = placement.time.source_ms(local, b.duration);
    let width = mixer.width;
    match &b.media {
      Media::Video(path, offset) => {
        let stream = self
          .stream
          .get_or_insert_with(|| decode::Stream::new(mixer.hardware));
        stream.sample(
          path,
          crate::render::clock::recording_ms(*offset, *offset + b.duration, at),
          width,
          cancel,
        )?;
      }
      Media::Image(path) => {
        if self.frame.is_none() {
          self.frame = Some(photo(path, width)?)
        }
      }
      Media::Child(plan) => {
        if self.child.is_none() {
          self.child = Some(Box::new(
            Renderer::new(plan, width, mixer.hardware)?.with_alpha(),
          ));
        }
        self.frame = Some(
          self
            .child
            .as_mut()
            .unwrap()
            .sample(at as u64, View::Program, cancel)?,
        );
      }
      Media::Local => match &placement.source {
        Source::Animation { animation } => {
          if self.animation.is_none() {
            self.animation = Some(
              Animator::new(&mixer.bindings.dir, animation, width).map_err(|e| e.to_string())?,
            );
          }
          self.frame = Some(
            self
              .animation
              .as_mut()
              .unwrap()
              .render(at)
              .map_err(|e| e.to_string())?,
          );
        }
        Source::Frames { files, fps } => {
          let index = (crate::render::clock::frame_at_rate(at as u64, u64::from(*fps)) as usize)
            .min(files.len() - 1);
          if self.index != Some(index) {
            let path = crate::scene::assets::path(&mixer.bindings.dir, &files[index], "png")
              .map_err(|e| e.to_string())?;
            self.frame = Some(photo(&path, width)?);
            self.index = Some(index);
          }
        }
        Source::Text { .. } => {
          if self.frame.is_none() {
            self.frame = Some(gpu::title(&placement.source, width)?)
          }
        }
        Source::Solid { .. } | Source::Light { .. } => {}
        _ => return Err("Unresolved scene input.".into()),
      },
    }
    Ok(())
  }
}

struct Context<'a> {
  bindings: &'a Bindings,
  width: u32,
  hardware: bool,
}

pub(in crate::render) struct Mixer<'a> {
  gpu: gpu::Mixer,
  context: Context<'a>,
  feeds: HashMap<String, Feed<'a>>,
  incoming: HashMap<String, decode::WarmStream>,
}

impl<'a> Mixer<'a> {
  pub fn new(
    bindings: &'a Bindings,
    width: u32,
    height: u32,
    hardware: bool,
  ) -> Result<Self, String> {
    Ok(Self {
      gpu: gpu::Mixer::new(width, height)?,
      context: Context {
        bindings,
        width,
        hardware,
      },
      feeds: HashMap::new(),
      incoming: HashMap::new(),
    })
  }

  // Start cold video inputs together, while V1 is reading. In forward
  // playback, fill spare slots with the nearest incoming cut on each row.
  pub fn prepare(&mut self, stage: &Stage, time: u64, playback: Option<(u64, &Arc<Preloads>)>) {
    // Bound speculative decoders even when dozens of tracks cut together.
    let slots = match self.context.width {
      ..=960 => 4,
      961..=1440 => 2,
      _ => 1,
    };
    self.incoming.retain(|_, job| job.time >= time);
    if self.incoming.len() >= slots {
      return;
    }
    let mut requests = Vec::new();
    for track in stage.tracks.iter().filter(|t| !t.hidden) {
      if let Some(p) = track.at(time)
        && !self.feeds.contains_key(&p.id)
      {
        requests.push((time, p, None));
      }
      if let Some((end, stats)) = playback {
        let i = track.placements.partition_point(|p| p.start_ms <= time);
        if let Some(p) = track.placements.get(i)
          && p.start_ms - time <= 1250
        {
          let at = clock::frame_start(clock::frame_at(p.start_ms - 1) + 1);
          if at < end.min(p.end_ms) {
            requests.push((at, p, Some(stats)));
          }
        }
      }
    }
    requests.sort_by_key(|(at, _, _)| *at);
    for (at, p, stats) in requests {
      if self.incoming.len() >= slots {
        break;
      }
      if self.incoming.contains_key(&p.id) || p.surface.hidden {
        continue;
      }
      let Some(Binding {
        duration,
        media: Media::Video(path, offset),
      }) = self.context.bindings.entries.get(&p.id)
      else {
        continue;
      };
      let local = at - p.start_ms;
      if p.surface.pose_at(local).opacity <= 0. {
        continue;
      }
      let source = clock::recording_ms(
        *offset,
        *offset + duration,
        p.time.source_ms(local, *duration),
      );
      if let Some(job) = decode::WarmStream::start(
        path,
        at,
        source,
        self.context.width,
        self.context.hardware,
        stats,
      ) {
        self.incoming.insert(p.id.clone(), job);
      }
    }
  }

  pub(super) fn input_size(&self, id: &str) -> Option<(u32, u32)> {
    let image = self.feeds.get(id)?.image()?;
    Some((image.width, image.height))
  }

  pub fn coverage(&self) -> Coverage {
    let mut coverage = Coverage::default();
    for (id, feed) in &self.feeds {
      if let Some(frame) = feed.image() {
        coverage.record(id, frame);
      }
    }
    coverage
  }

  pub fn draw(
    &mut self,
    stage: &Stage,
    time: u64,
    primary: Option<&Frame>,
    transparent: bool,
    cancel: &AtomicBool,
  ) -> Result<Frame, String> {
    let camera = stage.camera_at(time);
    let active: Vec<_> = stage
      .tracks
      .iter()
      .filter(|t| !t.hidden)
      .filter_map(|track| {
        let p = track.at(time)?;
        let local = p.local(time)?;
        let pose = p.surface.pose_at(local);
        (!p.surface.hidden && pose.opacity > 0.).then_some((p, local, pose))
      })
      .collect();
    let mut retirement = self.incoming.values().filter(|job| job.time == time);
    self.feeds.retain(|id, feed| {
      if active.iter().any(|(p, ..)| p.id == *id) {
        return true;
      }
      if let Some(stream) = feed.stream.take()
        && let Some(job) = retirement.next()
      {
        job.retire(stream);
      }
      false
    });
    for &(p, local, _) in &active {
      check(cancel)?;
      let feed = self.feeds.entry(p.id.clone()).or_default();
      if let Some(job) = self.incoming.remove(&p.id)
        && job.time == time
      {
        feed.stream = job.receive(cancel)?;
      }
      feed
        .sample(&self.context, p, local, cancel)
        .map_err(|e| format!("Layer {}: {e}", p.id))?;
    }
    let mut items = vec![];
    if let Some(frame) = primary {
      items.push(Item {
        surface: &stage.primary,
        pose: stage.primary.pose_at(time),
        frame: Some(frame),
        source: None,
      });
    }
    for (p, _, pose) in active {
      items.push(Item {
        surface: &p.surface,
        pose,
        frame: self.feeds[&p.id].image(),
        source: Some(&p.source),
      });
    }
    let depth = |item: &Item<'_>| {
      item
        .surface
        .sort_depth(&item.pose, camera, item.source.is_none())
    };
    items.sort_by(|a, b| depth(b).total_cmp(&depth(a)));
    self.gpu.draw(camera, &items, transparent)
  }
}
