use super::*;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
  List {
    offset: Option<usize>,
    limit: Option<usize>,
    visible: Option<bool>,
    #[serde(default)]
    pool: bool,
  },
  Markers {
    source_file: Option<String>,
    query: Option<String>,
    offset: Option<usize>,
    limit: Option<usize>,
  },
  Open {
    source_file: Option<String>,
    source_ms: Option<u64>,
  },
  Skim {
    source_file: Option<String>,
    source_ms: Option<u64>,
    tape_ms: Option<u64>,
  },
  Reveal {
    source_file: Option<String>,
  },
  Sort {
    by: order::Field,
    #[serde(default)]
    direction: order::Direction,
  },
  TapeView {
    source_file: Option<String>,
    zoom: Option<tape::Zoom>,
    start_ms: Option<u64>,
    center_ms: Option<u64>,
    span_ms: Option<u64>,
  },
  Waveform {
    columns: Option<usize>,
  },
  Locate {
    clip_id: String,
  },
  ShowShots {
    source_file: String,
  },
  LocateShot {
    sequence_id: String,
    shot_id: String,
    clip_id: String,
  },
  MarkClip {
    clip_id: String,
  },
  CreateClip(Box<create::NewClip>),
  ComposeClip {
    description: Option<String>,
    image_quality: Option<crate::library::ImageQuality>,
  },
  FormFrame {
    edge: marks::Mark,
  },
  SaveClip {},
  CancelClip {},
  #[cfg(feature = "visual-tests")]
  TestClick {
    button: control::FileButton,
    row: usize,
    #[serde(default)]
    shift: bool,
  },
  #[cfg(feature = "visual-tests")]
  TestTapePointer {
    anchor: Option<f32>,
    click: Option<bool>,
  },
  #[cfg(feature = "visual-tests")]
  TestRuler(control::RulerGesture),
  Match {},
  MatchLayer {
    placement_id: String,
  },
  FocusMatch {},
  MarkMatch {},
  ClearMatch {},
  Refresh {},
  Filter {
    query: Option<String>,
    unclipped: Option<bool>,
    scope: Option<Scope>,
    usage: Option<Usage>,
  },
  Clips {
    clip_id: Option<String>,
  },
  ReviewClips {
    #[serde(default)]
    scope: ReviewScope,
  },
  EndReview {},
}

impl Review {
  pub(in crate::review) fn file_review_state(&self) -> Value {
    let Some(review) = &self.files.review else {
      return Value::Null;
    };
    json!({
      "id":review.id, "scope":review.scope,
      "file_count":review.files.len(), "clip_count":review.clip_count,
      "source_file":review.files.first().filter(|_| review.files.len() == 1)
    })
  }

  pub(in crate::review) fn file_state(&self, cx: &App) -> Value {
    let file = self.files.selected();
    let ready = self.snapshot.ready && self.files.active();
    let error = if self.files.active() {
      match &self.media {
        MediaState::Failed(message) => Some(message),
        _ => self.snapshot.error.as_ref(),
      }
    } else {
      None
    };
    let skim = self.skim.file_target().and_then(|(index,at)| {
      let file = self.files.sources.items.get(index)?;
      let frame = self.skim.file_preview(index);
      Some(json!({"source_file":file.name,"requested_ms":at,"source_ms":frame.map(|p|p.source_ms),
        "pending":self.skim.busy(),"ready":frame.is_some(),"error":self.skim.failed(),"pinned":self.skim.pinned()}))
    });
    let mut state = json!({
      "waveform":self.file_audio_status(), "origin": self.files.view.origin,
      "usage_id":self.files.usage_id,
      "matches":self.file_matches().collect::<Vec<_>>(),"shot_count":self.files.shots().len(),
      "marker_count":file.map(|f|f.markers.len()),
      "marker_match_count":file.map(|_| self.file_marker_rows(cx).len()),
      "marker":self.current_file_marker().map(|i| i + 1),
      "marked_clip_id":self.clip_at_marks().map(|i|&self.library.clips[i].segment_id),
      "active_clip_id":self.active_file_clip().map(|i|&self.library.clips[i].segment_id),
      "creation":self.files.creation,"clip_form":self.files.form().map(|f|f.state(cx)),
      "skim":skim, "tape":self.file_tape_state(),
      "sort":self.files.sort, "sorting":self.files.sorting_files(),
      "headers_remaining":self.files.headers.remaining,
      "row":self.files.row().map(|row|row+1),
      "filename_time":file.and_then(|f|f.filename_time.as_deref()),
      "created_ms":self.files.selected.and_then(|i| self.files.path(i))
        .and_then(|path|self.thumbnails.file_info(path)).and_then(|info|info.created_ms),
      "usage":self.files.usage,"usage_counts":self.files.counts,
      "pool_usage_id":self.files.pool_usage_id,
      "scope":self.files.scope,"marked_count":self.files.marked_count(),
      "active":self.files.active(),"count":self.files.count(),"visible_count":self.files.visible.len(),
      "visible_clip_count":self.files.visible_clip_count,
      "clipped_count":self.files.clipped_count(),"unclipped_count":self.files.unclipped_count(),
      "query":self.file_search.read(cx).query(),"unclipped":self.files.scope==Scope::Unclipped,
      "source_file":file.map(|f|&f.name),"clip_count":file.map(|f|f.clips.len()),
      "start_ms":ready.then_some(self.snapshot.start_ms),"end_ms":ready.then_some(self.snapshot.end_ms),
      "dimensions":self.files.dimensions,"error":error,"folder_error":self.files.sources.error,
    });
    state["layer_count"] = json!(self.files.layers().len());
    state["use_kind"] = json!((self.files.inspector == Inspector::Shots).then_some(
      if self.files.layers_visible() {
        "layers"
      } else {
        "shots"
      }
    ));
    state
  }

