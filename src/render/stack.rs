//! Compile a scene into immutable bindings for one render snapshot. Clip IDs
//! resolve once, including any child sequences. No project or window is needed
//! on the playback, A/B or export worker.
mod gpu;
mod poster;
mod runtime;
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
}
