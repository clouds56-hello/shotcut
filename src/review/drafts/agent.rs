use super::*;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
  Edit(Action),
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
  List {},
  Picks {},
  Select {
    version: u64,
    reference: Option<u64>,
  },
  Open {
    version: u64,
  },
  Compare {
    a: u64,
    b: u64,
  },
  CompareTimeline {
    reference: Option<u64>,
    #[serde(default, deserialize_with = "revision_number")]
    reference_revision: Option<u64>,
    reference_sequence: Option<String>,
  },
  CancelCompare {},
  Changes {},
  LocateChange {
    comparison_id: String,
    index: usize,
    side: versions::Side,
    #[serde(default)]
    same_time: bool,
  },
  Switch(versions::agent::Switch),
  EditActive {},
  Save {},
  Export {},
  KeepEditing {},
  Return {},
  Discard {},
}

fn revision_number<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<u64>, D::Error> {
  std::num::NonZeroU64::deserialize(input).map(|n| Some(n.get()))
}

impl Drafts {
  fn version_index(&self, version: u64) -> Result<usize, String> {
    self
      .versions
      .binary_search(&version)
      .map_err(|_| format!("Saved edit v{version} is unavailable."))
  }
}

fn edit_error(message: &str) -> &str {
  if message.contains(['/', '\\']) {
    "Could not complete the edit operation. Check the saved version and its media."
  } else {
    message
  }
}

impl Review {
  pub(in crate::review) fn agent_edit_state(&self) -> Value {
    let mode = if self.comparing_versions() {
      "compare"
    } else if self.preview.is_some() {
      "sequence"
    } else {
      "review"
    };
    let reference = self
      .drafts
      .reference_index()
      .map(|i| self.drafts.versions[i]);
    let (timeline_reference, timeline_reference_revision) = self.timeline_references();
    let can_export = self.can_save_edit();
    let can_save =
      can_export && !self.comparing_versions() && !self.notes.composing() && !self.notes.saving();
    json!({
      "mode": mode,
      "history":self.tape.sequence_id.as_deref().map(|id|self.drafts.book.state(id)),
      "preview_revision":self.tape.historical,"history_panel":self.history_panel_open(),
      "displayed_revision":self.displayed_revision(),
      "sequence_id":self.tape.sequence_id,
      "versions": self.drafts.versions,
      "selected_version": self.drafts.selected(),
      "selected_sequence": self.drafts.selected().and_then(|v| self.drafts.owner(v)),
      "reference_version": reference,
      "reference_sequence": reference.and_then(|v| self.drafts.owner(v)),
      "current_version": self.preview.as_ref().and_then(|p| p.version),
      "timeline_reference": timeline_reference,
      "timeline_reference_revision": timeline_reference_revision,
      "comparison_outdated": self.comparison_outdated(),
      "comparison": self.agent_version_state(),
      "draft_sequences":self.draft_ids(),
      "pending": self.drafts.busy(),
      "exit_pending": self.tape.order_exit_pending(),
      "error": self.drafts.error.as_deref().map(edit_error),
      "order_changed": self.tape.order_changed(),
      "music_changed": self.sequence_music_changed(),
      "cut_adjusted": self.comparison.adjusted(),
      "can_trim": self.can_trim(),
      "can_apply_cut": self.can_apply_cut(),
      "can_undo": self.can_revisit_order(false),
      "can_redo": self.can_revisit_order(true),
      "can_export": can_export,
      "can_save": can_save,
    })
  }

