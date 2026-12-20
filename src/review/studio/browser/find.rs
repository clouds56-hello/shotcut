//! Temporarily locate a shot's source without parking the sequence. Keep the
//! previous list and its scroll handle separate from the search results.
use super::*;
use serde_json::{Value, json};

#[derive(Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum Destination {
  #[default]
  Clips,
  Files,
}

pub(in crate::review::studio) struct Lookup {
  target: Target,
  previous: PoolPage,
}

enum Target {
  Board,
  Source {
    clip: usize,
    file: Option<usize>,
  },
  Input {
    sequence: Option<String>,
    placement_id: String,
  },
  Track {
    sequence: Option<String>,
    id: String,
  },
}

impl Lookup {
  fn source(&self) -> Option<(usize, Option<usize>)> {
    match self.target {
      Target::Source { clip, file } => Some((clip, file)),
      Target::Track { .. } | Target::Input { .. } | Target::Board => None,
    }
  }
}

// Store navigation only. Scroll handles and focused rows refer to the previous
// window's layout and can become invalid after edits while the app is closed.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(in crate::review) struct SavedBoard {
  #[serde(default)]
  inputs_only: bool,
  sequence: String,
  query: String,
  filter: ShotFilter,
  chapter: Option<String>,
  previous: PoolLocation,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct PoolLocation {
  scope: Scope,
  mode: PoolMode,
  recording: Option<String>,
  query: String,
  index_filter: IndexFilter,
  pool_shown: bool,
  prefer_inspector: bool,
  cinema: bool,
}

struct PoolPage {
  location: PoolLocation,
  scroll: UniformListScrollHandle,
  focus: Option<PoolFocus>,
  index_focus: Option<(IndexFilter, Option<usize>)>,
}

impl Review {
  pub(in crate::review) fn saved_board(&self, cx: &App) -> Option<SavedBoard> {
    let lookup = self.studio.lookup.as_ref()?;
    if !matches!(lookup.target, Target::Board) || self.preview.is_none() {
      return None;
    }
    let sequence = self
      .comparison_origin()
      .or(self.tape.sequence_id.as_deref())?;
    let board = &self.studio.board;
    Some(SavedBoard {
      inputs_only: board.inputs_only,
      sequence: sequence.to_owned(),
      query: self.pool_search.read(cx).query().to_owned(),
      filter: board.filter,
      chapter: board.chapter.clone(),
      previous: lookup.previous.location.clone(),
    })
  }

  pub(in crate::review) fn restore_board(&mut self, saved: SavedBoard, cx: &mut Context<Self>) {
    if self.preview.is_none()
      || self
        .comparison_origin()
        .or(self.tape.sequence_id.as_deref())
        != Some(&saved.sequence)
    {
      return;
    }
    self.studio.lookup = Some(Lookup {
      target: Target::Board,
      previous: PoolPage {
        location: saved.previous,
        scroll: Default::default(),
        focus: None,
        index_focus: None,
      },
    });
    let board = &mut self.studio.board;
    board.inputs_only = saved.inputs_only;
    board.filter = saved.filter;
    board.chapter = saved.chapter;
    board.sequence = Some(saved.sequence);
    self.studio.scope = Scope::Program;
    self.studio.pool_mode = PoolMode::Grid;
    self.studio.pool_recording = None;
    self.studio.pool_focus.set(None);
    self.studio.source_matches.take();
    self
      .pool_search
      .update(cx, |s, cx| s.set_text(saved.query, cx));
    cx.notify();
  }

  pub(super) fn found_clip_in_file(&self, file: usize) -> Option<usize> {
    self
      .studio
      .lookup
      .as_ref()
      .and_then(Lookup::source)
      .filter(|(_, f)| *f == Some(file))
      .map(|(clip, _)| clip)
  }

