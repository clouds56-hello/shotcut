//! Compile a scene into immutable bindings for one render snapshot. Clip IDs
//! resolve once, including any child sequences. No project or window is needed
//! on the playback, A/B or export worker.
mod gpu;
mod poster;
mod runtime;
pub(super) mod survey;
pub(super) use runtime::Mixer;

use super::*;
use crate::{
  library::Clip,
  scene::{Source, Stage},
};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug, Default)]
pub(crate) struct Bindings {
  entries: BTreeMap<String, Binding>,
  dir: PathBuf,
}
#[derive(Clone, Debug)]
struct Binding {
  duration: u64,
  media: Media,
}
#[derive(Clone, Debug)]
enum Media {
  Video(PathBuf, u64),
  Image(PathBuf),
  Child(Box<Plan>),
  Local,
}

fn active_layers(
  stage: &Stage,
  time: u64,
) -> impl Iterator<Item = (&crate::scene::Placement, u64, crate::scene::Pose)> {
  stage
    .tracks
    .iter()
    .filter_map(move |track| track.active_at(time))
}

fn frame_index(at: f64, fps: u32, count: usize) -> usize {
  clock::input_frame(at, u64::from(fps), count)
}

impl Bindings {
  pub(crate) fn compile(
    recipe: &Recipe,
    clips: &[Clip],
    source: &Path,
    root: &Path,
    owner: Option<&str>,
  ) -> Result<Self, String> {
    let Some(stage) = &recipe.scene else {
      return Ok(Self::default());
    };
    stage.check_inputs(owner, clips)?;
    let by_id = clips.iter().map(|c| (c.segment_id.as_str(), c)).collect();
    Self::bind(stage, &by_id, source, root)
  }

  fn bind(
    stage: &Stage,
    clips: &HashMap<&str, &Clip>,
    source: &Path,
    root: &Path,
  ) -> Result<Self, String> {
    let dir = root.join(".clip-review/scene");
    if dir.symlink_metadata().is_ok_and(|m| !m.is_dir()) {
      return Err("Scene storage must be a real directory.".into());
    }
    let mut entries = BTreeMap::new();
    for p in stage.entries() {
      let media = match &p.source {
        Source::Clip { clip_id } => {
          let clip = clips[clip_id.as_str()];
          if let Some(hash) = &clip.image_sha256 {
            let path = crate::library::inputs::input_path(root, hash, &clip.source_file)
              .map_err(|e| e.to_string())?;
            Media::Image(path)
          } else {
            Media::Video(clip.media_path(source)?, clip.start_ms)
          }
        }
        Source::Sequence { snapshot } => {
          let mut shots = vec![];
          let timeline = snapshot.timeline(clips)?;
          for s in &snapshot.shots {
            let c = clips[s.clip_id.as_str()];
            shots.push(Shot {
              id: s.shot_id.clone(),
              path: c.media_path(source)?,
              source: s.start_ms..s.end_ms,
              audio: false,
              still: c.image_sha256.is_some(),
              guides: vec![],
            });
          }
          let recipe = snapshot.effects.clone();
          let stack = recipe
            .scene
            .as_deref()
            .map(|s| Self::bind(s, clips, source, root))
            .transpose()?
            .unwrap_or_default();
          Media::Child(Box::new(Plan {
            shots,
            timeline,
            recipe,
            music: None,
            lut_dir: root.join(".clip-review/luts"),
            stack,
          }))
        }
        _ => Media::Local,
      };
      entries.insert(
        p.id.clone(),
        Binding {
          duration: p.source.duration(clips)?,
          media,
        },
      );
    }
    Ok(Self { entries, dir })
  }

  fn artwork_key(&self, key: &mut cache::Key, digest: &str, ext: &str) -> Result<(), String> {
    let path = crate::scene::assets::path(&self.dir, digest, ext).map_err(|e| e.to_string())?;
    if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
      return Err("Cannot inspect local artwork.".into());
    }
    key.media(&path)
  }

  fn animation_key(
    &self,
    key: &mut cache::Key,
    animation: &crate::scene::Animation,
  ) -> Result<(), String> {
    self.artwork_key(key, &animation.manifest, "json")?;
    for image in &animation.images {
      self.artwork_key(key, image, "png")?;
    }
    Ok(())
  }

  // Follow the same visible placements and nested clocks as the renderer.
  // A seek in a long cut only needs metadata for the sampled inputs.
  pub(super) fn preview_key(
    &self,
    key: &mut cache::Key,
    stage: &Stage,
    time: u64,
    width: u32,
  ) -> Result<(), String> {
    key.add(&(cache::SCENE_VERSION, &stage.primary, stage.camera_at(time)))?;
    for (p, local, _) in active_layers(stage, time) {
      let binding = self.entries.get(&p.id).ok_or("Missing layer binding.")?;
      key.add(&(p, binding.duration))?;
      let at = p.time.source_ms(local, binding.duration);
      match &binding.media {
        Media::Video(path, offset) => {
          key.media(path)?;
          key.add(offset)?;
        }
        Media::Image(path) => key.media(path)?,
        Media::Child(plan) => key.add(&plan.preview_key(at as u64, width, View::Program)?)?,
        Media::Local => match &p.source {
          Source::Frames { files, fps } => {
            self.artwork_key(key, &files[frame_index(at, *fps, files.len())], "png")?;
          }
          Source::Animation { animation } => self.animation_key(key, animation)?,
          _ => {}
        },
      }
    }
    Ok(())
  }

  pub(super) fn key(&self, key: &mut cache::Key) -> Result<(), String> {
    for b in self.entries.values() {
      key.add(&b.duration)?;
      match &b.media {
        Media::Video(path, start) => {
          key.media(path)?;
          key.add(start)?;
        }
        Media::Image(path) => key.media(path)?,
        Media::Child(child) => {
          for s in &child.shots {
            key.media(&s.path)?;
          }
          for lut in child.recipe.luts() {
            key.media(&crate::compositor::lut_path(&child.lut_dir, lut)?)?;
          }
          child.stack.key(key)?;
        }
        Media::Local => {}
      }
    }
    Ok(())
  }
}

