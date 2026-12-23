//! Search the current graph without opening files. Keep the local file name
//! and the user's display name independent. Only the former must be portable.
use crate::{Id, Object, Project, Time};
use serde::Serialize;
use unicode_normalization::UnicodeNormalization;
mod filters;
mod frames;
pub use filters::*;

fn normalize(text: &str) -> String {
  if text.is_ascii() {
    return text.to_ascii_lowercase();
  }
  text.nfkc().flat_map(char::to_lowercase).collect()
}

/// A normalized string can be indexed once and shared by many queries.
#[derive(Clone, Debug)]
pub struct SearchText(String);

impl SearchText {
  pub fn new(value: &str) -> Self {
    Self(normalize(value))
  }

  fn push(&mut self, value: &str) {
    self.0.push('\n');
    self.0.push_str(&normalize(value));
  }
}

#[derive(Default, Clone, Debug)]
pub struct SearchTerms(Vec<String>);

impl SearchTerms {
  pub fn new(text: &str) -> Self {
    Self(
      normalize(text)
        .split_whitespace()
        .map(str::to_string)
        .collect(),
    )
  }

  pub fn is_empty(&self) -> bool {
    self.0.is_empty()
  }

  pub fn matches(&self, text: &SearchText) -> bool {
    self.0.iter().all(|word| text.0.contains(word))
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
  #[serde(rename = "scene_2d")]
  Scene2D,
  #[serde(rename = "scene_3d")]
  Scene3D,
  Geometry,
  Media,
  Animation,
  Title,
  Clip,
  Shot,
}

/// Context for an indirect match. Layer time is local to its scene.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SourceMatch {
  Layer { layer: Id, source: Id, at: Time },
  Light { light: Id },
}

#[derive(Debug, Serialize)]
pub struct SourceHit<'a> {
  pub id: &'a Id,
  pub name: &'a str,
  pub kind: SourceKind,
  pub scope: SourceScope,
  pub folder: Option<&'a Id>,
  pub path: Option<&'a str>,
  pub source: Option<&'a Id>,
  #[serde(flatten)]
  pub facts: SourceFacts,
  /// Omitted when the query does not request a graph walk.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub uses: Option<usize>,
  /// Matching rendered file with the original asset's frame clock.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub frame: Option<crate::FrameMember>,
  /// Local time of a matching observation or render member.
  pub at: Option<Time>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub matched: Option<&'a SourceMatch>,
}

struct Row {
  id: Id,
  name: String,
  kind: SourceKind,
  scope: SourceScope,
  facts: SourceFacts,
  source: Option<Id>,
  folder: Option<Id>,
  path: Option<String>,
  text: SearchText,
  render: Option<frames::Render>,
  identity: SearchText,
  parts: Vec<(SourceMatch, SearchText)>,
  notes: Vec<(Time, SearchText)>,
}

#[derive(Default)]
pub struct SourceIndex(Vec<Row>);

impl SourceIndex {
  pub fn new(project: &Project) -> Self {
    Self::with_folder_labels(project, |_| None)
  }

