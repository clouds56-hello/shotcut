//! One row per dominant shot. All placed inputs belong to the cut, even
//! when only the last few frames use them. Preview eyes never change this.
use super::*;
use crate::project::guide::{Attachment, Guide, Role};
use crate::scene::{Placement, Track};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
  Video,
  Still,
  Frames,
  Animation,
  Text,
  Light,
  Solid,
  Sequence,
  Missing,
}

#[derive(Debug, Serialize)]
pub(super) struct Input {
  pub number: usize,
  #[serde(skip)]
  pub primary_row: Option<usize>,
  pub track: String,
  pub group: String,
  pub placement_id: Option<String>,
  pub shot_id: Option<String>,
  pub input_id: String,
  pub kind: Kind,
  pub label: String,
  pub source_file: Option<String>,
  pub clip_id: Option<String>,
  pub animation_id: Option<String>,
  pub frames: Option<usize>,
  pub parts: Option<usize>,
  pub start_ms: u64,
  pub end_ms: u64,
  pub visible: Vec<Range<u64>>,
  pub world: bool,
  pub files: Vec<Attachment>,
}

impl Input {
  pub fn active(&self) -> bool {
    !self.visible.is_empty()
  }

  pub fn sample(&self, time: u64) -> u64 {
    if self.visible.iter().any(|r| r.contains(&time)) {
      return time;
    }
    self.poster_ms()
  }

  // Sample the portion of the placement inside this shot. Long layers can
  // cross cuts, and during a dissolve two separate V1 clocks can be present.
  pub fn poster_ms(&self) -> u64 {
    if let Some(r) = self.visible.iter().max_by_key(|r| r.end - r.start) {
      return r.start + (r.end - r.start) / 2;
    }
    self.start_ms + (self.end_ms - self.start_ms) / 2
  }

  fn credit(mut self, guide: Option<&Guide>) -> Self {
    if let Some(credit) = guide.and_then(|g| g.inputs.get(&self.input_id)) {
      if !credit.label.is_empty() {
        self.label.clone_from(&credit.label);
      }
      self.files.clone_from(&credit.files);
    }
    self
  }

  pub fn model(&self) -> bool {
    self.files.iter().any(|f| f.role == Role::Model)
  }

  pub fn terms(&self) -> String {
    let mut text = self.label.clone();
    for link in &self.files {
      text.push(' ');
      text.push_str(&link.label);
      text.push(' ');
      text.push_str(&link.path.to_string_lossy());
    }
    text.to_lowercase()
  }
}

fn clip_kind(clip: &Clip) -> Kind {
  if clip.image_sha256.is_some() {
    Kind::Still
  } else {
    Kind::Video
  }
}

fn clip_label(clip: &Clip) -> String {
  if clip.description.trim().is_empty() {
    clip.recording_name().to_owned()
  } else {
    clip.description.clone()
  }
}

// Match credits by input rather than timeline slot. Keep them through
// trims, pose and gain changes, but never move a model onto replacement art.
fn identity(placement: &Placement) -> String {
  match &placement.source {
    Source::Clip { clip_id } => format!("clip:{clip_id}"),
    Source::Animation { animation } => format!("animation:{}", animation.manifest),
    Source::Frames { files, .. } => format!("frames:{}", control::fingerprint(files)),
    Source::Sequence { snapshot } => format!("sequence:{}", snapshot.content_id),
    source => format!(
      "generated:{}",
      control::fingerprint(&(&placement.id, source))
    ),
  }
}

#[derive(Debug, Serialize)]
pub(super) struct Shot {
  pub shot_id: String,
  pub number: usize,
  pub title: String,
  pub chapter: String,
  pub keywords: Vec<String>,
  pub start_ms: u64,
  pub end_ms: u64,
  pub camera_keys: usize,
  pub inputs: Vec<Input>,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize, Ord, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum Filter {
  #[default]
  All,
  NoVideo,
  Video,
  LayerVideo,
  Animation,
  Still,
  Frames,
  Model,
  World,
  Light,
  Text,
  Sequence,
  Unknown,
}

impl Filter {
  pub const ALL: [Self; 13] = [
    Self::All,
    Self::NoVideo,
    Self::Video,
    Self::LayerVideo,
    Self::Animation,
    Self::Still,
    Self::Frames,
    Self::Model,
    Self::World,
    Self::Light,
    Self::Text,
    Self::Sequence,
    Self::Unknown,
  ];