  pub(super) fn pool_selection(&self, scope: Scope) -> Option<usize> {
    let found = self.studio.lookup.as_ref().and_then(Lookup::source);
    match scope {
      Scope::InCut | Scope::Program => self.current_row(),
      Scope::Layers => {
        if let Some(id) = self.browsed_track() {
          let stage = self.tape.recipe.scene.as_deref()?;
          let t = stage.tracks.iter().find(|t| t.id == id)?;
          // Center the placement under the playhead. In a gap, show
          // the next one, or the last one at the end of the track.
          let at = self.scene_time();
          let i = t.placements.partition_point(|p| p.end_ms <= at);
          let last = t.placements.len().checked_sub(1)?;
          let offset: usize = stage
            .tracks
            .iter()
            .take_while(|t| t.id != id)
            .map(|t| t.placements.len())
            .sum();
          return Some(offset + i.min(last));
        }
        let selected = self.scene_target()?;
        self
          .tape
          .recipe
          .scene
          .as_deref()?
          .entries()
          .position(|p| p.id == selected)
      }
      Scope::All => found
        .map(|(clip, _)| clip)
        .or_else(|| self.selected.map(|k| self.tape.placements.source(k))),
      Scope::Files => found
        .and_then(|(_, file)| file)
        .or_else(|| self.files.find(self.current()?.recording_name())),
    }
  }

  pub(in crate::review) fn pool_lookup_state(&self, cx: &App) -> Value {
    let Some(found) = self
      .studio
      .lookup
      .as_ref()
      .filter(|_| self.preview.is_some())
    else {
      return Value::Null;
    };
    if matches!(found.target, Target::Board) {
      return Value::Null;
    }
    let row = self
      .pool_selection(self.studio.scope)
      .and_then(|i| self.pool_rows(cx).position(i));
    if let Target::Input { placement_id, .. } = &found.target {
      return json!({"same_input_as":placement_id,"row":row.map(|i| i+1)});
    }
    if let Target::Track { id, .. } = &found.target {
      return json!({"track":id,"row":row.map(|i| i+1)});
    }
    let Some(clip) = found
      .source()
      .and_then(|(index, _)| self.library.clips.get(index))
    else {
      return Value::Null;
    };
    json!({
      "clip_id":clip.segment_id, "source_file":clip.recording_name(),
      "row":row.map(|i| i+1),
    })
  }

  pub(in crate::review) fn reveal_source(
    &mut self,
    shot: Option<&str>,
    destination: Destination,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_sequence_seek()?;
    let row = match shot {
      Some(id) => self.agent_row(None, Some(id))?,
      None => self.monitor_point().ok_or("Select a shot first.")?.1.row,
    };
    let index = self.tape.placements.source(self.visible[row]);
    self.reveal_pool_clip(index, destination, cx)
  }

  pub(in crate::review) fn find_source(
    &mut self,
    shot: Option<&str>,
    destination: Destination,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let result = self.reveal_source(shot, destination, cx);
    self.finish_navigation(result, window, cx);
  }

  pub(in crate::review) fn reveal_pool_clip(
    &mut self,
    index: usize,
    destination: Destination,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let clip = self
      .library
      .clips
      .get(index)
      .ok_or("Unknown source clip.")?;
    let name = clip.recording_name().to_owned();
    // Photos have no entry in Files. Reveal their exact clip index even
    // when different imported originals share a filename.
    let file = if clip.image_sha256.is_some() {
      if destination == Destination::Files {
        return Err("Choose Clips to locate a still image.".into());
      }
      None
    } else {
      Some(self.files.find(&name).ok_or("Recording unavailable.")?)
    };
    self.start_lookup(Target::Source { clip: index, file }, cx);
    let pool = &mut self.studio;
    (pool.scope, pool.pool_recording) = match destination {
      Destination::Clips => (Scope::All, file.map(|_| name)),
      Destination::Files => (Scope::Files, None),
    };
    if pool.pool_mode == PoolMode::Index {
      pool.pool_mode = PoolMode::Grid;
    }
    Ok(())
  }

  pub(in crate::review) fn browsed_track(&self) -> Option<&str> {
    match &self.studio.lookup.as_ref()?.target {
      Target::Track { id, .. } => Some(id),
      _ => None,
    }
  }

  pub(in crate::review) fn browsed_input(&self) -> Option<&str> {
    match &self.studio.lookup.as_ref()?.target {
      Target::Input { placement_id, .. } => Some(placement_id),
      _ => None,
    }
  }

  pub(in crate::review) fn browsing_layers(&self) -> bool {
    self.browsed_track().is_some() || self.browsed_input().is_some()
  }

  pub(in crate::review) fn browse_input(
    &mut self,
    id: &str,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_sequence_seek()?;
    if self.comparing_versions() {
      return Err("Choose a single sequence first.".into());
    }
    self
      .tape
      .recipe
      .scene
      .as_ref()
      .ok_or("Open a layered sequence first.")?
      .placed_asset(id)?;
    self.start_lookup(
      Target::Input {
        sequence: self.tape.sequence_id.clone(),
        placement_id: id.to_owned(),
      },
      cx,
    );
    self.show_picture_list(Scope::Layers, window, cx);
    Ok(())
  }

