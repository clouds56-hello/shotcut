//! Persist navigation separately from the contents of a sequence. Reopening
//! a tab uses its current working head, never a history operation.
use super::*;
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Workspace {
  // Several manifests can share a clip folder. Never cross their timelines
  // or version numbers, and do not store the absolute manifest path.
  project_key: Option<String>,
  #[serde(flatten)]
  page: Page,
  files: files::FileWorkspace,
  positions_ms: BTreeMap<String, u64>,
  selected_version: Option<u64>,
  reference_version: Option<u64>,
  library_panels: Panels,
  sequence_panels: Panels,
  pool_mode: studio::PoolMode,
  pool_scope: studio::Scope,
  grid_columns: grid::Columns,
  inspector_section: studio::Section,
  hide_curves: bool,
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
    let parked = self
      .files
      .before_review()
      .or(self.preview.as_ref())
      .or_else(|| self.files.saved_review());
    if let Some(saved) = parked {
      let (index, at) = saved.clip_cursor()?;
      return Some((&self.library.clips.get(index)?.segment_id, at));
    }
    self.resume_position()
  }

  pub(super) fn sequence_resume_ms(&self, id: &str) -> Option<u64> {
    if self.tape.sequence_id.as_deref() == Some(id) && !self.comparing_versions() {
      return Some(
        self
          .tape
          .preview_return
          .as_ref()
          .map_or_else(|| self.resume_timeline_ms(), |tab| tab.position),
      );
    }
    if let Some(tab) = self.tabs.get(id) {
      return Some(tab.tape.preview_return.as_deref().unwrap_or(tab).position);
    }
    self.sequence_positions.get(id).copied()
  }

  pub(crate) fn workspace_snapshot(&self) -> Option<Workspace> {
    if self.loading
      || self.load_error.is_some()
      || self.scrub.is_some()
      || self.dragging_wipe()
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
    let page = if let Some(comparison) = self.saved_comparison() {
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
    let positions_ms = self
      .project
      .iter()
      .flat_map(|p| &p.sequences)
      .filter_map(|s| {
        let id = &s.sequence_id;
        Some((id.clone(), self.sequence_resume_ms(id)?))
      })
      .collect();
    let (selected_version, reference_version) = self.drafts.saved_selection();
    Some(Workspace {
      project_key: self.project_key(),
      page,
      files: self.file_workspace(),
      positions_ms,
      selected_version,
      reference_version,
      library_panels: Panels::capture(&self.panels),
      sequence_panels: Panels::capture(&self.studio.panels),
      pool_mode: self.studio.pool_mode,
      pool_scope: self.studio.scope,
      grid_columns: self.studio.grid_columns,
      inspector_section: self.studio.section,
      hide_curves: self.studio.hide_curves,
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
    self.studio.hide_curves = saved.hide_curves;
    saved.sequence_panels.restore(&mut self.studio.panels);
    let recording = self.restore_file_workspace(saved.files);
    for s in self.project.iter().flat_map(|p| &p.sequences) {
      if let Some(&ms) = saved.positions_ms.get(&s.sequence_id) {
        self.sequence_positions.insert(s.sequence_id.clone(), ms);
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
    saved.library_panels.restore(&mut self.panels);
    result
  }
}
