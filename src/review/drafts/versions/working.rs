//! Compare an immutable snapshot with a saved version or revision. The original tab
//! stays in the project so background edits still have a writable target.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub(super) struct Origin {
  pub(super) sequence_id: String,
  base_version: Option<u64>,
  pub(super) revision: Option<u64>,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(super) preview: bool,
}

// Keys are local to a tape and can change when a repeated clip is resolved
// in a different order. Compare the placement and its retained interval.
fn placements<'a>(
  tape: &'a tape::SourceTape,
  clips: &'a [Clip],
) -> impl Iterator<Item = (usize, &'a str, std::ops::Range<u64>)> {
  tape.shots().map(|(key, range)| {
    (
      tape.placements.source(key),
      tape.shot_name(clips, key),
      range,
    )
  })
}

impl Pair {
  pub(super) fn label(&self, editor: &Review, side: Side, compact: bool) -> String {
    let drafts = &editor.drafts;
    if let (Some(reference), Some(origin), Some(r)) = (
      &self.reference_sequence,
      &self.timeline,
      self.recorded(side),
    ) {
      let id = match side {
        Side::A => reference,
        Side::B => &origin.sequence_id,
      };
      let name = editor.sequence(id).map_or(id, |s| &s.name);
      return if compact {
        name.clone()
      } else {
        format!("{name} · r{r}")
      };
    }
    if self.reference_revision.is_some()
      && let Some(r) = self.recorded(side)
    {
      if compact {
        return format!("r{r}");
      }
      let sequence = self.timeline.as_ref().map_or("", |o| {
        editor
          .sequence(&o.sequence_id)
          .map_or(o.sequence_id.as_str(), |s| &s.name)
      });
      let save = self
        .number(side)
        .map_or_else(String::new, |n| format!(" · v{n}"));
      return format!("{sequence} · r{r}{save}");
    }
    if let Some(number) = self.number(side) {
      return if compact {
        format!("v{number}")
      } else {
        let owner = drafts.owner(number).and_then(|id| editor.sequence(id).ok());
        owner.map_or_else(
          || drafts.version_label(number),
          |s| format!("{} · v{number}", s.name),
        )
      };
    }
    match &self.timeline {
      Some(origin) if !compact => {
        let suffix = origin
          .revision
          .map_or_else(String::new, |r| format!(" r{r}"));
        let name = editor
          .sequence(&origin.sequence_id)
          .map_or(&origin.sequence_id, |s| &s.name);
        format!("{name} · Snapshot{suffix}")
      }
      _ => "Snapshot".into(),
    }
  }
}

impl Review {
  fn comparison_source(&self) -> Result<&str, String> {
    if !self.can_park_tab()
      || self.preview.is_none()
      || self.source_dir.is_none()
      || self.player.is_err()
    {
      return Err("Open a playable project timeline to compare it.".into());
    }
    if self.comparison.active() || self.tape.order_exit_pending() || self.drafts.busy() {
      return Err("Finish the current cut or pending operation before comparing.".into());
    }
    self.can_navigate_project()?;
    Ok(self.tape.sequence_id.as_deref().expect("project timeline"))
  }

  pub(super) fn timeline_pair(&self, choice: Choice) -> Result<Pair, String> {
    let id = self.comparison_source()?;
    let base_version = self.preview.as_ref().and_then(|preview| preview.version);
    let book = &self.drafts.book;
    let revision = self.tape.historical.or_else(|| book.head_revision(id));
    // A historical change can have a saved ancestor without being that save.
    let b = base_version.filter(|&v| {
      !self.sequence_changed()
        && if let Some(rev) = revision {
          book.by_version(v) == Some(rev)
        } else {
          !self.has_draft(id)
        }
    });
    let valid = |v| Some(v) != b && self.drafts.owner(v) == Some(id);
    let origin = Origin {
      sequence_id: id.into(),
      base_version,
      revision,
      preview: self.tape.historical.is_some(),
    };
    if let Choice::Sequence(reference, selected) = choice {
      if reference == id {
        return Err("Use a revision to compare the same timeline.".into());
      }
      self.sequence(&reference)?;
      let at = selected
        .or_else(|| book.head_revision(&reference))
        .ok_or("Choose a timeline with embedded history.")?;
      return Ok(Pair {
        a: book.revision_version(&reference, at)?,
        b,
        reference_sequence: Some(reference),
        reference_revision: Some(at),
        timeline: Some(origin),
      });
    }
    let from_revision = |r: u64| -> Result<Pair, String> {
      if Some(r) == revision {
        return Err("Choose a different revision of this timeline.".into());
      }
      let a = book.revision_version(id, r)?;
      Ok(Pair {
        a,
        b,
        reference_revision: Some(r),
        reference_sequence: None,
        timeline: Some(origin.clone()),
      })
    };
    if let Choice::Revision(rev) = choice {
      return from_revision(rev);
    }
    let a = if let Choice::Version(v) = choice {
      if !valid(v) {
        return Err("Choose a different saved version of this timeline.".into());
      }
      Some(v)
    } else {
      // Prefer the branch's checkpoint for an unsaved change, then the
      // preceding saved ancestor. Display numbers interleave sequences.
      base_version
        .filter(|&v| valid(v))
        .or_else(|| {
          revision
            .and_then(|rev| book.preceding_save(id, rev))
            .filter(|&v| valid(v))
        })
        .or_else(|| {
          self
            .drafts
            .versions
            .iter()
            .copied()
            .rev()
            .find(|&v| valid(v) && b.is_none_or(|n| v < n))
        })
        .or_else(|| self.drafts.versions.iter().copied().find(|&v| valid(v)))
    };
    // Sequences can already contain many edits before the first save.
    // Respect branch ancestry, even when adjacent IDs are unrelated.
    if a.is_none()
      && b.is_none()
      && let Some(parent) = revision.and_then(|r| book.parent(id, r))
    {
      return from_revision(parent);
    }
    let a = a.ok_or("No other saved version or earlier change to compare.")?;
    Ok(Pair {
      a: Some(a),
      b,
      reference_revision: None,
      reference_sequence: None,
      timeline: Some(origin),
    })
  }

