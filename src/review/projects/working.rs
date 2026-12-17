//! A history preview and its working sequence share an ID. The preview
//! owns the screen. Explicit sequence requests address its return tab.
use super::*;

impl Review {
  fn sequence_tab_tape(&self, id: &str) -> Option<&tape::SourceTape> {
    if let Some(tab) = self.tabs.get(id) {
      return Some(&tab.tape);
    }
    (self.tape.sequence_id.as_deref() == Some(id) && !self.comparing_versions())
      .then_some(&self.tape)
  }

  pub(in crate::review) fn tab_revision(&self, id: &str) -> Option<u64> {
    self.sequence_tab_tape(id)?.historical
  }

  pub(in crate::review) fn reviewing_revision(&self, id: &str) -> bool {
    self.tab_revision(id).is_some() && self.drafts.book.contains(id)
  }

  pub(in crate::review) fn parked_heads(&self) -> impl Iterator<Item = (&str, &Tab)> {
    let parked = self.tabs.iter().filter_map(|(id, tab)| {
      let head = if tab.tape.historical.is_some() {
        tab.tape.preview_return.as_deref()?
      } else {
        tab
      };
      Some((id.as_str(), head))
    });
    let active = self
      .tape
      .sequence_id
      .as_deref()
      .zip(self.tape.preview_return.as_deref());
    parked.chain(active)
  }

  pub(in crate::review) fn parked_head(&self, id: &str) -> Option<&Tab> {
    let tape = self.sequence_tab_tape(id)?;
    if tape.historical.is_some() {
      tape.preview_return.as_deref()
    } else {
      self.tabs.get(id)
    }
  }

  pub(super) fn working_tape(&self, id: &str) -> Option<&tape::SourceTape> {
    let tape = self.sequence_tab_tape(id)?;
    match tape.historical {
      Some(_) => Some(&tape.preview_return.as_ref()?.tape),
      None => Some(tape),
    }
  }

  // Prepare both sides during the initial open, including the audio
  // decoder. If a source on the head cannot be resolved, the historical
  // revision is still viewable. A targeted request will report the error.
  pub(in crate::review) fn prepare_review_head(&mut self, id: &str, cx: &mut Context<Self>) {
    let _ = self.ensure_review_head(id, cx);
  }

  // A revision opened directly from the library may have no suspended
  // working tab. Resolve the head before changing ownership of either tab.
  pub(in crate::review) fn ensure_review_head(
    &mut self,
    id: &str,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if !self.reviewing_revision(id) || self.parked_head(id).is_some() {
      return Ok(());
    }
    let (edit, version) = self.latest_edit(id).ok_or("Working cut unavailable.")?;
    let resolved = edit.resolve(&self.library.clips)?;
    let music = edit.music.clone();
    let bookmark = self.sequence_bookmarks.get(id).copied();
    let preview = self.tabs.remove(id);
    self.install_sequence(id, resolved, music, version, true, cx);
    let mut head = self.tabs.remove(id).expect("installed working sequence");
    if let Some(saved) = bookmark {
      head.bookmark = saved;
      head.bookmark.position = saved.position.min(head.tape.duration());
    }
    if self.drafts.book.dirty(id) {
      head.tape.mark_new_sequence();
    }
    self.put_back_preview(id, preview, head, true);
    Ok(())
  }

  // Use the regular parked editing path for one synchronous request,
  // including its history write. Only data operations can enter this
  // scope. Restore the preview before constructing the response or
  // returning any error. No player, bookmark or undo state is copied.
  pub(in crate::review) fn with_working_tab<R>(
    &mut self,
    id: Option<&str>,
    cx: &mut Context<Self>,
    run: impl FnOnce(&mut Self, &mut Context<Self>) -> R,
  ) -> R {
    let Some(id) = id.filter(|id| self.reviewing_revision(id)) else {
      return run(self, cx);
    };
    let parked = self.tabs.contains_key(id).then_some(id);
    let Some(head) = self.edit_tape_mut(parked).1.preview_return.take() else {
      return run(self, cx);
    };
    let before = self.drafts.book.head_revision(id);
    let preview = self.tabs.insert(id.into(), *head);
    let result = run(self, cx);
    let head = self.tabs.remove(id).expect("working tab stays open");
    self.put_back_preview(
      id,
      preview,
      head,
      before != self.drafts.book.head_revision(id),
    );
    result
  }

  fn put_back_preview(&mut self, id: &str, preview: Option<Tab>, head: Tab, changed: bool) {
    let tape = if let Some(tab) = preview {
      &mut self.tabs.entry(id.to_owned()).or_insert(tab).tape
    } else {
      &mut self.tape
    };
    tape.preview_return = Some(Box::new(head));
    if changed {
      tape.preview_layer_changes();
    }
  }
}
