//! Match the paused source against the open edit, including placements
//! linked to another clip of the same recording. A trim end is exclusive.
use super::*;
use serde::Serialize;
mod menu;
pub(super) use menu::MatchMenu;
mod view;

#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::review) struct Target {
  shot_id: Option<String>,
  source_file: Option<String>,
  source_ms: Option<u64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MatchAction {
  Reverse,
  Mark,
}

#[derive(Clone, Serialize, PartialEq, Eq)]
pub(super) struct Hit {
  shot: usize,
  shot_id: String,
  clip_id: String,
  start_ms: u64,
  end_ms: u64,
  tape_ms: u64,
}

impl Hit {
  fn marked_range(&self, s: &SourceViewer) -> Range<u64> {
    self.start_ms.max(s.snapshot.start_ms)..self.end_ms.min(s.snapshot.end_ms)
  }
}

impl Review {
  pub(super) fn paused_source(&self) -> Result<&SourceViewer, &'static str> {
    let s = self
      .source_viewer
      .as_ref()
      .filter(|_| self.source_viewer_visible())
      .ok_or("Show the source viewer on the timeline first.")?;
    if self.source_viewer_skim().is_some() {
      return Err("Load or dismiss the skim before matching a frame.");
    }
    if s.snapshot.playing || s.pending() || s.snapshot.error.is_some() || s.drag.is_some() {
      return Err("Pause on a loaded source frame before matching.");
    }
    Ok(s)
  }

  // Use the current tape, not the library's cross-sequence usage index.
  // A history preview or a new trim can differ from the saved timeline.
  pub(super) fn source_uses<'a>(
    &'a self,
    s: &'a SourceViewer,
  ) -> impl Iterator<Item = (usize, &'a Range<u64>)> + 'a {
    self
      .tape
      .recording_shots(&self.library.clips, &s.file)
      .filter(move |(_, range)| range.start < s.snapshot.end_ms && s.snapshot.start_ms < range.end)
  }

  pub(super) fn frame_hits(&self, s: &SourceViewer) -> Vec<Hit> {
    // End holds the last picture of the loaded range. Interior edit
    // boundaries still belong to the next shot.
    let at = s
      .snapshot
      .source_ms
      .min(s.snapshot.end_ms.saturating_sub(1));
    let parked = self.tape_position();
    let timing = self.tape.timing();
    self
      .source_uses(s)
      .filter_map(|(row, range)| {
        let tape_ms = timing.match_time(row, at, parked)?;
        let key = self.tape.shot_key(row);
        Some(Hit {
          shot: row + 1,
          shot_id: self.shot_id(key).to_owned(),
          clip_id: self.clip_at(key).segment_id.clone(),
          start_ms: range.start,
          end_ms: range.end,
          tape_ms,
        })
      })
      .collect()
  }

  pub(in crate::review) fn source_match_state(&self) -> Value {
    self
      .paused_source()
      .map_or(Value::Null, |s| json!(self.frame_hits(s)))
  }

  pub(in crate::review) fn source_match_details(&self) -> Result<Value, String> {
    let s = self.paused_source()?;
    let uses = self
      .source_uses(s)
      .map(|(row, range)| {
        let key = self.tape.shot_key(row);
        json!({"shot":row+1, "shot_id":self.shot_id(key), "clip_id":self.clip_at(key).segment_id,
        "start_ms":range.start, "end_ms":range.end})
      })
      .collect::<Vec<_>>();
    Ok(
      json!({"sequence_id":self.tape.sequence_id, "timeline_id":self.current_timeline_id(),
      "source_file":s.file, "source_ms":s.snapshot.source_ms, "matches":self.frame_hits(s), "uses":uses}),
    )
  }

  pub(super) fn apply_source_match(
    &mut self,
    action: MatchAction,
    target: Target,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let s = self.paused_source()?;
    if target.source_ms.is_some_and(|t| t != s.snapshot.source_ms)
      || target
        .source_file
        .as_ref()
        .is_some_and(|file| *file != s.file)
    {
      return Err("The source frame changed. Read matches again.".into());
    }
    let mut hits = self
      .frame_hits(s)
      .into_iter()
      .filter(|hit| target.shot_id.as_ref().is_none_or(|id| *id == hit.shot_id));
    let hit = hits
      .next()
      .ok_or("No matching shot retains this source frame.")?;
    if hits.next().is_some() {
      return Err("Several shots retain this frame. Specify a shot_id from matches.".into());
    }
    let range = hit.marked_range(s);
    self.dismiss_match_menu(cx);
    self.clear_skim(cx);
    match action {
      MatchAction::Reverse => {
        self.follow_shot_side(hit.shot - 1, hit.tape_ms);
        self.tape.resume_follow();
        self.seek_tape(hit.tape_ms, 0., cx);
      }
      MatchAction::Mark => {
        let s = self.source_viewer.as_mut().expect("matched source");
        s.marks = marks::Marks {
          start: Some(range.start),
          end: Some(range.end),
        };
        s.copied.clear();
      }
    }
    cx.notify();
    Ok(())
  }

  // A click may offer a choice. Explicit agent commands must never pick
  // the first of several matches or change the keyboard destination.
  pub(super) fn match_from_source(
    &mut self,
    action: MatchAction,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let Ok(s) = self.paused_source() else { return };
    match self.frame_hits(s).len() {
      0 => {}
      1 => self.choose_source_match(action, Target::default(), window, cx),
      _ => {
        if self.require_sequence_seek().is_ok() && self.show_match_menu(action, None, cx).is_ok() {
          self.focus_player(window, cx);
        }
      }
    }
  }

  fn choose_source_match(
    &mut self,
    action: MatchAction,
    target: Target,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.require_sequence_seek().is_ok() && self.apply_source_match(action, target, cx).is_ok() {
      self.select_pane(
        match action {
          MatchAction::Reverse => Pane::Timeline,
          MatchAction::Mark => Pane::Source,
        },
        cx,
      );
      self.focus_player(window, cx);
    }
  }
}