  // Previewing a revision temporarily takes the working tape out of
  // the viewer. Compare against the owner of the lookup itself.
  pub(in crate::review) fn leave_track_lookup(
    &mut self,
    next: Option<&str>,
    cx: &mut Context<Self>,
  ) {
    if let Some(Target::Track { sequence, .. } | Target::Input { sequence, .. }) =
      self.studio.lookup.as_ref().map(|l| &l.target)
      && (next.is_none() || next != sequence.as_deref())
    {
      let _ = self.restore_pool_page(cx);
    }
  }

  pub(in crate::review) fn browse_track(
    &mut self,
    id: &str,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_sequence_seek()?;
    let primary = id == "primary";
    if self.comparing_versions()
      || !primary
        && !self
          .tape
          .recipe
          .scene
          .as_ref()
          .is_some_and(|s| s.tracks.iter().any(|t| t.id == id))
    {
      return Err("Choose a video track in the current sequence.".into());
    }
    self.start_lookup(
      Target::Track {
        sequence: self.tape.sequence_id.clone(),
        id: id.to_owned(),
      },
      cx,
    );
    self.show_picture_list(
      if primary { Scope::InCut } else { Scope::Layers },
      window,
      cx,
    );
    Ok(())
  }

  fn show_picture_list(&mut self, scope: Scope, window: &mut Window, cx: &mut Context<Self>) {
    self.studio.scope = scope;
    self.studio.pool_recording = None;
    self.studio.pool_mode = PoolMode::List;
    self.focus_player(window, cx);
  }

  pub(in crate::review) fn board_lookup(&self) -> bool {
    matches!(
      self.studio.lookup.as_ref().map(|l| &l.target),
      Some(Target::Board)
    )
  }

  pub(super) fn start_board(&mut self, cx: &mut Context<Self>) {
    let query =
      (self.studio.scope == Scope::Program).then(|| self.pool_search.read(cx).query().to_owned());
    self.start_lookup(Target::Board, cx);
    self.studio.scope = Scope::Program;
    self.studio.pool_mode = PoolMode::Grid;
    self.studio.pool_recording = None;
    if let Some(query) = query {
      self.pool_search.update(cx, |s, cx| s.set_text(query, cx));
    }
  }

  fn start_lookup(&mut self, target: Target, cx: &mut Context<Self>) {
    self.assets.close_dock();
    self.clear_skim(cx);
    let pool = &mut self.studio;
    pool.source_menu = None;
    // Further finds replace the target. One Back always returns to the
    // list the reviewer was browsing before the first lookup.
    let previous = pool
      .lookup
      .take()
      .map(|l| l.previous)
      .unwrap_or_else(|| PoolPage {
        location: PoolLocation {
          scope: pool.scope,
          mode: pool.pool_mode,
          recording: pool.pool_recording.take(),
          query: self.pool_search.read(cx).query().to_owned(),
          index_filter: pool.index_filter,
          pool_shown: pool.panels.pool,
          prefer_inspector: pool.panels.prefer_inspector,
          cinema: pool.panels.cinema,
        },
        scroll: std::mem::take(&mut pool.pool_scroll),
        focus: pool.pool_focus.get(),
        index_focus: pool.index_focus.get(),
      });
    pool.lookup = Some(Lookup { target, previous });
    pool.pool_focus.set(None);
    self.pool_search.update(cx, |s, cx| s.clear(cx));
    self.set_panels(Some(true), None);
    cx.notify();
  }

  pub(in crate::review) fn return_from_lookup(
    &mut self,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.restore_pool_page(cx)?;
    self.focus_player(window, cx);
    Ok(())
  }