  pub(super) fn comparison_snapshot(&self) -> Result<Edit, String> {
    // A resumed tab can still be opening its own copy of the same music.
    // Only its baseline restore is deterministic enough to use here.
    let music = if self.music.restoring(self.tape.baseline_music.as_ref()) {
      self.tape.baseline_music.clone()
    } else {
      self.music.settings()?
    };
    Edit::capture(
      &self.library.clips,
      &self.tape,
      self.tape.shots(),
      None,
      0,
      music,
      None,
    )
  }

  pub(in crate::review) fn timeline_references(&self) -> (Option<u64>, Option<u64>) {
    let Ok(pair) = self.timeline_pair(Choice::Automatic) else {
      return (None, None);
    };
    (pair.a, pair.revision(Side::A, &self.drafts.book))
  }

  pub(in crate::review) fn can_compare_revision(&self, revision: u64) -> bool {
    self.timeline_pair(Choice::Revision(revision)).is_ok()
  }

  pub(in crate::review::drafts) fn compare_timeline(
    &mut self,
    reference: Choice,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.flush_history(cx);
    let pair = self.timeline_pair(reference)?;
    self.prepare_versions(pair, None, cx)?;
    self.transport(transport::Transport::Stop, window, cx);
    Ok(())
  }

  // A tab already identifies a project sequence. Avoid building a pair
  // or scanning the project once per tab on every playback frame.
  pub(in crate::review) fn can_compare_sequence(&self, id: &str) -> bool {
    self.comparison_source().is_ok_and(|active| id != active)
      && self.drafts.book.head_revision(id).is_some()
  }

  pub(in crate::review) fn compare_sequence_click(
    &mut self,
    id: String,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    self.project_tabs.close();
    self.focus_player(window, cx);
    if let Err(message) = self.compare_timeline(Choice::Sequence(id, None), window, cx) {
      self.drafts.error = Some(message);
      cx.notify();
    }
  }

  pub(in crate::review) fn timeline_compare_click(
    &mut self,
    reference: Option<u64>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let choice = reference.map_or(Choice::Automatic, Choice::Revision);
    if let Err(message) = self.compare_timeline(choice, window, cx) {
      self.drafts.error = Some(message);
      cx.notify();
    }
  }

  pub(in crate::review) fn comparison_origin(&self) -> Option<&str> {
    Some(&self.versions.as_ref()?.pair.timeline.as_ref()?.sequence_id)
  }

  pub(in crate::review) fn comparison_return_key(&self) -> Option<String> {
    let session = self.versions.as_ref()?;
    session.pair.timeline.as_ref()?;
    Some(control::fingerprint(&(&session.pair, &session.edits_key)))
  }

  pub(in crate::review) fn pool_side(&self) -> Option<(&'static str, u32, Option<u64>)> {
    let session = self.versions.as_ref()?;
    let side = session.active;
    Some((side.label(), side.color(), session.pair.number(side)))
  }

  pub(in crate::review) fn comparison_revision(&self) -> Option<u64> {
    let session = self.versions.as_ref()?;
    session.pair.revision(session.active, &self.drafts.book)
  }

  pub(in crate::review) fn comparison_outdated(&self) -> bool {
    self.working_edit_changed(false)
  }

  fn working_edit_changed(&self, transferring: bool) -> bool {
    let Some(session) = &self.versions else {
      return false;
    };
    let Some(origin) = &session.pair.timeline else {
      return false;
    };
    let id = &origin.sequence_id;
    let Some(tab) = self.tabs.get(id) else {
      return true;
    };
    let revision = tab
      .tape
      .historical
      .or_else(|| self.drafts.book.head_revision(id));
    if revision != origin.revision || tab.version != origin.base_version {
      return true;
    }
    // Project documents identify the edit in constant time during playback.
    // Legacy projects lack revision IDs. Check the actual shots for those
    // projects and before moving any working playhead to the compared frame.
    if revision.is_some() && !transferring && !tab.tape.changed_cut {
      return false;
    }
    let b = session.tape(&self.tape, Side::B);
    let clips = &self.library.clips;
    tab.music.changed_since(b.baseline_music.as_ref())
      || tab.tape.recipe != b.recipe
      || !placements(&tab.tape, clips).eq(placements(b, clips))
  }

  // Escape restores the tab's own playhead. E explicitly transfers the B
  // frame, but never seeks by an obsolete timestamp after a background edit.
  pub(in crate::review) fn return_to_timeline(
    &mut self,
    at_frame: bool,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let id = self
      .comparison_origin()
      .ok_or("There is no underlying timeline.")?;
    let position = if at_frame {
      let session = self.versions.as_ref().expect("timeline comparison");
      let frame = session
        .picture(self.version_frame(), Side::B)
        .map_err(Miss::message)?;
      if self.working_edit_changed(true) {
        return Err("The timeline changed. Return with Esc to review the latest edit.".into());
      }
      Some(frame.time)
    } else {
      None
    };
    let id = id.to_owned();
    let mut tab = self
      .tabs
      .remove(&id)
      .ok_or("The working timeline is unavailable.")?;
    if let Some(time) = position {
      tab.bookmark.position = time;
      tab.tape.resume_follow();
    }
    self.show_tab(tab, cx);
    Ok(())
  }
}
