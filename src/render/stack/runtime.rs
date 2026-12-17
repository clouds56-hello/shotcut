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
        let end = (*offset + b.duration) as f64;
        stream.sample(
          path,
          (*offset as f64 + at).min(end.next_down()),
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
          let mut child = Renderer::new(plan, width, mixer.hardware)?;
          child.nested = true;
          self.child = Some(Box::new(child));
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
}

impl<'a> Mixer<'a> {
  pub fn new(plan: &'a Plan, width: u32, height: u32, hardware: bool) -> Result<Self, String> {
    Ok(Self {
      gpu: gpu::Mixer::new(width, height)?,
      context: Context {
        bindings: &plan.stack,
        width,
        hardware,
      },
      feeds: HashMap::new(),
    })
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
    self
      .feeds
      .retain(|id, _| active.iter().any(|(p, ..)| p.id == *id));
    for &(p, local, _) in &active {
      check(cancel)?;
      self
        .feeds
        .entry(p.id.clone())
        .or_default()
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
