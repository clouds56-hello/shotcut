use super::*;
use crate::{mesh::Animator, scene::Placement};
use gpu::Item;
mod animation;
mod reads;
use reads::{Read, Readers};

#[derive(Default)]
struct Feed<'a> {
  stream: Option<decode::Stream>,
  animation: Option<Animator>,
  keep_animation: bool,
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

  fn read(
    &mut self,
    mixer: &Context<'a>,
    placement: &Placement,
    local: u64,
  ) -> Result<Option<Read>, String> {
    let b = mixer.binding(placement)?;
    let at = placement.time.source_ms(local, b.duration);
    let job = match &b.media {
      Media::Video(path, offset) => {
        let ms = clock::recording_ms(*offset, *offset + b.duration, at);
        if self.stream.as_ref().is_some_and(|s| s.sampled(ms)) {
          return Ok(None);
        }
        let stream = self
          .stream
          .take()
          .unwrap_or_else(|| decode::Stream::new(mixer.hardware));
        Read::Video(stream, path.clone(), ms)
      }
      Media::Image(path) if self.frame.is_none() => Read::Photo(path.clone(), None),
      Media::Local if let Source::Frames { files, fps } = &placement.source => {
        let index = frame_index(at, *fps, files.len());
        if self.index == Some(index) {
          return Ok(None);
        }
        let path = crate::scene::assets::path(&mixer.bindings.dir, &files[index], "png")
          .map_err(|e| e.to_string())?;
        Read::Photo(path, Some(index))
      }
      _ => return Ok(None),
    };
    Ok(Some(job))
  }

  fn sample(
    &mut self,
    mixer: &Context<'a>,
    placement: &Placement,
    local: u64,
    cancel: &AtomicBool,
  ) -> Result<(), String> {
    let width = mixer.width;
    if let Some(job) = self.read(mixer, placement, local)? {
      job.run(width, cancel)?.install(self);
      return Ok(());
    }
    let b = mixer.binding(placement)?;
    let at = placement.time.source_ms(local, b.duration);
    match &b.media {
      Media::Video(..) | Media::Image(..) => {}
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
        Source::Frames { .. } => {}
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

impl<'a> Context<'a> {
  fn binding(&self, p: &Placement) -> Result<&'a Binding, String> {
    self
      .bindings
      .entries
      .get(&p.id)
      .ok_or_else(|| "Missing layer binding.".into())
  }
}

pub(in crate::render) struct Mixer<'a> {
  readers: Readers,
  next_images: Option<(u64, usize)>,
  artwork: Option<animation::Upcoming>,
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
      readers: Readers::default(),
      next_images: None,
      artwork: None,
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
    self.readers.begin(time);
    self.next_images = playback.and_then(|(end, _)| {
      let next = clock::frame_start(clock::frame_at(time) + 1);
      (slots >= 2 && next < end).then_some((next, slots / 2))
    });
    if playback.is_some() {
      // Open video cuts below. Here the existing decoders can advance on
      // independent PTS streams while V1 is being read and composited.
      for (p, local, _) in active_layers(stage, time) {
        if self.readers.len() >= slots {
          break;
        }
        if self.readers.contains(&p.id) {
          continue;
        }
        let Some(binding) = self.context.bindings.entries.get(&p.id) else {
          continue;
        };
        if !matches!(binding.media, Media::Image(_))
          && !matches!(p.source, Source::Frames { .. })
          && !self.feeds.contains_key(&p.id)
        {
          continue;
        }
        let feed = self.feeds.entry(p.id.clone()).or_default();
        if let Ok(Some(job)) = feed.read(&self.context, p, local) {
          self.readers.submit(&p.id, job, self.context.width);
        }
      }
    }
    self.incoming.retain(|_, job| job.time >= time);
    if playback.is_none() || self.artwork.as_ref().is_some_and(|a| !a.pending(time)) {
      self.artwork = None;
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
    if playback.is_some() && self.artwork.is_none() {
      self.artwork = animation::Upcoming::start(
        &self.context.bindings.dir,
        time,
        requests
          .iter()
          .map(|&(at, p, _)| (at, p))
          .filter(|(_, p)| !self.feeds.contains_key(&p.id)),
      );
    }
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

  /// Called once on the first frame of a short replay. An animation can
  /// disappear before the end. Keep its texture atlas warm for the next
  /// projection change using only room left after reserving all pictures.
  pub(in crate::render) fn retain_loop_head(&mut self, spare: usize) {
    let mut available = spare.min(32 * 1024 * 1024);
    let mut count = 0;
    let mut candidates: Vec<_> = self
      .feeds
      .iter_mut()
      .filter(|(_, feed)| feed.animation.is_some())
      .collect();
    candidates.sort_unstable_by_key(|(id, _)| *id);
    for (_, feed) in candidates {
      if let Some(animation) = &feed.animation
        && let Some(left) = available.checked_sub(animation.texture_bytes())
      {
        feed.keep_animation = true;
        available = left;
        count += 1;
        if count == 2 {
          break;
        }
      }
    }
  }

  pub(super) fn input_size(&self, id: &str) -> Option<(u32, u32)> {
    let image = self.feeds.get(id)?.image()?;
    Some((image.width, image.height))
  }

  pub(in crate::render) fn current_input(&self, id: &str) -> Option<&Frame> {
    self.feeds.get(id)?.image()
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
    self.readers.receive(time, &mut self.feeds, cancel)?;
    let camera = stage.camera_at(time);
    let active: Vec<_> = active_layers(stage, time).collect();
    // A sequence of stills can cost most of one frame just to decompress.
    // Reuse up to half the existing reader slots while Metal draws this one.
    // Ask the placement clock for the next input, including repeats and holds.
    if let Some((next, limit)) = self.next_images.take() {
      self.readers.ahead(next);
      for &(p, ..) in &active {
        if self.readers.len() >= limit {
          break;
        }
        if matches!(p.source, Source::Frames { .. })
          && let Some(local) = p.local(next)
          && p.surface.pose_at(local).opacity > 0.
          && let Some(feed) = self.feeds.get_mut(&p.id)
          && let Ok(Some(job)) = feed.read(&self.context, p, local)
        {
          self.readers.submit(&p.id, job, self.context.width);
        }
      }
    }
    let mut retirement = self.incoming.values().filter(|job| job.time == time);
    self.feeds.retain(|id, feed| {
      if active.iter().any(|(p, ..)| p.id == *id) {
        return true;
      }
      if feed.keep_animation {
        // A parked animation carries no picture, coverage or active input.
        feed.frame = None;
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
      if let Source::Animation { .. } = &p.source
        && feed.animation.is_none()
        && let Some(batch) = self.artwork.as_mut()
      {
        feed.animation = batch
          .claim(&p.id, time, self.context.width, cancel)
          .map_err(|e| format!("Layer {}: {e}", p.id))?;
      }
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
