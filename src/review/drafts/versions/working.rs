//! Compare an immutable snapshot with a saved reference. The original tab
//! stays in the project so background edits still have a writable target.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub(super) struct Origin {
  pub(super) sequence_id: String,
  base_version: Option<u64>,
  revision: Option<u64>,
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
  pub(super) fn label(&self, drafts: &Drafts, side: Side, compact: bool) -> String {
    if let Some(number) = self.number(side) {
      return if compact {
        format!("v{number}")
      } else {
        drafts.version_label(number)
      };
    }
    match &self.timeline {
      Some(origin) if !compact => {
        let suffix = origin
          .revision
          .map_or_else(String::new, |r| format!(" r{r}"));
        format!("{} · Snapshot{suffix}", origin.sequence_id)
      }
      _ => "Snapshot".into(),
    }
  }
}

impl Review {
  pub(super) fn timeline_pair(&self, reference: Option<u64>) -> Result<Pair, String> {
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
    let id = self.tape.sequence_id.as_deref().expect("project timeline");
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
    let a = if let Some(v) = reference {
      if !valid(v) {
        return Err("Choose a different saved version of this timeline.".into());
      }
      v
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
        .ok_or("No other saved version of this timeline to compare.")?
    };
    Ok(Pair {
      a,
      b,
      timeline: Some(Origin {
        sequence_id: id.into(),
        base_version,
        revision,
      }),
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

  pub(in crate::review) fn timeline_reference(&self) -> Option<u64> {
    self.timeline_pair(None).ok().map(|pair| pair.a)
  }

  pub(in crate::review) fn can_compare_revision(&self, reference: u64) -> bool {
    self.timeline_pair(Some(reference)).is_ok()
  }

  pub(in crate::review) fn compare_timeline(
    &mut self,
    reference: Option<u64>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.flush_history(cx);
    let pair = self.timeline_pair(reference)?;
    self.prepare_versions(pair, None, cx)?;
    self.transport(transport::Transport::Stop, window, cx);
    Ok(())
  }

  pub(in crate::review) fn timeline_compare_click(
    &mut self,
    reference: Option<u64>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if let Err(message) = self.compare_timeline(reference, window, cx) {
      self.drafts.error = Some(message);
      cx.notify();
    }
  }

  pub(in crate::review) fn comparison_origin(&self) -> Option<&str> {
    Some(&self.versions.as_ref()?.pair.timeline.as_ref()?.sequence_id)
  }

  pub(in crate::review) fn comparison_revision(&self) -> Option<u64> {
    let session = self.versions.as_ref()?;
    match session.active {
      Side::B if session.pair.timeline.is_some() => session.pair.timeline.as_ref()?.revision,
      side => self.drafts.book.by_version(session.pair.number(side)?),
    }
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
