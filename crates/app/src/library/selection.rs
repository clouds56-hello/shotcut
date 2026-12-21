use crate::model::Scope;
use review_core::{Id, SourceFilter, SourceOrder, SourceType, SourceUsage};
use serde::{Deserialize, Serialize};

/// UI choices own no graph identity. "Here" follows the selected sequence.
#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
  pub content: Option<SourceType>,
  pub score: Score,
  pub camera: Option<bool>,
  pub usage: Option<SourceUsage>,
  pub here: bool,
  pub order: SourceOrder,
  /// Sorting chosen for an original is temporary until explicitly changed.
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub automatic_order: bool,
  pub source: Option<Id>,
}
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Score {
  #[default]
  Any,
  Rated,
  Unrated,
  AtLeast(u8),
}

impl Selection {
  pub fn original(&mut self, id: Option<Id>) {
    if id.is_some() && self.order == SourceOrder::Relevance {
      self.order = SourceOrder::SourceTime;
      self.automatic_order = true;
    } else if id.is_none() && self.automatic_order {
      self.order = SourceOrder::Relevance;
      self.automatic_order = false;
    }
    self.source = id;
  }
  pub fn active(&self) -> bool {
    self != &Self::default()
  }
  /// Changing sort order alone does not exclude any items.
  pub fn filtered(&self) -> bool {
    self.content.is_some()
      || self.score != Score::Any
      || self.camera.is_some()
      || self.usage.is_some()
      || self.source.is_some()
  }
  pub fn counts(&self) -> bool {
    self.usage.is_some() || self.order == SourceOrder::Uses
  }

  pub fn request(&self, scope: Scope) -> SourceFilter {
    SourceFilter {
      scope: Some(scope),
      content: self.content,
      source: self.source.clone(),
      min_image_quality: match self.score {
        Score::AtLeast(q) => Some(q),
        _ => None,
      },
      scored: match self.score {
        Score::Rated => Some(true),
        Score::Unrated => Some(false),
        _ => None,
      },
      suggested_camera: self.camera,
      usage: self.usage,
      ..Default::default()
    }
  }
}

/// A single row of choices can expand in place even at the minimum width.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Drawer {
  #[default]
  Closed,
  Overview,
  Content,
  Quality,
  Camera,
  Usage,
  Order,
}
