use super::*;
use serde_json::{Value, json};

#[cfg(feature = "visual-tests")]
#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum PoolClick {
  Select,
  Source,
}

#[derive(serde::Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::review) enum PoolRequest {
  ShotInputs {},
  Storyboard {
    #[serde(default)]
    filter: ShotFilter,
    chapter: Option<String>,
  },
  Reveal {
    shot_id: Option<String>,
    #[serde(default)]
    destination: Destination,
  },
  Track {
    track: String,
  },
  InputUses {
    placement_id: String,
  },
  Back {},
  Menu {
    shot_id: Option<String>,
  },
  Skim {
    source_file: Option<String>,
    clip_id: Option<String>,
    shot_id: Option<String>,
    source_ms: Option<u64>,
    tape_ms: Option<u64>,
  },
  OpenSkim {},
  #[cfg(feature = "visual-tests")]
  TestMenu {
    shot_id: String,
    #[serde(default)]
    dismiss: bool,
  },
  #[cfg(feature = "visual-tests")]
  TestPointer {
    row: usize,
    anchor: Option<f32>,
    #[serde(default)]
    open: bool,
    click: Option<PoolClick>,
  },
}

impl Review {
  pub(in crate::review) fn agent_media_pool(
    &mut self,
    request: PoolRequest,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_sequence_seek()?;
    match request {
      PoolRequest::ShotInputs {} => self.show_timeline_inputs(window, cx),
      PoolRequest::Storyboard { filter, chapter } => {
        self.open_storyboard(filter, chapter, window, cx)
      }
      PoolRequest::Reveal {
        shot_id,
        destination,
      } => {
        self.reveal_source(shot_id.as_deref(), destination, cx)?;
        self.focus_player(window, cx);
        Ok(())
      }
      PoolRequest::Track { track } => self.browse_track(&track, window, cx),
      PoolRequest::InputUses { placement_id } => self.browse_input(&placement_id, window, cx),
      PoolRequest::Back {} => self.return_from_lookup(window, cx),
      PoolRequest::Menu { shot_id } => {
        if let Some(id) = shot_id {
          let row = self.agent_row(None, Some(&id))?;
          let size = window.viewport_size();
          self.open_source_menu(
            row,
            gpui::point(size.width * 0.5, size.height * 0.65),
            window,
            cx,
          )?;
        } else {
          self.close_source_menu(cx);
        }
        Ok(())
      }
      #[cfg(feature = "visual-tests")]
      PoolRequest::TestMenu { shot_id, dismiss } => {
        let row = self.agent_row(None, Some(&shot_id))?;
        self.test_source_menu(row, dismiss, window, cx)
      }
      PoolRequest::Skim {
        source_file,
        clip_id,
        shot_id,
        source_ms,
        tape_ms,
      } => {
        let (item, time) = match (source_file, clip_id, shot_id, source_ms, tape_ms) {
          (None, None, None, None, None) => {
            self.clear_skim(cx);
            return Ok(());
          }
          (Some(name), None, None, Some(time), None) => {
            let i = self.files.find(&name).ok_or("Unknown recording.")?;
            (PoolItem::File(i), time)
          }
          (None, Some(id), None, Some(time), None) => {
            let i = self
              .library
              .clips
              .iter()
              .position(|c| c.segment_id == id)
              .ok_or("Unknown source clip.")?;
            (PoolItem::Clip(i), time)
          }
          (None, None, Some(id), None, Some(time)) => {
            let row = self.agent_row(None, Some(&id))?;
            let index = self.tape.placements.source(self.visible[row]);
            (PoolItem::Shot { row, index }, time)
          }
          _ => {
            return Err(
              "Use source_file or clip_id with source_ms, or shot_id with tape_ms.".into(),
            );
          }
        };
        self.skim_pool_item(item, time, true, cx)
      }
      PoolRequest::OpenSkim {} => {
        self.open_pool_skim(cx)?;
        self.focus_player(window, cx);
        Ok(())
      }
      #[cfg(feature = "visual-tests")]
      PoolRequest::TestPointer {
        row,
        anchor,
        open,
        click,
      } => {
        if open && click.is_some() {
          return Err("Choose only one thumbnail action.".into());
        }
        let modifiers = (open || click.is_some()).then_some(gpui::Modifiers {
          shift: open,
          alt: matches!(click, Some(PoolClick::Source)),
          ..Default::default()
        });
        let index = row
          .checked_sub(1)
          .and_then(|n| self.pool_rows(cx).get(n))
          .ok_or("Choose a one-based Media Pool result.")?;
        self.test_pool_pointer(index, anchor, modifiers, window, cx)
      }
    }
  }

  pub(in crate::review) fn pool_skim_state(&self) -> Value {
    let Some((item, source_ms, tape_ms)) = self.skim.pool_target() else {
      return Value::Null;
    };
    let frame = self.skim.pool_preview(item);
    let clip = item.clip_index().and_then(|i| self.library.clips.get(i));
    let shot = match item {
      PoolItem::Shot { row, .. } => self.visible.get(row).map(|&k| self.shot_id(k)),
      _ => None,
    };
    json!({
      "scope":item.scope(), "clip_id":clip.map(|c| &c.segment_id),
      "source_file":item.recording_name(self), "shot_id":shot,
      "requested_ms":source_ms, "source_ms":frame.map(|f| f.source_ms),
      "tape_ms":tape_ms, "displayed_tape_ms":frame.and_then(|f| f.tape_ms),
      "pending":self.skim.busy(), "ready":frame.is_some(),
      "in_viewer":self.viewer_skim().is_some() || self.source_viewer_skim().is_some(),
      "in_source_viewer":self.source_viewer_skim().is_some(), "error":self.skim.failed(),
      "pinned":self.skim.pinned(),
    })
  }
}