  /// A local UI may include the folder name it displays without persisting
  /// that name or including it in portable agent responses.
  pub fn with_folder_labels<'a>(project: &Project, label: impl Fn(&Id) -> Option<&'a str>) -> Self {
    let mut rows = Vec::new();
    for (id, entry) in project.entries() {
      let Some(scope) = SourceScope::of(&entry.object) else {
        continue;
      };
      let mut notes = Vec::new();
      let mut text = SearchText::new(&entry.name);
      text.push(id.as_str());
      let identity = text.clone();
      let mut parts = vec![];
      let (kind, source, original) = match &entry.object {
        Object::Media(media) => (SourceKind::Media, None, Some(media)),
        Object::Animation(a) => {
          for channel in &a.channels {
            if let Some(role) = &channel.target {
              text.push(role.as_str());
            }
            text.push(&format!("{:?}", channel.property));
          }
          (SourceKind::Animation, None, None)
        }
        Object::Title(title) => {
          text.push(&title.text);
          text.push(&title.font);
          (SourceKind::Title, None, None)
        }
        Object::Geometry(g) => {
          text.push(g.label());
          text.push("geometry 3d");
          (SourceKind::Geometry, None, None)
        }
        Object::Scene2D(scene) | Object::Scene3D(crate::Scene3D { stage: scene, .. }) => {
          let kind = if let Some(lighting) = entry.object.lighting() {
            text.push("scene 3d");
            for l in &lighting.lights {
              parts.push((
                SourceMatch::Light {
                  light: l.id.clone(),
                },
                SearchText::new(l.id.as_str()),
              ));
            }
            SourceKind::Scene3D
          } else {
            text.push("scene 2d");
            SourceKind::Scene2D
          };
          for layer in &scene.layers {
            let mut words = SearchText::new(layer.id.as_str());
            if let Some(name) = &layer.name {
              words.push(name);
            }
            words.push(layer.source.as_str());
            words.push(
              &project
                .get(&layer.source)
                .expect("validated scene input")
                .name,
            );
            parts.push((
              SourceMatch::Layer {
                layer: layer.id.clone(),
                source: layer.source.clone(),
                at: layer.span.start,
              },
              words,
            ));
          }
          for morph in &scene.rig.morphs {
            text.push(morph.id.as_str());
            if let Some(name) = &morph.name {
              text.push(name);
            }
          }
          for cue in &scene.rig.bindings {
            text.push(cue.id.as_str());
            for role in cue.targets.keys() {
              text.push(role.as_str());
            }
          }
          (kind, None, None)
        }
        Object::Clip(clip) => {
          let parent = project.get(&clip.source).expect("validated clip input");
          text.push(clip.source.as_str());
          text.push(&parent.name);
          text.push(&clip.description);
          if let Some(path) = &clip.suggested_camera {
            text.push("suggested camera");
            text.push(&path.note);
          }
          for note in &clip.moments {
            notes.push((note.at, SearchText::new(&note.text)));
          }
          let original = match &parent.object {
            Object::Media(m) => Some(m),
            Object::Title(title) => {
              text.push(&title.text);
              text.push(&title.font);
              None
            }
            _ => None,
          };
          (SourceKind::Clip, Some(clip.source.clone()), original)
        }
        Object::Shot(shot) => {
          let input = project.get(&shot.source).expect("validated shot input");
          text.push(shot.source.as_str());
          text.push(&input.name);
          for overlay in shot.post.iter().filter_map(crate::Effect::overlay) {
            if let Some(name) = &overlay.name {
              text.push(name);
            }
          }
          text.push(match shot.camera.projection {
            crate::Projection::Perspective { .. } => "perspective",
            crate::Projection::Panorama(_) => "panorama 360",
            crate::Projection::Orthographic if project.is_panorama(&shot.source) => "panorama 360",
            crate::Projection::Orthographic => "orthographic",
          });
          if let Some(follow) = &shot.tracking {
            text.push("tracking");
            text.push(follow.target.layer.as_str());
          }
          (SourceKind::Shot, Some(shot.source.clone()), None)
        }
        Object::Sequence(_) => unreachable!("sequences have their own tabs"),
      };
      let path = original.map(|m| m.path.clone());
      let folder = original.and_then(|m| m.folder.clone());
      let mut render = None;
      let directory = folder.as_ref().and_then(&label);
      if let Some(media) = original {
        if matches!(media.media, crate::MediaKind::Panorama { .. }) {
          text.push("panorama 360 dual fisheye");
        }
        let relative = if let crate::MediaKind::Frames(frames) = &media.media {
          render = Some(frames::Render::new(frames, directory));
          text.push("png frames image sequence");
          // The first filename belongs to the asset. It may be entirely
          // outside a selection. Search the common prefix separately.
          crate::NumberedPng::parse(&media.path)
            .expect("validated PNG")
            .prefix()
        } else {
          media.path.as_str()
        };
        if let Some(id) = &folder {
          text.push(&format!("{id}/{relative}"));
          if let Some(name) = directory {
            text.push(&format!("{name}/{relative}"));
          }
        }
        text.push(relative);
      }
      let (underlying, clip) = match &entry.object {
        Object::Clip(c) => (
          &project.get(&c.source).expect("validated clip input").object,
          Some(c),
        ),
        object => (object, None),
      };
      let facts = SourceFacts {
        content: SourceType::of(underlying),
        duration: project.duration(id).expect("validated source"),
        source_start: clip.map(|c| c.span.start),
        image_quality: clip.and_then(|c| c.image_quality),
        suggested_camera: clip.is_some_and(|c| c.suggested_camera.is_some()),
      };
      rows.push(Row {
        scope,
        facts,
        id: id.clone(),
        name: entry.name.clone(),
        kind,
        source,
        folder,
        path,
        text,
        render,
        identity,
        parts,
        notes,
      });
    }
    rows.sort_by_cached_key(|r| {
      (
        r.kind,
        normalize(&r.name),
        r.path.clone(),
        r.folder.clone(),
        r.id.clone(),
      )
    });
    Self(rows)
  }

  /// Words may span a name, folder, description and one observation.
  /// Never link to an invented time assembled from unrelated observations.
  pub fn find<'a>(&'a self, terms: &SearchTerms) -> impl Iterator<Item = SourceHit<'a>> {
    self.find_in(terms, None)
  }

  fn find_in<'a>(
    &'a self,
    terms: &SearchTerms,
    scope: Option<SourceScope>,
  ) -> impl Iterator<Item = SourceHit<'a>> {
    let mut groups: [Vec<SourceHit<'a>>; 4] = std::array::from_fn(|_| Vec::new());
    for row in &self.0 {
      if scope.is_some_and(|s| s != row.scope) {
        continue;
      }
      let mixed = |field: &SearchText| {
        terms
          .0
          .iter()
          .all(|word| row.text.0.contains(word) || field.0.contains(word))
      };
      let member = if terms.is_empty() {
        None
      } else {
        row.member(terms)
      };
      let (rank, at, matched) = if let Some((at, _)) = &member {
        (1, Some(*at), None)
      } else if terms.is_empty() || terms.matches(&row.identity) {
        (0, None, None)
      } else if terms.matches(&row.text) {
        (1, None, None)
      } else if let Some(t) = row
        .notes
        .iter()
        .filter(|(_, n)| mixed(n))
        .map(|(t, _)| *t)
        .min()
      {
        (2, Some(t), None)
      } else if let Some((detail, _)) = row.parts.iter().find(|(_, part)| mixed(part)) {
        (3, None, Some(detail))
      } else {
        continue;
      };
      groups[rank].push(SourceHit {
        id: &row.id,
        name: &row.name,
        scope: row.scope,
        kind: row.kind,
        frame: member.map(|(_, m)| m),
        facts: row.facts,
        uses: None,
        source: row.source.as_ref(),
        folder: row.folder.as_ref(),
        path: row.path.as_deref(),
        at,
        matched,
      })
    }
    groups.into_iter().flatten()
  }
}