// An input filmstrip uses its source clock without inheriting the rest of
// the cut. Bind just the requested picture, including a pin's own scene.
pub(crate) struct LayerInput {
  stage: Stage,
  bindings: Bindings,
}

pub(crate) struct LayerFrame {
  pub picture: Frame,
  pub source_size: Option<(u32, u32)>,
}

impl LayerInput {
  pub(crate) fn new(
    placement: &crate::scene::Placement,
    sequence_end: u64,
    clips: &[Clip],
    source: &Path,
    root: &Path,
    owner: Option<&str>,
  ) -> Result<Self, String> {
    let mut stage = Stage::default();
    stage.primary.hidden = true;
    let mut input = placement.clone();
    input.surface = Default::default();
    stage.tracks.push(crate::scene::Track {
      id: "input".into(),
      name: String::new(),
      hidden: false,
      placements: vec![input],
    });
    stage.check_inputs(owner, clips)?;
    let by_id = clips.iter().map(|c| (c.segment_id.as_str(), c)).collect();
    let bindings = Bindings::bind(&stage, &by_id, source, root)?;
    // Keep the original input clock and keys even when the sequence
    // ends inside a placement. A representative stays on the visible part.
    let p = &mut stage.tracks[0].placements[0];
    p.end_ms = p.end_ms.min(sequence_end);
    if p.start_ms >= p.end_ms {
      return Err("Input lies outside this sequence.".into());
    }
    Ok(Self { stage, bindings })
  }

  // Reuse the decoder, scene resources and mesh while sampling a strip.
  // Read samples in forward order even when they are displayed in reverse.
  pub(crate) fn frames(
    &self,
    times: &[u64],
    width: u32,
  ) -> Result<Vec<Option<LayerFrame>>, String> {
    let id = &self.stage.tracks[0].placements[0].id;
    let (w, h) = dimensions(width)?;
    let mut mixer = Mixer::new(&self.bindings, w, h, false)?;
    let stop = AtomicBool::new(false);
    Ok(
      times
        .iter()
        .map(|&at| {
          let picture = mixer.draw(&self.stage, at, None, true, &stop).ok()?;
          Some(LayerFrame {
            picture,
            source_size: mixer.input_size(id),
          })
        })
        .collect(),
    )
  }

  // Reduce isolated frames as the decoder advances. The result stays on
  // the output clock even across reversed keys, holds and repeated inputs.
  pub(super) fn inspect<T: Clone>(
    &self,
    frames: Range<u64>,
    width: u32,
    stop: &AtomicBool,
    reduce: impl Fn(&Frame) -> T,
  ) -> Result<Vec<T>, String> {
    check(stop)?;
    let p = &self.stage.tracks[0].placements[0];
    let duration = self.bindings.entries[&p.id].duration;
    let mut samples = Vec::new();
    for n in frames {
      let time = clock::frame_start(n);
      let local = p.local(time).ok_or("Frame outside the input.")?;
      samples.push((p.time.source_ms(local, duration), time, samples.len()));
    }
    samples.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let (w, h) = dimensions(width)?;
    let mut mixer = Mixer::new(&self.bindings, w, h, false)?;
    let mut values = Vec::with_capacity(samples.len());
    let mut previous: Option<(f64, T)> = None;
    for (source, time, i) in samples {
      check(stop)?;
      if let Some((at, value)) = &previous
        && source == *at
      {
        values.push((i, value.clone()));
        continue;
      }
      let frame = mixer.draw(&self.stage, time, None, true, stop)?;
      let value = reduce(&frame);
      previous = Some((source, value.clone()));
      values.push((i, value));
    }
    values.sort_unstable_by_key(|(i, _)| *i);
    Ok(values.into_iter().map(|(_, value)| value).collect())
  }

  pub(crate) fn alpha_coverage(
    &self,
    frames: Range<u64>,
    stop: &AtomicBool,
  ) -> Result<Vec<f32>, String> {
    self.inspect(frames, 256, stop, |frame| {
      let sum: u32 = frame
        .bgra
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| u32::from(p[3]))
        .sum();
      sum as f32 / (frame.width * frame.height * 255) as f32
    })
  }
}