  pub(super) fn matches_input(self, input: &Input) -> bool {
    match self {
      Self::Video => input.kind == Kind::Video,
      Self::LayerVideo => input.kind == Kind::Video && input.number > 1,
      Self::Animation => input.kind == Kind::Animation,
      Self::Still => input.kind == Kind::Still,
      Self::Frames => input.kind == Kind::Frames,
      Self::Model => input.model(),
      Self::World => input.world,
      Self::Light => input.kind == Kind::Light,
      Self::Text => input.kind == Kind::Text,
      Self::Sequence => input.kind == Kind::Sequence,
      Self::Unknown => matches!(input.kind, Kind::Missing | Kind::Sequence),
      Self::All | Self::NoVideo => true,
    }
  }

  pub(super) fn matches(self, shot: &Shot) -> bool {
    match self {
      Self::All => true,
      Self::NoVideo => !Self::Video.matches(shot) && !Self::Unknown.matches(shot),
      Self::Unknown if Self::Video.matches(shot) => false,
      _ => shot
        .inputs
        .iter()
        .any(|input| input.active() && self.matches_input(input)),
    }
  }
}

pub(in crate::review::studio) struct Outline {
  token: Arc<()>,
  generation: u64,
  sequence: Option<String>,
  pub(super) shots: Vec<Shot>,
  pub(super) counts: BTreeMap<Filter, usize>,
  pub(super) chapters: Vec<(String, usize)>,
  pub(super) reference: Option<String>,
}

impl Review {
  pub(in crate::review) fn credited_label(&self, p: &Placement) -> Option<&str> {
    let guide = self
      .sequence(self.tape.sequence_id.as_deref()?)
      .ok()?
      .guide
      .as_ref()?;
    let name = &guide.inputs.get(&identity(p))?.label;
    (!name.is_empty()).then_some(name)
  }

  pub(in crate::review) fn shot_caption(&self, id: &str) -> Option<&str> {
    let guide = self
      .sequence(self.tape.sequence_id.as_deref()?)
      .ok()?
      .guide
      .as_ref()?;
    let name = &guide.shots.get(id)?.title;
    (!name.is_empty()).then_some(name)
  }

  fn placed_input(&self, number: usize, track: &Track, p: &Placement, cut: &Range<u64>) -> Input {
    let start_ms = p.start_ms.max(cut.start);
    let end_ms = p.end_ms.min(cut.end);
    let clip = self
      .layer_clip_row(&p.source)
      .map(|i| &self.library.clips[i]);
    let animation = if let Source::Animation { animation } = &p.source {
      Some(animation)
    } else {
      None
    };
    let kind = match &p.source {
      Source::Clip { .. } => clip.map(clip_kind).unwrap_or(Kind::Missing),
      Source::Frames { files, .. } if files.len() == 1 => Kind::Still,
      Source::Frames { .. } => Kind::Frames,
      Source::Animation { .. } => Kind::Animation,
      Source::Sequence { .. } => Kind::Sequence,
      Source::Solid { .. } => Kind::Solid,
      Source::Light { .. } => Kind::Light,
      Source::Text { .. } => Kind::Text,
    };
    let label = if let Some(c) = clip {
      clip_label(c)
    } else if let Some(a) = animation {
      a.label.clone()
    } else if let Source::Text { text, .. } = &p.source {
      text.clone()
    } else {
      p.id.clone()
    };
    Input {
      number,
      primary_row: None,
      track: track.id.clone(),
      group: track.name.clone(),
      placement_id: Some(p.id.clone()),
      shot_id: None,
      input_id: identity(p),
      kind,
      label,
      source_file: clip.map(|c| c.recording_name().to_owned()),
      clip_id: clip.map(|c| c.segment_id.clone()),
      animation_id: animation.map(|a| a.id.clone()),
      frames: match &p.source {
        Source::Frames { files, .. } => Some(files.len()),
        Source::Animation { animation } => Some(animation.frames),
        _ => None,
      },
      parts: animation.map(|a| a.images.len()),
      start_ms,
      end_ms,
      visible: if track.hidden {
        vec![]
      } else {
        search::opacity_intervals(&p.surface, p.start_ms, start_ms..end_ms)
      },
      world: p.surface.world,
      files: vec![],
    }
  }

  pub(in crate::review::studio::browser) fn program_outline(&self) -> Rc<Outline> {
    let mut cache = self.studio.outline.borrow_mut();
    if let Some(outline) = cache.as_ref()
      && outline.generation == self.load_generation
      && outline.sequence == self.tape.sequence_id
      && Arc::ptr_eq(&outline.token, self.tape.picture_token())
    {
      return outline.clone();
    }
    let outline = Rc::new(self.make_outline(&self.tape));
    cache.replace(outline.clone());
    outline
  }

