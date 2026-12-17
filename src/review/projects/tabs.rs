//! A tab owns editing decisions, a paused position and a monitor mode. Video surfaces,
//! playback workers and the source library stay with the window.
use super::*;
use std::mem;

#[derive(Default)]
pub(in crate::review) struct Tab {
  pub(in crate::review) tape: tape::SourceTape,
  pub(in crate::review) music: music::Music,
  pub(in crate::review) bookmark: resume::Bookmark,
  pub(in crate::review) version: Option<u64>,
  pub(in crate::review) comparison: tape::Comparison,
}

impl Tab {
  pub(in crate::review) fn working_bookmark(&self) -> resume::Bookmark {
    self.tape.preview_return.as_deref().unwrap_or(self).bookmark
  }

  pub(in crate::review) fn changed(&self) -> bool {
    self.tape.order_changed()
      || self.comparison.adjusted()
      || self.music.changed_since(self.tape.baseline_music.as_ref())
  }
}

impl Review {
  pub(in crate::review) fn has_draft(&self, id: &str) -> bool {
    self.drafts.book.dirty(id)
      || self.parked_head(id).is_some_and(Tab::changed)
      || (self.tape.sequence_id.as_deref() == Some(id)
        && !self.comparing_versions()
        && (self.sequence_changed() || self.comparison.adjusted()))
      || self
        .tabs
        .get(id)
        .is_some_and(|tab| tab.tape.historical.is_some() && tab.changed())
  }

  pub(in crate::review) fn draft_ids(&self) -> Vec<&str> {
    self
      .project
      .iter()
      .flat_map(|p| &p.sequences)
      .map(|s| s.sequence_id.as_str())
      .filter(|id| self.has_draft(id))
      .collect()
  }

  pub(in crate::review) fn check_reset(&self) -> Result<(), String> {
    if self.files.saving() {
      return Err("Wait for the new clip before reloading the library.".into());
    }
    if self.drafts.busy() {
      return Err("Wait for the edit operation to finish.".into());
    }
    if !self.draft_ids().is_empty() {
      return Err("Save or discard the marked drafts before reloading the project.".into());
    }
    Ok(())
  }

  // Opening a historical edit for writing must never shadow a draft that
  // belongs to the same named sequence. Reading it in A/B is still safe.
  pub(in crate::review) fn release_tab(&mut self, id: &str) -> Result<(), String> {
    if self.drafts.saving_tab(id) {
      return Err("Wait for the edit operation to finish.".into());
    }
    if self.has_draft(id) {
      return Err("Save or discard this sequence's draft before replacing it.".into());
    }
    self.close_tab(id);
    Ok(())
  }

  fn remember_tab(&mut self, id: String, tab: &Tab) {
    if let Some(view) = tab.tape.working_layer_view() {
      self.layer_bookmarks.insert(id.clone(), view);
    }
    self.sequence_bookmarks.insert(id, tab.working_bookmark());
  }

  pub(in crate::review) fn close_tab(&mut self, id: &str) {
    if let Some(tab) = self.tabs.remove(id) {
      self.remember_tab(id.into(), &tab)
    }
  }

  pub(in crate::review) fn close_tabs(&mut self) {
    for (id, tab) in mem::take(&mut self.tabs) {
      self.remember_tab(id, &tab)
    }
  }

  pub(in crate::review) fn can_park_tab(&self) -> bool {
    !self.comparing_versions()
      && self
        .tape
        .sequence_id
        .as_deref()
        .is_some_and(|id| self.sequence(id).is_ok())
  }

  pub(in crate::review) fn park_tab(&mut self) {
    if !self.can_park_tab() {
      return;
    }
    if let Some(id) = self.tape.sequence_id.clone() {
      let tab = self.take_active_tab();
      debug_assert!(!self.tabs.contains_key(&id));
      self.tabs.insert(id, tab);
    }
  }

  pub(in crate::review) fn take_active_tab(&mut self) -> Tab {
    let bookmark = self.current_bookmark();
    self.music.pause();
    self.tape.park();
    self.tape.dismiss_exit();
    // Unadjusted Compare is just a view. A proposed edge is part of the draft.
    let comparison = if self.comparison.adjusted() {
      mem::take(&mut self.comparison)
    } else {
      tape::Comparison::default()
    };
    Tab {
      tape: mem::take(&mut self.tape),
      music: mem::take(&mut self.music),
      version: self.preview.as_ref().and_then(|p| p.version),
      bookmark,
      comparison,
    }
  }

  pub(in crate::review) fn show_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
    if self.tape.sequence_id != tab.tape.sequence_id {
      self.leave_track_lookup(cx);
      if self.can_park_tab() {
        self.tape.layers.pool_query = (self.studio.scope == studio::Scope::Layers
          && self.studio.pool_mode != studio::PoolMode::Index)
          .then(|| self.pool_search.read(cx).text().to_owned());
      }
      self.park_tab();
    }
    let rows = tab.tape.keys().collect();
    if let Some(saved) = &mut self.preview {
      saved.version = tab.version;
      self.music.pause();
      self.versions = None;
      self.visible = rows;
      self.selected = None;
    } else {
      self.park_review(rows, tab.version, cx);
      self.park_sequence_music();
    }
    self.drafts.clear_copy();
    self.drafts.error = None;
    self.tape = tab.tape;
    // A search for a pin or a layer number has no meaning on a V1 cut.
    // Park it with the composition and let the cut show its shots.
    if self.studio.pool_mode != studio::PoolMode::Index {
      let layered = self
        .tape
        .recipe
        .scene
        .as_ref()
        .is_some_and(|s| s.entries().next().is_some());
      if layered && let Some(q) = self.tape.layers.pool_query.take() {
        self.studio.set_pool_scope(studio::Scope::Layers);
        self.pool_search.update(cx, |s, cx| s.set_text(q, cx));
        self.studio.pool_focus.set(None);
      } else if !layered && self.studio.scope == studio::Scope::Layers {
        self.studio.set_pool_scope(studio::Scope::InCut);
        self.pool_search.update(cx, |s, cx| s.clear(cx));
        self.studio.pool_focus.set(None);
      }
    }
    self.music = tab.music;
    self.prepare_monitor_view(tab.bookmark.monitor);
    if tab.comparison.active() {
      self.restore_comparison(tab.comparison, cx);
    } else {
      self.seek_tape(tab.bookmark.position, 0., cx);
    }
    self.sync_music(cx);
  }

  // A track lookup is scoped to the current sequence, even if two
  // sequences happen to use the same track ID.
  fn leave_track_lookup(&mut self, cx: &mut Context<Self>) {
    if self.browsed_track().is_some() {
      let _ = self.restore_pool_page(cx);
    }
  }

  pub(in crate::review) fn show_library(&mut self, cx: &mut Context<Self>) {
    self.leave_track_lookup(cx);
    if let Some(saved) = self.take_file_return(cx) {
      self.restore_review(saved, cx);
      return;
    }
    self.park_tab();
    self.return_to_review(cx);
    self.drafts.error = None;
  }
}