  pub(in crate::review) fn agent_edit(
    &mut self,
    parked: Option<&str>,
    args: Value,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<Value, String> {
    let Request::Edit(action) = serde_json::from_value(args)
      .map_err(|_| "Invalid edit request. Check the action and its fields.")?;
    if let Some(id) = parked {
      let tab = &self.tabs[id];
      if self.drafts.busy() || tab.comparison.active() {
        return Err("Finish the target edit or cut adjustment first.".into());
      }
      let edit = Edit::capture(
        &self.library.clips,
        &tab.tape,
        tab.tape.shots(),
        None,
        tab.bookmark.position,
        tab.music.settings()?,
        tab.version,
      )?;
      return match action {
        Action::Save {} => {
          self.write_version(edit, false, cx);
          if let Some(message) = &self.drafts.error {
            return Err(edit_error(message).to_owned());
          }
          Ok(json!({"sequence_id":id,"pending":self.drafts.busy()}))
        }
        Action::Export {} => serde_json::from_str(&edit.clipboard_json()?)
          .map_err(|_| "Could not export this edit.".into()),
        _ => Err("Unsupported background edit action.".into()),
      };
    }
    match action {
      Action::List {} => {
        let mut state = self.agent_edit_state();
        state["version_sequences"] = json!(self.drafts.owners);
        return Ok(state);
      }
      Action::Changes {} => return self.comparison_changes(),
      Action::CancelCompare {} => {
        if !self.cancel_version_load(cx) {
          return Err("No version comparison is loading.".into());
        }
      }
      _ if self.loading || self.drafts.busy() => {
        return Err("Wait for the clip folder or edit operation to finish.".into());
      }
      _ if self.scrub.is_some() || self.tape.dragging() => {
        return Err("Finish dragging before changing the sequence.".into());
      }
      Action::Export {} => {
        if !self.can_save_edit() {
          return Err("Open a sequence and wait for its cut and music to load.".into());
        }
        // Reuse the public handoff format. Serializing Edit directly would
        // expose private metadata and the full music path.
        let json = self
          .capture_edit()
          .and_then(|edit| edit.clipboard_json())
          .map_err(|message| edit_error(&message).to_owned())?;
        return serde_json::from_str(&json).map_err(|_| "Could not export this edit.".into());
      }
      _ if self.notes.composing() || self.notes.saving() => {
        return Err("Finish the current review note first.".into());
      }
      Action::Picks {} => {
        if !self.can_play_picks() || self.music.loading() {
          return Err("Start in review with a playable source and at least one saved pick.".into());
        }
        self.focus_player(window, cx);
        self.drafts.error = None;
        self.park_review(self.picked_indices(), None, cx);
        self.tape.rebuild(&self.library.clips, &self.visible);
        self.seek_tape(0, 0., cx);
      }
      Action::Open { .. } | Action::Compare { .. } if !self.can_open_edit() => {
        return Err(
          "Start in review with a saved edit and wait for media and flags to load.".into(),
        );
      }
      Action::Select { version, reference } => {
        if self.preview.is_some() {
          return Err("Select saved edits in Clips.".into());
        }
        if reference == Some(version) {
          return Err("Choose two different saved versions.".into());
        }
        let selected = self.drafts.version_index(version)?;
        let reference = reference
          .map(|v| self.drafts.version_index(v))
          .transpose()?;
        self.drafts.select_version(selected);
        self.drafts.reference = reference;
        self.drafts.error = None;
        cx.notify();
      }
      Action::Open { version } => {
        let index = self.drafts.version_index(version)?;
        self.drafts.select_version(index);
        self.open_edit(window, cx);
      }
      Action::Compare { a, b } => {
        if a == b {
          return Err("Choose two different saved versions.".into());
        }
        let reference = self.drafts.version_index(a)?;
        let selected = self.drafts.version_index(b)?;
        self.drafts.select_version(selected);
        self.drafts.reference = Some(reference);
        self.compare_versions(window, cx);
      }
      Action::CompareTimeline {
        reference,
        reference_revision,
        reference_sequence,
      } => {
        use versions::Choice;
        let choice = match (reference, reference_revision, reference_sequence) {
          (Some(v), None, None) => Choice::Version(v),
          (None, Some(r), None) => Choice::Revision(r),
          (None, None, None) => Choice::Automatic,
          (None, revision, Some(id)) => Choice::Sequence(id, revision),
          _ => return Err("Choose a saved version or a sequence revision.".into()),
        };
        self.compare_timeline(choice, window, cx)?;
      }
      Action::LocateChange {
        comparison_id,
        index,
        side,
        same_time,
      } => {
        self.locate_change(&comparison_id, index, side, same_time, cx)?;
      }
      Action::Switch(request) => self.agent_switch_version(request, cx)?,
      Action::EditActive {} => {
        if !self.comparing_versions() {
          return Err("Open an A/B comparison first.".into());
        }
        if self.comparison_origin().is_some() {
          self.return_to_timeline(true, cx)?;
        } else {
          self.edit_active_version(cx);
        }
      }
      Action::Save {} => {
        if self.comparing_versions() {
          return Err("Use edit_active before saving the active version.".into());
        }
        if !self.can_save_edit() {
          return Err("Open a sequence and wait for its cut and music to load.".into());
        }
        self.save_edit(window, cx);
        if let Some(error) = &self.drafts.error {
          return Err(edit_error(error).to_owned());
        }
      }
      Action::KeepEditing {} => self.keep_editing(cx)?,
      Action::Return {} | Action::Discard {} => {
        if self.comparing_versions() && matches!(action, Action::Discard {}) {
          return Err("A comparison is read-only. Use return to leave it.".into());
        }
        if self.comparison_origin().is_some() {
          self.return_to_timeline(false, cx)?;
          return Ok(self.agent_edit_state());
        }
        if self.preview.is_none() {
          return Err("The viewer is already in review.".into());
        }
        if matches!(action, Action::Return {})
          && self.tape.sequence_id.is_some()
          && self.music.loading()
        {
          return Err("Wait for the soundtrack to load or use discard explicitly.".into());
        }
        if matches!(action, Action::Return {})
          && (self.sequence_changed() || self.comparison.adjusted())
        {
          return Err("Unsaved sequence changes. Save first or use discard explicitly.".into());
        }
        if matches!(action, Action::Return {})
          && self.comparison.active()
          && self.comparison.proposed().is_none()
        {
          return Err("Wait for the proposed cut to settle or use discard explicitly.".into());
        }
        if matches!(action, Action::Discard {}) && !self.discard_history(cx) {
          return Err("Could not discard the draft.".into());
        }
        self.return_to_review(cx);
      }
    }
    Ok(self.agent_edit_state())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn edit_fields_are_strict_and_specific_to_each_action() {
    for request in [
      json!({"op":"edit","action":"list"}),
      json!({"op":"edit","action":"compare","a":1,"b":7}),
      json!({"op":"edit","action":"compare_timeline","reference":1}),
      json!({"op":"edit","action":"compare_timeline","reference_revision":15}),
      json!({"op":"edit","action":"compare_timeline","reference_sequence":"reference"}),
      json!({"op":"edit","action":"compare_timeline","reference_sequence":"reference","reference_revision":1}),
      json!({"op":"edit","action":"compare_timeline"}),
      json!({"op":"edit","action":"switch","side":"a","matching":"source"}),
      json!({"op":"edit","action":"switch","side":"b"}),
      json!({"op":"edit","action":"edit_active"}),
      json!({"op":"edit","action":"discard"}),
    ] {
      assert!(serde_json::from_value::<Request>(request).is_ok());
    }
    for request in [
      json!({"op":"other","action":"list"}),
      json!({"op":"edit","action":"save","version":1}),
      json!({"op":"edit","action":"return","discard":true}),
      json!({"op":"edit","action":"open","version":-1}),
      json!({"op":"edit","action":"compare","a":1}),
      json!({"op":"edit","action":"compare_timeline","b":1}),
      json!({"op":"edit","action":"compare_timeline","reference_revision":null}),
      json!({"op":"edit","action":"compare_timeline","reference_revision":0}),
      json!({"op":"edit","action":"switch","side":"c"}),
      json!({"op":"edit","action":"switch","side":"a","matching":"nearest"}),
      json!({"op":"edit","action":"switch","side":"b","play":true}),
    ] {
      assert!(serde_json::from_value::<Request>(request).is_err());
    }
  }

  #[test]
  fn versions_are_resolved_by_number_even_after_deletions() {
    let mut drafts = Drafts::default();
    drafts.versions.extend([1, 4, 8]);
    assert_eq!(drafts.version_index(4), Ok(1));
    assert!(drafts.version_index(2).is_err());
    assert!(drafts.version_index(0).is_err());
  }

  #[test]
  fn control_errors_omit_file_locations() {
    assert_eq!(edit_error("No saved edits."), "No saved edits.");
    assert!(!edit_error("Unavailable: private/track.wav").contains("private"));
  }
}