  pub(in crate::review) fn restore_pool_page(
    &mut self,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let Some(lookup) = self.studio.lookup.take() else {
      return Err("Find a source or track in the Media Pool first.".into());
    };
    self.clear_skim(cx);
    if matches!(lookup.target, Target::Board) {
      self.studio.source_matches.take();
    }
    let PoolPage {
      location: old,
      scroll,
      focus,
      index_focus,
    } = lookup.previous;
    let pool = &mut self.studio;
    pool.scope = old.scope;
    pool.pool_recording = old.recording;
    pool.pool_mode = old.mode;
    pool.index_filter = old.index_filter;
    pool.pool_scroll = scroll;
    pool.pool_focus.set(focus);
    pool.index_focus.set(index_focus);
    pool.panels.pool = old.pool_shown;
    pool.panels.prefer_inspector = old.prefer_inspector;
    pool.panels.cinema = old.cinema;
    self
      .pool_search
      .update(cx, |s, cx| s.set_text(old.query, cx));
    cx.notify();
    Ok(())
  }

  pub(super) fn found_source_bar(&self, results: usize, cx: &Context<Self>) -> Option<Div> {
    let found = self.studio.lookup.as_ref()?;
    let back = icon_button(
      "pool-back",
      Icon::Back,
      false,
      "Return to the previous Media Pool view    Esc",
    )
    .size(px(22.))
    .on_click(cx.listener(|v, _, w, cx| {
      let _ = v.return_from_lookup(w, cx);
    }));
    #[cfg(feature = "visual-tests")]
    let back = back.child(self.measure_monitor("pool-back"));
    let bar = div()
      .flex()
      .flex_none()
      .items_center()
      .mx_1()
      .mb_1()
      .gap_1()
      .rounded(px(3.))
      .bg(rgb(SELECTED))
      .text_size(px(11.))
      .text_color(rgb(ACCENT))
      .child(back);
    let shown = |total: usize| {
      if results == total {
        total.to_string()
      } else {
        format!("{results}/{total}")
      }
    };
    if let Target::Input { placement_id, .. } = &found.target {
      let Some(total) = self.tape.recipe.scene.as_deref().and_then(|stage| {
        let asset = stage.placed_asset(placement_id).ok()?;
        Some(stage.use_count(asset))
      }) else {
        return Some(bar.child("Input absent in this revision"));
      };
      let title = format!("Uses of {placement_id}");
      return Some(
        bar
          .pr_2()
          .child(
            source_label(&title)
              .flex_1()
              .id("found-input")
              .tooltip(hint(format!(
                "Layers using the input from {placement_id}. Each has its own timing and pose."
              ))),
          )
          .child(shown(total)),
      );
    }
    if let Target::Track { id, .. } = &found.target {
      if id == "primary" {
        return Some(
          bar
            .pr_2()
            .child(div().flex_1().child("V1   Video"))
            .child(shown(self.visible.len())),
        );
      }
      let track = self
        .tape
        .recipe
        .scene
        .as_ref()
        .and_then(|s| s.tracks.iter().enumerate().find(|(_, t)| t.id == *id));
      let Some((i, track)) = track else {
        return Some(bar.child("Track absent in this revision"));
      };
      let name = if track.name.is_empty() {
        id
      } else {
        &track.name
      };
      let count = track.placements.len();
      let title = format!("V{}   {name}", i + 2);
      return Some(
        bar
          .pr_2()
          .child(
            source_label(&title)
              .flex_1()
              .id("found-track")
              .tooltip(hint(format!("{title} · {count} placements"))),
          )
          .child(shown(count)),
      );
    }
    let (index, file) = found.source()?;
    let name = self.library.clips.get(index)?.recording_name();
    let (icon, tip, destination) = if self.studio.scope == Scope::Files {
      (
        Icon::Filmstrip,
        "Find the clip in this recording",
        Destination::Clips,
      )
    } else {
      (
        Icon::MatchFile,
        "Find the recording in Files",
        Destination::Files,
      )
    };
    let change = icon_button("pool-destination", icon, false, tip)
      .size(px(22.))
      .on_click(cx.listener(move |v, _, w, cx| {
        if v
          .studio
          .lookup
          .as_ref()
          .and_then(Lookup::source)
          .is_some_and(|(clip, _)| clip == index)
        {
          let result = v.reveal_pool_clip(index, destination, cx);
          v.finish_navigation(result, w, cx);
        }
      }));
    #[cfg(feature = "visual-tests")]
    let change = change.child(self.measure_monitor("pool-destination"));
    Some(
      bar
        .child(
          source_label(name)
            .flex_1()
            .id("found-recording")
            .tooltip(hint(format!("#{:03}    {name}", index + 1))),
        )
        .when(file.is_some(), |d| d.child(change)),
    )
  }
}
