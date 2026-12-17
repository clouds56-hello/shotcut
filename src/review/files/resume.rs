//! The Files tab owns a recording bookmark even while another tab is active.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Recording {
  source_file: String,
  source_ms: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(in crate::review) struct FileWorkspace {
  recording: Option<Recording>,
  inspector: Inspector,
  show_layers: bool,
  mode: Mode,
  grid_columns: grid::Columns,
  file_tape: bool,
  hide_markers: bool,
}

impl Review {
  pub(in crate::review) fn file_workspace(&self) -> FileWorkspace {
    let files = &self.files;
    let recording = if files.active() {
      files.selected().map(|file| Recording {
        source_file: file.name.clone(),
        source_ms: self.resume_source_ms(),
      })
    } else {
      files.bookmark.as_ref().map(|b| Recording {
        source_file: b.file.clone(),
        source_ms: b.at,
      })
    };
    FileWorkspace {
      recording,
      inspector: files.inspector,
      show_layers: files.show_layers,
      mode: files.mode,
      grid_columns: files.grid_columns,
      file_tape: files.tape_preference(),
      hide_markers: files.hide_markers,
    }
  }

  pub(in crate::review) fn restore_file_workspace(&mut self, saved: FileWorkspace) -> bool {
    let files = &mut self.files;
    files.inspector = match saved.inspector {
      Inspector::Shots if self.project.is_none() => Inspector::Clips,
      inspector => inspector,
    };
    files.show_layers = saved.show_layers;
    files.mode = saved.mode;
    files.grid_columns = saved.grid_columns;
    files.hide_markers = saved.hide_markers;
    files.restore_tape_preference(saved.file_tape);
    // Only a recording in the newly scanned folder can become a bookmark.
    // The session never supplies a path to the player.
    files.bookmark = saved.recording.and_then(|r| {
      let index = files.find(&r.source_file)?;
      files.path(index)?;
      Some(Bookmark {
        file: r.source_file,
        at: r.source_ms,
        view: SourceView::default(),
      })
    });
    files.bookmark.is_some()
  }
}
