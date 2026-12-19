//! Route editing requests independently of the reviewer's player. A parked
//! target supplies data only; it cannot take focus, seek or start playback.
use super::*;

pub(in crate::review) struct EditView<'a> {
  pub(in crate::review) tape: &'a tape::SourceTape,
  pub(in crate::review) music: &'a music::Music,
  pub(in crate::review) position: u64,
  pub(in crate::review) clips: &'a [Clip],
}

impl<'a> EditView<'a> {
  pub(in crate::review) fn from_tab(tab: &'a projects::Tab, clips: &'a [Clip]) -> Self {
    Self {
      tape: &tab.tape,
      music: &tab.music,
      position: tab.bookmark.position,
      clips,
    }
  }

  pub(in crate::review) fn clip_at(&self, key: usize) -> &'a Clip {
    &self.clips[self.tape.placements.source(key)]
  }

  pub(in crate::review) fn shot_id(&self, key: usize) -> &'a str {
    self.tape.shot_name(self.clips, key)
  }

  pub(in crate::review) fn locate(
    &self,
    clip: Option<&str>,
    shot: Option<&str>,
  ) -> Result<usize, String> {
    self
      .tape
      .placements
      .locate(self.clips, self.tape.keys(), clip, shot)
  }
}

pub(super) fn supports_target(command: &Value) -> bool {
  let action = command["action"].as_str().unwrap_or("");
  match command["op"].as_str() {
    Some(
      "timeline" | "timeline_marks" | "edit_index" | "trim" | "move" | "remove" | "undo" | "redo"
      | "shot" | "transition" | "speed" | "camera" | "scene",
    ) => true,
    Some("storyboard") => matches!(
      action,
      "list" | "inspect" | "check" | "checks" | "stop_checks" | "clear_checks"
    ),
    Some("edit") => matches!(action, "save" | "export"),
    Some("assets") => matches!(action, "insert_image" | "set_music"),
    Some("effects") => matches!(
      action,
      "list" | "sample" | "keys" | "patch" | "replace" | "bypass" | "view"
    ),
    Some("music") => matches!(
      action,
      "" | "state"
        | "load"
        | "set"
        | "place"
        | "clip"
        | "sample"
        | "keys"
        | "volume"
        | "remove"
        | "hits"
    ),
    Some("render") => matches!(action, "frame" | "range" | "export"),
    _ => false,
  }
}

impl Review {
  // The command dispatcher resolves the ID once, on the UI thread. A
  // missing target never falls through to a different sequence.
  pub(super) fn resolve_target<'a>(
    &self,
    command: &Value,
    target: Option<&'a Value>,
    write: bool,
  ) -> Result<Option<&'a str>, String> {
    let Some(target) = target else {
      if write
        && self.control.agent_sequence.is_some()
        && self.control.agent_sequence != self.tape.sequence_id
        && command.get("if_timeline").is_none()
        && (supports_target(command)
          || matches!(command["op"].as_str(), Some("cut" | "music"))
          || command["op"] == "edit"
            && !self.comparing_versions()
            && matches!(command["action"].as_str(), Some("return" | "discard")))
      {
        return Err(
          "The reviewer switched tabs. Specify target_sequence or open the intended view.".into(),
        );
      }
      return Ok(None);
    };
    if !supports_target(command) {
      return Err("This command does not support target_sequence.".into());
    }
    let id = target
      .as_str()
      .ok_or("target_sequence must be a sequence ID.")?;
    if self.project.is_none() {
      return Err("Open a project first.".into());
    }
    if self.tabs.contains_key(id) {
      return Ok(Some(id));
    }
    if self.tape.sequence_id.as_deref() == Some(id) && !self.comparing_versions() {
      return Ok(None);
    }
    Err("Sequence unavailable. Open the named sequence before targeting it.".into())
  }

  pub(super) fn next_binding(&self, command: &Value) -> Option<Option<String>> {
    if command["op"] == "files"
      && matches!(
        command["action"].as_str(),
        Some("open" | "match" | "match_layer" | "clips")
      )
    {
      return Some(None);
    }
    if command["op"] == "project" {
      return match command["action"].as_str() {
        Some("open" | "replace" | "match_frame" | "open_layer") => {
          Some(command["sequence_id"].as_str().map(str::to_owned))
        }
        Some("next" | "previous") => {
          Some(self.adjacent_sequence(command["action"] == "previous").ok())
        }
        Some("library" | "source" | "reload") => Some(None),
        _ => None,
      };
    }
    if command["op"] == "edit"
      && matches!(
        command["action"].as_str(),
        Some("discard" | "return" | "open" | "compare" | "compare_timeline" | "edit_active")
      )
    {
      return Some(None);
    }
    if supports_target(command) && self.project.is_some() {
      return Some(
        command["target_sequence"]
          .as_str()
          .map(str::to_owned)
          .or_else(|| self.tape.sequence_id.clone()),
      );
    }
    None
  }

  pub(in crate::review) fn edit_tape_mut(
    &mut self,
    parked: Option<&str>,
  ) -> (&[Clip], &mut tape::SourceTape) {
    let tape = match parked {
      Some(id) => &mut self.tabs.get_mut(id).expect("resolved sequence").tape,
      None => &mut self.tape,
    };
    (&self.library.clips, tape)
  }

  pub(in crate::review) fn edit_view(&self, parked: Option<&str>) -> EditView<'_> {
    if let Some(id) = parked {
      return EditView::from_tab(&self.tabs[id], &self.library.clips);
    }
    EditView {
      tape: &self.tape,
      music: &self.music,
      position: self.tape_position(),
      clips: &self.library.clips,
    }
  }
}