  pub(super) fn make_outline(&self, tape: &tape::SourceTape) -> Outline {
    let guide = self
      .project
      .as_ref()
      .and_then(|project| {
        project
          .sequences
          .iter()
          .find(|s| Some(&s.sequence_id) == tape.sequence_id.as_ref())
      })
      .and_then(|s| s.guide.as_ref());
    let timing = tape.timing();
    let stage = tape.recipe.scene.as_deref();
    let keys: Vec<_> = tape.keys().collect();
    let mut counts = BTreeMap::new();
    let mut chapters: Vec<(String, usize)> = vec![];
    let clips = &self.library.clips;
    let mut shots = Vec::with_capacity(keys.len());
    for (row, &key) in keys.iter().enumerate() {
      let cut = timing.dominant_range(row);
      let shot_id = tape.shot_name(clips, key);
      let clip = &clips[tape.placements.source(key)];
      let caption = guide.and_then(|g| g.shots.get(shot_id));
      let mut inputs = Vec::new();
      // During a dissolve the adjoining V1 footage is a picture input
      // as well. Keep the selected shot first for source navigation.
      for i in [
        Some(row),
        row.checked_sub(1),
        (row + 1 < keys.len()).then_some(row + 1),
      ]
      .into_iter()
      .flatten()
      {
        let start_ms = timing.start_ms(i).max(cut.start);
        let end_ms = timing.end_ms(i).min(cut.end);
        if start_ms >= end_ms {
          continue;
        }
        let c = &clips[tape.placements.source(keys[i])];
        let range = start_ms..end_ms;
        let visible = match stage {
          None => vec![range],
          Some(s) => search::opacity_intervals(&s.primary, 0, range),
        };
        inputs.push(
          Input {
            number: 1,
            primary_row: Some(i),
            track: "V1".into(),
            group: if row == i { "Primary" } else { "Dissolve" }.into(),
            placement_id: None,
            shot_id: Some(tape.shot_name(clips, keys[i]).into()),
            input_id: format!("clip:{}", c.segment_id),
            kind: clip_kind(c),
            label: clip_label(c),
            source_file: Some(c.recording_name().into()),
            clip_id: Some(c.segment_id.clone()),
            animation_id: None,
            frames: None,
            parts: None,
            start_ms,
            end_ms,
            visible,
            world: stage.is_some_and(|s| s.primary.world),
            files: vec![],
          }
          .credit(guide),
        );
      }
      let mut camera_keys = 0;
      if let Some(stage) = stage {
        camera_keys = stage
          .camera_keys
          .partition_point(|key| key.time_ms < cut.end)
          - stage
            .camera_keys
            .partition_point(|key| key.time_ms < cut.start);
        for (i, t) in stage.tracks.iter().enumerate() {
          let first = t.placements.partition_point(|p| p.end_ms <= cut.start);
          for p in t.placements[first..]
            .iter()
            .take_while(|p| p.start_ms < cut.end)
          {
            inputs.push(self.placed_input(i + 2, t, p, &cut).credit(guide));
          }
        }
      }
      let shot = Shot {
        shot_id: shot_id.into(),
        number: row + 1,
        title: caption
          .map(|c| c.title.clone())
          .filter(|t| !t.is_empty())
          .unwrap_or_else(|| clip_label(clip)),
        chapter: caption.map(|c| c.chapter.clone()).unwrap_or_default(),
        keywords: caption.map(|c| c.keywords.clone()).unwrap_or_default(),
        start_ms: cut.start,
        end_ms: cut.end,
        camera_keys,
        inputs,
      };
      for filter in Filter::ALL {
        if filter.matches(&shot) {
          *counts.entry(filter).or_insert(0) += 1;
        }
      }
      if !shot.chapter.is_empty() {
        if let Some((_, count)) = chapters
          .iter_mut()
          .find(|(chapter, _)| chapter == &shot.chapter)
        {
          *count += 1;
        } else {
          chapters.push((shot.chapter.clone(), 1));
        }
      }
      shots.push(shot);
    }
    Outline {
      shots,
      counts,
      chapters,
      reference: guide.and_then(|g| g.reference_sequence_id.clone()),
      token: tape.picture_token().clone(),
      sequence: tape.sequence_id.clone(),
      generation: self.load_generation,
    }
  }
}
