//! Visible layers in one timeline monitor. Authored switches live in Stage.
//! Store absolute visibility by stable ID so a reorder cannot change targets,
//! and drop an override once the edit itself matches the preview.
use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(in crate::review) struct PreviewVisibility {
  pub(super) tracks: BTreeMap<String, bool>,
  pub(super) placements: BTreeMap<String, bool>,
}

impl PreviewVisibility {
  pub(in crate::review) fn is_empty(&self) -> bool {
    self.tracks.is_empty() && self.placements.is_empty()
  }

  pub(super) fn len(&self) -> usize {
    self.tracks.len() + self.placements.len()
  }

  fn track_hidden(stage: &Stage, id: &str) -> Option<bool> {
    if id == "primary" {
      Some(stage.primary.hidden)
    } else {
      stage.tracks.iter().find(|t| t.id == id).map(|t| t.hidden)
    }
  }

  fn placement_hidden(stage: &Stage, id: &str) -> Option<bool> {
    stage
      .entries()
      .find(|p| p.id == id)
      .map(|p| p.surface.hidden)
  }

  pub(super) fn refresh(&mut self, stage: Option<&Stage>) {
    let Some(stage) = stage else {
      *self = Self::default();
      return;
    };
    // Overrides store visibility, while the edit stores hidden. Equal bits
    // mean the preview still differs. Missing IDs and matching edits drop out.
    self
      .tracks
      .retain(|id, visible| Self::track_hidden(stage, id) == Some(*visible));
    self
      .placements
      .retain(|id, visible| Self::placement_hidden(stage, id) == Some(*visible));
  }

  fn validate(&self, stage: &Stage) -> Result<(), String> {
    for id in self.tracks.keys() {
      if Self::track_hidden(stage, id).is_none() {
        return Err(format!(
          "Unknown track '{id}'. Use primary for V1 or a track ID from scene list."
        ));
      }
    }
    for id in self.placements.keys() {
      if Self::placement_hidden(stage, id).is_none() {
        return Err(format!(
          "Unknown placement '{id}'. Use a placement ID from scene list."
        ));
      }
    }
    Ok(())
  }

  pub(super) fn edits(&self) -> Vec<Change> {
    let tracks = self.tracks.iter().map(|(id, &visible)| {
      if id == "primary" {
        Change::Primary {
          patch: json!({"hidden":!visible}),
        }
      } else {
        Change::Track {
          id: id.clone(),
          name: None,
          hidden: Some(!visible),
        }
      }
    });
    let placements = self.placements.iter().map(|(id, &visible)| Change::Patch {
      id: id.clone(),
      patch: json!({"surface":{"hidden":!visible}}),
    });
    tracks.chain(placements).collect()
  }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::review) struct LayerFilter {
  pub(in crate::review) solo_tracks: Vec<String>,
  pub(in crate::review) preview: PreviewVisibility,
}

pub(super) static UNFILTERED: LayerFilter = LayerFilter {
  solo_tracks: Vec::new(),
  preview: PreviewVisibility {
    tracks: BTreeMap::new(),
    placements: BTreeMap::new(),
  },
};

impl LayerFilter {
  pub(in crate::review) fn is_empty(&self) -> bool {
    self.solo_tracks.is_empty() && self.preview.is_empty()
  }

  pub(super) fn track_hidden(&self, id: &str, authored: bool) -> bool {
    if self.solo_tracks.is_empty() {
      self.preview.tracks.get(id).map_or(authored, |v| !v)
    } else {
      !self.solo_tracks.iter().any(|s| s == id)
    }
  }

  pub(super) fn placement_hidden(&self, p: &Placement) -> bool {
    if self.solo_tracks.is_empty() {
      self
        .preview
        .placements
        .get(&p.id)
        .map_or(p.surface.hidden, |v| !v)
    } else {
      p.surface.hidden
    }
  }

  pub(in crate::review) fn hidden(&self, t: &Track, p: &Placement) -> bool {
    self.track_hidden(&t.id, t.hidden) || self.placement_hidden(p)
  }

  pub(super) fn apply(&self, stage: &mut Stage) {
    if self.is_empty() {
      return;
    }
    stage.primary.hidden = self.track_hidden("primary", stage.primary.hidden);
    for t in &mut stage.tracks {
      t.hidden = self.track_hidden(&t.id, t.hidden);
      if !self.preview.placements.is_empty() && self.solo_tracks.is_empty() {
        for p in &mut t.placements {
          p.surface.hidden = self.placement_hidden(p);
        }
      }
    }
  }
}

impl Review {
  pub(in crate::review) fn primary_hidden_in_monitor(&self) -> bool {
    self.tape.recipe.scene.as_deref().is_some_and(|s| {
      self
        .layer_filter()
        .track_hidden("primary", s.primary.hidden)
    })
  }

  pub(in crate::review) fn layer_filter(&self) -> &LayerFilter {
    let filter = &self.tape.layers.filter;
    if filter.is_empty()
      || self.preview.is_none()
      || self.monitor_view() != crate::render::View::Program
      || self.comparison.active()
      || self.comparing_versions()
      || self.layer_comparison().is_some()
      || self.output_comparison().is_some()
      || self.tape.recipe.scene.is_none()
    {
      return &UNFILTERED;
    }
    filter
  }

  pub(in crate::review) fn visibility_preview(&self) -> &PreviewVisibility {
    let filter = self.layer_filter();
    if filter.solo_tracks.is_empty() {
      &filter.preview
    } else {
      &UNFILTERED.preview
    }
  }

  pub(in crate::review) fn validate_visibility_preview(
    &self,
    preview: &PreviewVisibility,
  ) -> Result<(), String> {
    if !self.can_solo() {
      return Err(
        "Open a single sequence and release the source preview before checking visibility.".into(),
      );
    }
    let stage = self
      .tape
      .recipe
      .scene
      .as_deref()
      .ok_or("Open a composition to preview visibility.")?;
    preview.validate(stage)
  }

  pub(in crate::review) fn set_visibility_preview(
    &mut self,
    mut preview: PreviewVisibility,
    cx: &mut Context<Self>,
  ) {
    preview.refresh(self.tape.recipe.scene.as_deref());
    self.tape.layers.confirm_visibility = false;
    if preview == *self.visibility_preview() && self.tape.layers.filter.preview == preview {
      cx.notify();
      return;
    }
    self.clear_layer_pair();
    self.tape.output_comparison = None;
    self.tape.layers.picker = Default::default();
    self.tape.layers.move_id = None;
    self.tape.layers.filter = LayerFilter {
      preview,
      ..Default::default()
    };
    self.switch_monitor(crate::render::View::Program, cx);
  }
}
