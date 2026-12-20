//! Persist navigation separately from the contents of a sequence. Reopening
//! a tab uses its current working head, never a history operation.
use super::*;
use crate::render::View;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "page", rename_all = "snake_case")]
enum Page {
  Clips,
  Files,
  Sequence { sequence_id: String },
  Comparison { comparison: drafts::SavedComparison },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Panels {
  media_pool: bool,
  inspector: bool,
  prefer_inspector: bool,
  viewer_markers: bool,
}

impl Panels {
  fn capture(panels: &workspace::Panels) -> Self {
    Self {
      media_pool: panels.pool,
      inspector: panels.inspector,
      prefer_inspector: panels.prefer_inspector,
      viewer_markers: panels.viewer.markers,
    }
  }

  fn restore(self, panels: &mut workspace::Panels) {
    panels.pool = self.media_pool;
    panels.inspector = self.inspector;
    panels.prefer_inspector = self.prefer_inspector;
    panels.viewer.markers = self.viewer_markers;
  }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Bookmark {
  pub(super) position: u64,
  pub(super) monitor: View,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Workspace {
  // Several manifests can share a clip folder. Never cross their timelines
  // or version numbers, and do not store the absolute manifest path.
  project_key: Option<String>,
  #[serde(flatten)]
  page: Page,
  files: files::FileWorkspace,
  positions_ms: BTreeMap<String, u64>,
  #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
  monitors: BTreeMap<String, View>,
  #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
  sequence_views: BTreeMap<String, studio::observer::Settings>,
  #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
  layer_views: BTreeMap<String, scene::LayerBookmark>,
  #[serde(default)]
  clip_monitor: View,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  source_viewer: Option<source_viewer::SavedSource>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  assets: Option<assets::SavedAssets>,
  selected_version: Option<u64>,
  reference_version: Option<u64>,
  library_panels: Panels,
  sequence_panels: Panels,
  pool_mode: studio::PoolMode,
  pool_scope: studio::Scope,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  storyboard: Option<studio::SavedBoard>,
  grid_columns: grid::Columns,
  inspector_section: studio::Section,
  hide_curves: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  timeline_collapsed: bool,
}

impl Review {
  fn project_key(&self) -> Option<String> {
    let path = &self.project.as_ref()?.path;
    Some(control::hex(
      Sha256::new().chain_update(path.as_os_str().as_encoded_bytes()),
    ))
  }

  pub(crate) fn queue_workspace(&mut self, saved: Workspace) -> bool {
    if self.project_key() != saved.project_key {
      return false;
    }
    // The first library load may be parked before its decoder is ready.
    self.prepare_monitor_view(saved.clip_monitor);
    self.resume_workspace = Some(saved);
    true
  }

  pub(super) fn viewer_page(&self) -> &'static str {
    if self.files.active() {
      "files"
    } else if self.preview.is_none() {
      "clips"
    } else if self.tape.sequence_id.is_some() && !self.comparing_versions() {
      "sequence"
    } else {
      "preview"
    }
  }

  pub(super) fn resume_source_ms(&self) -> u64 {
    self
      .active_play_around()
      .map_or(self.snapshot.source_ms, |p| p.anchor_ms)
  }

  pub(super) fn resume_timeline_ms(&self) -> u64 {
    self
      .active_play_around()
      .map_or_else(|| self.tape_position(), |p| p.anchor_ms)
  }

  pub(crate) fn parked_clip_position(&self) -> Option<(&str, u64)> {
    if let Some(saved) = self.parked_clips() {
      let (index, at) = saved.clip_cursor()?;
      return Some((&self.library.clips.get(index)?.segment_id, at));
    }
    self.resume_position()
  }

  pub(super) fn current_bookmark(&self) -> Bookmark {
    Bookmark {
      position: self.resume_timeline_ms(),
      monitor: self.resume_monitor_view(),
    }
  }

  // The switcher returns to the tab as it is, including a historical preview.
  pub(super) fn tab_bookmark(&self, id: &str) -> Option<Bookmark> {
    if self.tape.sequence_id.as_deref() == Some(id) && !self.comparing_versions() {
      return Some(self.current_bookmark());
    }
    self
      .tabs
      .get(id)
      .map(|tab| tab.bookmark)
      .or_else(|| self.sequence_bookmarks.get(id).copied())
  }

  // A relaunch opens the working cut, so both fields must come from that cut.
  pub(super) fn working_bookmark(&self, id: &str) -> Option<Bookmark> {
    if self.tape.sequence_id.as_deref() == Some(id) && !self.comparing_versions() {
      return Some(
        self
          .tape
          .preview_return
          .as_ref()
          .map_or_else(|| self.current_bookmark(), |saved| saved.bookmark),
      );
    }
    self
      .tabs
      .get(id)
      .map(projects::Tab::working_bookmark)
      .or_else(|| self.sequence_bookmarks.get(id).copied())
  }

  pub(crate) fn workspace_snapshot(&self, cx: &App) -> Option<Workspace> {
    if self.loading
      || self.load_error.is_some()
      || self.scrub.is_some()
      || self.dragging_wipe()
      || self.source_viewer_dragging()
      || self.jog.is_some()
      || self.preview_drag.is_some()
      || self.source_viewer_pending()
      || (self.assets.open() && self.assets.pending())
      || self.tape.dragging()
      || self.tape.handoff_pending()
      || self.snapshot.seeking
      || !self.snapshot.ready
      || self.comparison.active()
      || self.tape.pair_pass().is_some()
      || self.drafts.blocks_navigation()
    {
      return None;
    }
    let page = if self.comparison_outdated() {
      Page::Sequence {
        sequence_id: self.comparison_origin()?.into(),
      }
    } else if let Some(comparison) = self.saved_comparison() {
      Page::Comparison { comparison }
    } else if self.files.active() {
      Page::Files
    } else if self.preview.is_some() {
      Page::Sequence {
        sequence_id: self.tape.sequence_id.clone()?,
      }
    } else {
      Page::Clips
    };
    let mut layer_views = BTreeMap::new();
    let mut positions_ms = BTreeMap::new();
    let mut monitors = BTreeMap::new();
    for s in self.project.iter().flat_map(|p| &p.sequences) {
      if let Some(saved) = self.working_bookmark(&s.sequence_id) {
        let id = &s.sequence_id;
        let current = if self.tape.sequence_id.as_ref() == Some(id) && !self.comparing_versions() {
          Some(&self.tape)
        } else {
          self.tabs.get(id).map(|tab| &tab.tape)
        };
        let layers = match current {
          Some(tape) => tape.working_layer_view(),
          None => self.layer_bookmarks.get(id).cloned(),
        };
        if let Some(view) = layers {
          layer_views.insert(id.clone(), view);
        }
        positions_ms.insert(s.sequence_id.clone(), saved.position);
        if saved.monitor != View::Program {
          monitors.insert(s.sequence_id.clone(), saved.monitor);
        }
      }
    }
    let clip_monitor = self
      .parked_clips()
      .map_or_else(|| self.resume_monitor_view(), |saved| saved.monitor);
    let (selected_version, reference_version) = self.drafts.saved_selection();
    Some(Workspace {
      project_key: self.project_key(),
      page,
      files: self.file_workspace(),
      positions_ms,
      layer_views,
      monitors,
      sequence_views: self.studio.views.clone(),
      clip_monitor,
      source_viewer: self.saved_source_viewer(),
      assets: self.assets.bookmark(),
      selected_version,
      reference_version,
      library_panels: Panels::capture(&self.panels),
      sequence_panels: Panels::capture(&self.studio.panels),
      pool_mode: self.studio.pool_mode,
      pool_scope: self.studio.scope,
      storyboard: self.saved_board(cx),
      grid_columns: self.studio.grid_columns,
      inspector_section: self.studio.section,
      hide_curves: self.studio.hide_curves,
      timeline_collapsed: self.studio.timeline_collapsed,
    })
  }

  pub(super) fn open_start_page(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
    let default = self.project_start.take();
    let Some(saved) = self.resume_workspace.take() else {
      return match default {
        Some(id) => self.open_sequence(&id, false, cx),
        None => Ok(()),
      };
    };
    self
      .drafts
      .restore_selection(saved.selected_version, saved.reference_version);
    self.studio.pool_mode = saved.pool_mode;
    self.studio.scope = saved.pool_scope;
    self.studio.grid_columns = saved.grid_columns;
    self.studio.section = saved.inspector_section;
    self.layer_bookmarks = saved.layer_views;
    self.studio.views = saved.sequence_views;
    // Older sessions only recorded the shot section. Honor an explicit
    // selection when the first layered tab opens after an upgrade.
    if let Page::Sequence { sequence_id } = &saved.page
      && saved.inspector_section != studio::Section::Overview
    {
      self.layer_bookmarks.entry(sequence_id.clone()).or_default();
    }
    self.studio.hide_curves = saved.hide_curves;
    self.studio.timeline_collapsed = saved.timeline_collapsed;
    self.resume_source = saved.source_viewer;
    saved.sequence_panels.restore(&mut self.studio.panels);
    let recording = self.restore_file_workspace(saved.files);
    for s in self.project.iter().flat_map(|p| &p.sequences) {
      if let Some(&ms) = saved.positions_ms.get(&s.sequence_id) {
        let monitor = saved
          .monitors
          .get(&s.sequence_id)
          .copied()
          .unwrap_or_default();
        self.sequence_bookmarks.insert(
          s.sequence_id.clone(),
          Bookmark {
            position: ms,
            monitor,
          },
        );
      }
    }
    let result = match saved.page {
      Page::Comparison { comparison } => self.resume_comparison(comparison, cx),
      Page::Files if recording => self.open_files(None, cx),
      Page::Sequence { sequence_id }
        if self
          .project
          .as_ref()
          .is_some_and(|p| p.sequences.iter().any(|s| s.sequence_id == sequence_id)) =>
      {
        self.open_sequence(&sequence_id, false, cx)
      }
      // A removed sequence or offline file must not open an unrelated edit.
      _ => Ok(()),
    };
    if result.is_ok() {
      if let Some(board) = saved.storyboard {
        self.restore_board(board, cx);
      }
      if let Some(assets) = saved.assets {
        self.restore_assets(assets, cx);
      }
    }
    saved.library_panels.restore(&mut self.panels);
    result
  }
}
