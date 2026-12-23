//! Optional refinements of the same mixed source list used by both clients.
//! No media or file mapping is needed for ordering or membership.
use super::{SearchTerms, SourceHit, SourceIndex, SourceKind};
use crate::{Id, MediaKind, Object, SourceUses, Time};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceScope {
  #[default]
  Assets,
  Clips,
  Scenes,
  Shots,
}

impl SourceScope {
  pub const ALL: [Self; 4] = [Self::Assets, Self::Clips, Self::Scenes, Self::Shots];

  /// Each object has one home in the project browser. A filmed clip
  /// stays in Clips, independently of what its shot contains.
  pub fn of(object: &Object) -> Option<Self> {
    Some(match object {
      Object::Clip(_) => Self::Clips,
      Object::Scene2D(_) | Object::Scene3D(_) => Self::Scenes,
      Object::Shot(_) => Self::Shots,
      Object::Sequence(_) => return None,
      Object::Media(_) | Object::Title(_) | Object::Animation(_) | Object::Geometry(_) => {
        Self::Assets
      }
    })
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceType {
  Video,
  Frames,
  Image,
  Audio,
  #[serde(rename = "lut_3d")]
  Lut3d,
  Title,
  Geometry,
  Animation,
  #[serde(rename = "scene_2d")]
  Scene2D,
  #[serde(rename = "scene_3d")]
  Scene3D,
  Shot,
}

impl SourceType {
  pub(super) fn of(object: &Object) -> Self {
    match object {
      Object::Media(m) => match m.media {
        MediaKind::Frames(_) => Self::Frames,
        MediaKind::Panorama { .. } | MediaKind::Video { .. } => Self::Video,
        MediaKind::Image { .. } => Self::Image,
        MediaKind::Audio { .. } => Self::Audio,
        MediaKind::Lut3d { .. } => Self::Lut3d,
      },
      Object::Animation(_) => Self::Animation,
      Object::Geometry(_) => Self::Geometry,
      Object::Title(_) => Self::Title,
      Object::Scene2D(_) => Self::Scene2D,
      Object::Scene3D(_) => Self::Scene3D,
      Object::Shot(_) => Self::Shot,
      Object::Sequence(_) | Object::Clip(_) => unreachable!("not a validated source"),
    }
  }
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct SourceFacts {
  /// For a selection this describes the object being sampled.
  pub content: SourceType,
  pub duration: Option<Time>,
  pub source_start: Option<Time>,
  pub image_quality: Option<u8>,
  pub suggested_camera: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceUsage {
  Unused,
  Used,
  Repeated,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceOrder {
  #[default]
  Relevance,
  Quality,
  Duration,
  Uses,
  SourceTime,
}

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceFilter {
  pub scope: Option<SourceScope>,
  pub content: Option<SourceType>,
  pub folder: Option<Id>,
  pub source: Option<Id>,
  pub min_image_quality: Option<u8>,
  pub scored: Option<bool>,
  pub suggested_camera: Option<bool>,
  pub usage: Option<SourceUsage>,
  /// Restrict occurrence counts only. Unused items remain searchable.
  pub sequence: Option<Id>,
}

impl SourceFilter {
  pub fn validate(&self) -> Result<(), &'static str> {
    if self.min_image_quality.is_some_and(|q| q > 100) {
      return Err("minimum image quality must be between 0 and 100");
    }
    if self.min_image_quality.is_some() && self.scored == Some(false) {
      return Err("a minimum score excludes unscored clips");
    }
    if self.scope.is_some_and(|s| s != SourceScope::Clips) && self.clip_only() {
      return Err("only clips have a camera suggestion or quality score");
    }
    if matches!(self.scope, Some(SourceScope::Assets | SourceScope::Scenes))
      && self.source.is_some()
    {
      return Err("only clips and shots have a single input");
    }
    Ok(())
  }

  pub fn needs_uses(&self, order: SourceOrder) -> bool {
    self.usage.is_some() || self.sequence.is_some() || order == SourceOrder::Uses
  }

  fn clip_only(&self) -> bool {
    self.scored.is_some() || self.min_image_quality.is_some() || self.suggested_camera.is_some()
  }

  fn accepts(&self, hit: &SourceHit<'_>) -> bool {
    let clip = hit.kind == SourceKind::Clip;
    let facts = hit.facts;
    (!self.clip_only() || clip)
      && self.content.is_none_or(|kind| kind == facts.content)
      && self.source.as_ref().is_none_or(|id| hit.source == Some(id))
      && self.folder.as_ref().is_none_or(|id| hit.folder == Some(id))
      && self
        .min_image_quality
        .is_none_or(|min| facts.image_quality.is_some_and(|q| q >= min))
      && self
        .scored
        .is_none_or(|scored| facts.image_quality.is_some() == scored)
      && self
        .suggested_camera
        .is_none_or(|has| facts.suggested_camera == has)
      && self.usage.is_none_or(|usage| {
        hit.uses.is_some_and(|count| match usage {
          SourceUsage::Unused => count == 0,
          SourceUsage::Used => count != 0,
          SourceUsage::Repeated => count > 1,
        })
      })
  }
}

impl SourceIndex {
  /// Keep rank and stable identity order for ties, including page boundaries.
  pub fn select<'a>(
    &'a self,
    terms: &SearchTerms,
    filter: &SourceFilter,
    order: SourceOrder,
    uses: Option<&SourceUses>,
  ) -> Result<Vec<SourceHit<'a>>, &'static str> {
    filter.validate()?;
    if filter.needs_uses(order) && uses.is_none() {
      return Err("source usage is not available");
    }
    if let Some(counts) = uses
      && counts.sequence() != filter.sequence.as_ref()
    {
      return Err("source usage belongs to a different scope");
    }
    let mut rows: Vec<_> = self
      .find_in(terms, filter.scope)
      .filter_map(|mut hit| {
        hit.uses = uses.map(|counts| counts.count(hit.id));
        filter.accepts(&hit).then_some(hit)
      })
      .collect();
    match order {
      SourceOrder::Relevance => {}
      SourceOrder::Quality => rows.sort_by_key(|h| Reverse(h.facts.image_quality)),
      SourceOrder::Duration => rows.sort_by_key(|h| Reverse(h.facts.duration)),
      SourceOrder::Uses => rows.sort_by_key(|h| Reverse(h.uses)),
      SourceOrder::SourceTime => rows.sort_by_key(|h| {
        (
          h.folder,
          h.path,
          h.source.unwrap_or(h.id),
          h.facts.source_start,
        )
      }),
    }
    Ok(rows)
  }
}