  pub(in crate::review) fn agent_files(
    &mut self,
    mut command: Value,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<Value, String> {
    command
      .as_object_mut()
      .ok_or("Expected a files request.")?
      .remove("op");
    let action: Request =
      serde_json::from_value(command).map_err(|_| "Invalid files action or fields.")?;
    match action {
      Request::Reveal { source_file } => self.reveal_file(source_file.as_deref(), cx)?,
      Request::Sort { by, direction } => self.sort_files(order::Sort { by, direction }, cx)?,
      Request::TapeView {
        source_file,
        zoom,
        start_ms,
        center_ms,
        span_ms,
      } => {
        let anchor = viewport::Anchor::parse(start_ms, center_ms)?;
        self.set_file_tape_window(source_file.as_deref(), zoom, anchor, span_ms, cx)?;
      }
      Request::Waveform { columns } => {
        let data = self.file_audio_columns(columns.unwrap_or(64))?;
        if self.offscreen {
          self.request_audio(cx);
        }
        return Ok(data);
      }
      Request::Locate { clip_id } => self.locate_file_clip(self.linked_index(&clip_id)?, cx)?,
      Request::ShowShots { source_file } => {
        let index = self
          .files
          .find(&source_file)
          .ok_or("Unknown source file.")?;
        self.open_file_uses(index, cx)?;
      }
      Request::LocateShot {
        sequence_id,
        shot_id,
        clip_id,
      } => {
        self.locate_file_shot(&sequence_id, &shot_id, &clip_id, cx)?;
      }
      Request::MarkClip { clip_id } => self.mark_file_clip(self.linked_index(&clip_id)?, cx)?,
      Request::CreateClip(input) => return self.create_clip(*input, false, cx),
      Request::ComposeClip {
        description,
        image_quality,
      } => {
        self.compose_clip(description, image_quality, window, cx)?;
        return Ok(self.file_state(cx));
      }
      Request::FormFrame { edge } => self.seek_form_frame(edge, cx)?,
      Request::SaveClip {} => return self.save_clip_form(window, cx),
      Request::CancelClip {} => self.cancel_clip_form(window, cx)?,
      Request::Markers {
        source_file,
        query,
        offset,
        limit,
      } => {
        let file = match source_file {
          Some(name) => self
            .files
            .find(&name)
            .and_then(|i| self.files.recording(i))
            .ok_or("Unknown source file.")?,
          None => self
            .files
            .selected()
            .ok_or("Specify source_file or open a recording.")?,
        };
        let offset = offset.unwrap_or(0);
        let limit = limit.unwrap_or(100);
        if !(1..=500).contains(&limit) {
          return Err("Use a page size of 1 to 500 markers.".into());
        }
        let query = query.unwrap_or_default();
        if query.contains(['\r', '\n', '\0']) {
          return Err("Use a single-line marker search.".into());
        }
        let rows = self.matching_file_markers(file, &query);
        let markers = (offset..rows.len())
          .take(limit)
          .filter_map(|row| rows.get(row))
          .map(|i| {
            let m = file.markers[i];
            let clip = &self.library.clips[m.clip];
            let point = &clip.time_points[m.point];
            json!({"file_marker":i+1,"marker":m.point+1,"clip_id":clip.segment_id,
            "source_ms":m.source_ms,"end_ms":point.end_ms,"description":point.description})
          })
          .collect::<Vec<_>>();
        return Ok(
          json!({"source_file":file.name,"total":rows.len(),"offset":offset,"markers":markers}),
        );
      }
      Request::List {
        offset,
        limit,
        visible,
        pool,
      } => {
        let offset = offset.unwrap_or(0);
        let limit = limit.unwrap_or(100);
        if !(1..=500).contains(&limit) {
          return Err("Use a page size of 1 to 500 files.".into());
        }
        let filtered = visible.unwrap_or(false);
        if pool && (filtered || self.preview.is_none() || self.studio.scope != studio::Scope::Files)
        {
          return Err("Use pool alone with the Files scope of a sequence Media Pool.".into());
        }
        let matches = pool.then(|| self.pool_rows(cx));
        let total = if let Some(rows) = &matches {
          rows.len()
        } else if filtered {
          self.files.visible.len()
        } else {
          self.files.count()
        };
        let uses = &self.library_uses;
        let files: Vec<_> = (offset..total)
          .take(limit)
          .map(|row| {
            let i = if let Some(rows) = &matches {
              rows.get(row).expect("file position within pool")
            } else if filtered {
              self.files.visible[row]
            } else {
              row
            };
            let file = &self.files.sources.items[i];
            let links = self.files.uses.get(&file.name);
            let info = file
              .path
              .as_deref()
              .and_then(|p| self.thumbnails.file_info(p));
            let clips: Vec<_> = file
              .clips
              .iter()
              .map(|&index| {
                let c = &self.library.clips[index];
                let mut clip =
                  json!({"clip_id":c.segment_id,"start_ms":c.start_ms,"end_ms":c.end_ms});
                if let Some(shots) = uses.placements(c) {
                  clip["project_uses"] = json!(shots);
                  clip["layer_uses"] = json!(uses.layers(c));
                }
                clip
              })
              .collect();
            json!({"source_file":file.name,"available":file.path.is_some(),"bytes":file.bytes,
            "in_review":self.files.review.as_ref().is_some_and(|r|r.files.contains(&file.name)),
            "used":links.is_some(),"shot_count":self.project.as_ref().map(|_|links.map_or(0,|l|l.shots.len())),
            "layer_count":self.project.as_ref().map(|_|links.map_or(0,|l|l.layers.len())),
            "filename_time":file.filename_time,
            "created_ms":info.and_then(|m|m.created_ms),
            "duration_ms":info.map(|m|m.end_ms-m.start_ms),"dimensions":info.map(|m|m.dimensions),
            "start_ms":info.map(|m|m.start_ms),"end_ms":info.map(|m|m.end_ms),
            "range":self.files.marked_range(file), "tape_range":self.files.file_tape_range(i),
            "clip_count":clips.len(),"marker_count":file.markers.len(),"clips":clips})
          })
          .collect();
        return Ok(
          json!({"offset":offset,"total":total,"files":files,"error":self.files.sources.error}),
        );
      }
      Request::Open {
        source_file,
        source_ms,
      } => {
        let target = match source_file {
          Some(name) => Some((
            self.files.find(&name).ok_or("Unknown source file.")?,
            source_ms,
          )),
          None if source_ms.is_some() => return Err("Specify source_file with source_ms.".into()),
          None => None,
        };
        self.open_files(target, cx)?;
      }
      Request::Skim {
        source_file,
        source_ms,
        tape_ms,
      } => {
        if !self.files.active() {
          return Err("Open Files before previewing a recording.".into());
        }
        match (source_file, source_ms, tape_ms) {
          (None, None, Some(at)) => self.skim_file_tape(at, true, cx)?,
          (Some(name), Some(at), None) => {
            let index = self.files.find(&name).ok_or("Unknown source file.")?;
            self.skim_file(index, at, true, cx)?;
          }
          (None, None, None) => self.clear_skim(cx),
          _ => {
            return Err(
              "Supply source_file with source_ms, tape_ms alone or no position to close the preview.".into(),
            );
          }
        }
        return Ok(self.file_state(cx));
      }
      Request::Refresh {} => {
        if !self.files.active() {
          return Err("Open Files before refreshing the folder.".into());
        }
        self.refresh_files(cx);
      }
      #[cfg(feature = "visual-tests")]
      Request::TestClick { button, row, shift } => {
        let row = row
          .checked_sub(1)
          .ok_or("Number source rows starting at one.")?;
        let index = match button {
          control::FileButton::PoolRecording | control::FileButton::PoolClips => {
            if self.preview.is_none() || self.studio.scope != studio::Scope::Files {
              return Err("Show Files in the sequence Media Pool first.".into());
            }
            self
              .pool_rows(cx)
              .get(row)
              .ok_or("No such recording in the pool.")?
          }
          control::FileButton::Usage | control::FileButton::FrameFile => {
            *self.files.visible.get(row).ok_or("No such file row.")?
          }
          control::FileButton::RevealFile
          | control::FileButton::SortMenu
          | control::FileButton::SortOption
          | control::FileButton::SortColumn
          | control::FileButton::LocateShot
          | control::FileButton::MarkerTab
          | control::FileButton::FileMarker
          | control::FileButton::MarkerRange
          | control::FileButton::PreviousMarker
          | control::FileButton::NextMarker
          | control::FileButton::MarkerPin
          | control::FileButton::ToggleMarkers
          | control::FileButton::ReviewVisible
          | control::FileButton::ReviewCurrent
          | control::FileButton::PreviousRecording
          | control::FileButton::NextRecording
          | control::FileButton::ZoomRecording
          | control::FileButton::FrameRecording
          | control::FileButton::FileTape
          | control::FileButton::OpenTapeSkim
          | control::FileButton::EndTapeSkim
          | control::FileButton::FitTape
          | control::FileButton::EndReview => row,
        };
        self.test_file_click(button, index, shift, window, cx)?;
      }
      #[cfg(feature = "visual-tests")]
      Request::TestTapePointer { anchor, click } => {
        if !self.files.file_tape_enabled() {
          return Err("Show the File Tape first.".into());
        }
        self.test_tape_pointer(anchor, click.unwrap_or(false), window, cx)?;
      }
      #[cfg(feature = "visual-tests")]
      Request::TestRuler(gesture) => self.test_file_ruler(gesture, window, cx)?,
      Request::Match {} => self.match_file(cx)?,
      Request::MatchLayer { placement_id } => self.match_layer_file(&placement_id, cx)?,
      Request::FocusMatch {} => self.focus_match(cx)?,
      Request::MarkMatch {} => self.mark_match(cx)?,
      Request::ClearMatch {} => {
        if !self.files.active() {
          return Err("Open Files first.".into());
        }
        self.clear_match(cx)
      }
      Request::Filter {
        query,
        unclipped,
        scope,
        usage,
      } => {
        let scope = match (scope, unclipped) {
          (Some(_), Some(_)) => return Err("Use either scope or unclipped.".into()),
          (None, Some(true)) => Scope::Unclipped,
          (None, Some(false)) => Scope::All,
          (value, None) => value.unwrap_or(self.files.scope),
        };
        if query
          .as_ref()
          .is_some_and(|text| text.contains(['\r', '\n', '\0']))
        {
          return Err("Use a single-line file search.".into());
        }
        if let Some(query) = query {
          self.file_search.update(cx, |s, cx| s.set_text(query, cx))
        }
        self.files.scope = scope;
        if let Some(usage) = usage {
          self.files.usage = usage;
        }
        self.filter_files(cx);
        return Ok(self.file_state(cx));
      }
      Request::ReviewClips { scope } => self.review_file_clips(scope, cx)?,
      Request::EndReview {} => self.end_file_review(cx)?,
      Request::Clips { clip_id } => {
        if let Some(id) = clip_id {
          let index = self.linked_index(&id)?;
          self.clip_from_file(index, cx)?;
        } else {
          self.can_navigate_project()?;
          self.show_library(cx);
          self.panels.show_pool();
          self.notes.open = false;
        }
      }
    }
    self.focus_player(window, cx);
    Ok(self.file_state(cx))
  }
}
