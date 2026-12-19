//! A project shares one source library, native viewer and agent
//! connection. A named sequence owns a timeline, never a second clip folder.
mod indicators;
pub(super) use indicators::{retained_strip, shot_count_label, usage_badge, usage_label};
mod matching;
mod switcher;
pub(super) use switcher::TabStrip;
mod tabs;
mod usage;
mod working;
use super::*;
use crate::project::Sequence;
use serde::Deserialize;
use serde_json::{Value, json};
pub(super) use tabs::Tab;
pub(super) use usage::{ClipUses, LayerUse, Placement};

pub(super) struct ShotFrame {
  pub(super) row: usize,
  pub(super) clip_index: usize,
  pub(super) at: u64,
}

pub(super) const USED: u32 = 0x88bfff;

pub(super) fn unsaved_dot() -> Div {
  div()
    .flex_none()
    .size(px(5.))
    .rounded_full()
    .bg(rgb(TRANSITION))
}

#[derive(Clone, Copy, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum SoundtrackChange {
  Score,
  Mix,
  Remove,
}

impl SoundtrackChange {
  pub(super) fn label(self) -> &'static str {
    match self {
      Self::Score => "A2   Finished mix → Music",
      Self::Mix => "A2   Restore finished mix",
      Self::Remove => "A2   Finished mix → Source only",
    }
  }
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct LayerTarget {
  sequence_id: String,
  placement_id: String,
  clip_id: String,
  if_usage: Option<String>,
  tape_ms: Option<u64>,
}

#[derive(Clone, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
  List {},
  Next {},
  Previous {},
  Menu {
    open: bool,
    sequence_id: Option<String>,
  },
  Focus {},
  Reload {},
  Snapshot {
    name: String,
  },
  PreviewSnapshot {
    name: String,
    sequence_id: String,
  },
  Library {},
  Open {
    sequence_id: String,
    #[serde(default)]
    base: bool,
    #[serde(default)]
    background: bool,
  },
  Source {
    shot_id: Option<String>,
    segment_id: Option<String>,
  },
  OpenLayer(LayerTarget),
  MatchFrame {
    sequence_id: String,
    shot_id: String,
    clip_id: String,
    source_ms: Option<u64>,
  },
  Replace {
    sequence_id: String,
    shots: Vec<crate::project::Shot>,
    #[serde(default)]
    background: bool,
  },
}

impl Sequence {
  pub(in crate::review) fn resolve(&self, clips: &[Clip]) -> Result<drafts::Sequence, String> {
    let mut resolved =
      drafts::Sequence::assemble(clips, self.shots.iter().map(Into::into).collect())?;
    resolved.effects = self.effects.clone();
    resolved.validate_handles(clips)?;
    Ok(resolved)
  }

  // A final mix is locked to the original cut. A new order or trim needs
  // the camera audio and standalone music instead.
  pub(in crate::review) fn soundtrack(&self, base: bool) -> Option<music::MusicSettings> {
    let mix = self.mix.as_ref().filter(|path| base && path.is_file());
    let path = mix.or(self.music.as_ref())?;
    Some(music::MusicSettings {
      path: path.clone(),
      start_ms: 0,
      clip: Default::default(),
      volume_keys: Default::default(),
      enabled: true,
      level: if mix.is_some() { 100 } else { 70 },
      solo: mix.is_some(),
    })
  }
}

impl Review {
  fn latest_edit(&self, id: &str) -> Option<(&drafts::Edit, Option<u64>)> {
    self.drafts.book.head(id).or_else(|| {
      self
        .drafts
        .latest
        .get(id)
        .map(|(number, edit)| (edit, Some(*number)))
    })
  }

  pub(super) fn sequence(&self, id: &str) -> Result<&Sequence, String> {
    self
      .project
      .as_ref()
      .and_then(|p| p.sequences.iter().find(|s| s.sequence_id == id))
      .ok_or_else(|| "Unknown project sequence.".into())
  }

  pub(super) fn reload_project(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
    self.can_navigate_project()?;
    self.check_reset()?;
    let previous = self.project.as_ref().ok_or("Open a project first.")?;
    let mut project = crate::project::Project::load(&previous.path)
      .map_err(|_| "Cannot reload project. Check the manifest and shot lists.")?;
    if previous.portable() {
      if !project.portable()
        || !previous
          .sequences
          .iter()
          .map(|s| &s.file)
          .eq(project.sequences.iter().map(|s| &s.file))
      {
        return Err("Reopen the workspace to change document files.".into());
      }
      project.source_dir = previous.source_dir.clone();
    }
    if previous.clips_dir != project.clips_dir || previous.source_dir != project.source_dir {
      return Err("Reopen the project to change its source or clip directory.".into());
    }
    self.project_start = self
      .tape
      .sequence_id
      .clone()
      .filter(|id| project.sequences.iter().any(|s| &s.sequence_id == id));
    if self.preview.is_some() {
      self.return_to_review(cx);
    }
    for sequence in &project.sequences {
      for path in sequence.music.iter().chain(&sequence.mix) {
        if !self.agent_tracks.contains(path) {
          self.agent_tracks.push(path.clone());
        }
      }
    }
    self.close_tabs();
    self.project = Some(project);
    self.reload(cx);
    Ok(())
  }

  pub(super) fn refresh_library(&mut self, cx: &mut Context<Self>) {
    if self.project.is_none() {
      self.reload(cx);
    } else if let Err(message) = self.reload_project(cx) {
      self.drafts.error = Some(message);
      cx.notify();
    }
  }

  pub(super) fn can_navigate_project(&self) -> Result<(), String> {
    if self.loading
      || self.flags.saving()
      || self.drafts.blocks_navigation()
      || self.notes.saving()
      || self.notes.composing()
      || self.scrub.is_some()
      || self.tape.dragging()
      || self.comparison.playing()
      || self.comparison.decoding()
      || (self.music.loading() && !self.can_park_tab())
    {
      return Err("Finish the current operation before switching views.".into());
    }
    if !self.can_park_tab() && (self.sequence_changed() || self.comparison.adjusted()) {
      return Err("Save or discard the current changes before switching views.".into());
    }
    Ok(())
  }

  pub(super) fn open_sequence(
    &mut self,
    id: &str,
    base: bool,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.prepare_sequence(id, base, false, cx)
  }

  fn prepare_sequence(
    &mut self,
    id: &str,
    base: bool,
    background: bool,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if !background {
      self.can_navigate_project()?;
    }
    self.sequence(id)?;
    if background
      && !base
      && (self.tabs.contains_key(id)
        || (self.tape.sequence_id.as_deref() == Some(id) && !self.comparing_versions()))
    {
      return Ok(());
    }
    if background && self.tape.sequence_id.as_deref() == Some(id) {
      return Err("The requested sequence is already on screen.".into());
    }
    if !base {
      if self.tape.sequence_id.as_deref() == Some(id)
        && !self.comparing_versions()
        && (self.drafts.book.contains(id)
          || self.has_draft(id)
          || self.preview.as_ref().and_then(|p| p.version)
            == self.drafts.latest.get(id).map(|x| x.0))
      {
        return Ok(());
      }
      if let Some(tab) = self.tabs.remove(id) {
        self.show_tab(tab, cx);
        return Ok(());
      }
    }
    let sequence = self.sequence(id)?;
    // Resolve every source before leaving the currently playable timeline.
    let (resolved, music, version) =
      if let Some((edit, version)) = self.latest_edit(id).filter(|_| !base) {
        (
          edit.resolve(&self.library.clips)?,
          edit.music.clone(),
          version,
        )
      } else {
        (
          sequence.resolve(&self.library.clips)?,
          sequence.soundtrack(!sequence.effects.changes_time()),
          None,
        )
      };
    if self.drafts.book.contains(id) && !base {
      self.close_tab(id);
    } else {
      self.release_tab(id)?;
    }
    self.install_sequence(id, resolved, music, version, background, cx);
    if self.drafts.book.contains(id) {
      let dirty = self.drafts.book.dirty(id);
      let (_, tape) = self.edit_tape_mut(background.then_some(id));
      if base {
        tape.historical = Some(1);
        self.prepare_review_head(id, cx);
      } else if dirty {
        tape.mark_new_sequence();
      }
    }
    self.refresh_library_uses(cx);
    Ok(())
  }

  pub(in crate::review) fn install_sequence(
    &mut self,
    id: &str,
    resolved: drafts::Sequence,
    music: Option<music::MusicSettings>,
    version: Option<u64>,
    background: bool,
    cx: &mut Context<Self>,
  ) {
    let tape = tape::SourceTape::for_sequence(id, &self.library.clips, resolved);
    self.install_tape(id, tape, music, version, background, cx);
  }

  pub(in crate::review) fn install_tape(
    &mut self,
    id: &str,
    mut tape: tape::SourceTape,
    music: Option<music::MusicSettings>,
    version: Option<u64>,
    background: bool,
    cx: &mut Context<Self>,
  ) {
    if let Some(view) = self.layer_bookmarks.remove(id) {
      tape.layers.restore(&view, tape.recipe.scene.as_deref());
    }
    tape.baseline_music = music.clone();
    let mut bookmark = self.tab_bookmark(id).unwrap_or_default();
    bookmark.position = bookmark.position.min(tape.duration());
    let tab = Tab {
      tape,
      version,
      bookmark,
      ..Default::default()
    };
    if background {
      self.tabs.insert(id.to_owned(), tab);
      self.restore_tab_music(Some(id), music, cx);
    } else {
      self.show_tab(tab, cx);
      self.restore_music(music, cx);
    }
  }

  pub(super) fn sequence_music_changed(&self) -> bool {
    self.tape.sequence_id.is_some()
      && !self.comparing_versions()
      && self.music.changed_since(self.tape.baseline_music.as_ref())
  }

  pub(super) fn sequence_changed(&self) -> bool {
    self.tape.order_changed() || self.sequence_music_changed()
  }

  // A timing change may switch between the finished mix and the score.
  // Use the commit rules before offering the edit for confirmation.
  pub(super) fn trim_soundtrack(
    &self,
    parked: Option<&str>,
    plan: crate::timing::TrimPlan,
  ) -> Option<SoundtrackChange> {
    let target = self.edit_view(parked);
    let current = target.music.settings().ok()?;
    let seq = self.sequence(target.tape.sequence_id.as_deref()?).ok()?;
    let row = plan.edit.row;
    let mut recipe = std::borrow::Cow::Borrowed(&target.tape.recipe);
    if target.tape.timing().outgoing(row).ripple_ms() > 0 {
      // The proposed fixed blend replaces the old ripple on this pair.
      let from = target.shot_id(target.tape.shot_key(row));
      recipe.to_mut().transitions.retain(|join| join.from != from);
    } else if !plan.changes_source() {
      return None;
    }
    let shots = target
      .tape
      .shots()
      .enumerate()
      .map(|(i, (key, mut source))| {
        plan.adjust(i, &mut source);
        (key, source)
      });
    let next = self.music_for_picture(parked, current.clone(), shots, &recipe);
    if current == next {
      return None;
    }
    Some(match next {
      None => SoundtrackChange::Remove,
      Some(m) if seq.music.as_ref() == Some(&m.path) => SoundtrackChange::Score,
      Some(_) => SoundtrackChange::Mix,
    })
  }

  pub(super) fn music_after_change(
    &self,
    parked: Option<&str>,
    current: Option<music::MusicSettings>,
    shots: impl Iterator<Item = (usize, std::ops::Range<u64>)>,
  ) -> Option<music::MusicSettings> {
    self.music_for_picture(parked, current, shots, &self.edit_view(parked).tape.recipe)
  }

  fn music_for_picture(
    &self,
    parked: Option<&str>,
    current: Option<music::MusicSettings>,
    shots: impl Iterator<Item = (usize, std::ops::Range<u64>)>,
    recipe: &crate::effects::Recipe,
  ) -> Option<music::MusicSettings> {
    let target = self.edit_view(parked);
    let Some(seq) = target
      .tape
      .sequence_id
      .as_deref()
      .and_then(|id| self.sequence(id).ok())
    else {
      return current;
    };
    let imported = current
      .as_ref()
      .into_iter()
      .chain(target.tape.baseline_music.as_ref())
      .filter(|m| Some(&m.path) != seq.music.as_ref())
      .find_map(|m| self.drafts.book.mix_for(&seq.sequence_id, &m.path));
    let imported_shots = imported.map(|edit| edit.project_shots());
    let original = imported_shots.as_ref().unwrap_or(&seq.shots);
    let mix = imported
      .and_then(|e| e.music.as_ref().map(|m| &m.path))
      .or(seq.mix.as_ref());
    let Some(mix) = mix else { return current };
    let timing_matches = imported.map_or_else(
      || !recipe.changes_time(),
      |e| {
        e.effects.same_overlaps(recipe)
          && original
            .iter()
            .all(|s| e.effects.speed(&s.shot_id) == recipe.speed(&s.shot_id))
      },
    );
    let base = timing_matches
      && shots
        .map(|(key, range)| {
          (
            target.shot_id(key),
            target.clip_at(key).segment_id.as_str(),
            range,
          )
        })
        .eq(original.iter().map(|shot| {
          (
            shot.shot_id.as_str(),
            shot.clip_id.as_str(),
            shot.start_ms..shot.end_ms,
          )
        }));
    let locked = |settings: &music::MusicSettings| settings.path == *mix;
    if !base && current.as_ref().is_some_and(locked) {
      return seq.soundtrack(false);
    }
    if base && current == seq.soundtrack(false) && mix.is_file() {
      // Undoing the trim should also restore any level set on the saved mix.
      if let Some(saved) = target.tape.baseline_music.as_ref().filter(|m| locked(m)) {
        return Some(saved.clone());
      }
      if current.is_some() {
        return imported
          .and_then(|e| e.music.clone())
          .or_else(|| seq.soundtrack(true));
      }
    }
    current
  }

  fn match_source(&mut self, shot_id: Option<&str>, cx: &mut Context<Self>) -> Result<(), String> {
    self.can_navigate_project()?;
    let frame = self.shot_source_frame(shot_id)?;
    self.open_library_clip(frame.clip_index, frame.at, cx)
  }

  pub(super) fn shot_source_frame(&self, shot_id: Option<&str>) -> Result<ShotFrame, String> {
    if self.preview.is_none() {
      return Err("Open a sequence first.".into());
    }
    let (row, frame) = if let Some(id) = shot_id {
      let row = self.tape.placements.locate(
        &self.library.clips,
        self.visible.iter().copied(),
        None,
        Some(id),
      )?;
      (row, None)
    } else if self.comparison.active() {
      let (row, at, _) = self
        .comparison
        .note_frame()
        .ok_or("Wait for the selected frame to load.")?;
      (row, Some(at))
    } else {
      (self.active_shot().ok_or("Select a shot first.")?, None)
    };
    let key = self.visible[row];
    let index = self.tape.placements.source(key);
    let shot = self.playback_clip(key);
    let at = if let Some(at) = frame {
      at
    } else if self.selected == Some(key) {
      self
        .review_position(&shot)
        .clamp(shot.start_ms, shot.end_ms - 1)
    } else {
      shot.start_ms
    };
    Ok(ShotFrame {
      row,
      clip_index: index,
      at,
    })
  }

  pub(super) fn open_library_clip(
    &mut self,
    index: usize,
    at: u64,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.can_navigate_project()?;
    self.show_library(cx);
    if !self.files.includes_clip(&self.library.clips[index]) {
      self.restore_before_file_review(cx);
    }
    if !self.visible.contains(&index) {
      self.reset_library_filters(cx);
      self.filter(cx, false);
    }
    let row = self
      .visible
      .iter()
      .position(|&i| i == index)
      .ok_or("Source clip unavailable.")?;
    self.panels.show_pool();
    self.notes.open = false;
    self.seek_row(row, at, 0., cx);
    Ok(())
  }

  fn sequence_size(&self, s: &Sequence) -> (usize, u64) {
    let id = &s.sequence_id;
    if let Some(tape) = self.working_tape(id) {
      (tape.keys().len(), tape.duration())
    } else if let Some((edit, _)) = self.latest_edit(id) {
      edit.summary()
    } else {
      let timing = s.effects.timeline(
        s.shots
          .iter()
          .map(|s| (s.shot_id.as_str(), s.start_ms..s.end_ms)),
      );
      (
        s.shots.len(),
        timing.map(|t| t.duration_ms()).unwrap_or_default(),
      )
    }
  }

  pub(super) fn project_summary(&self) -> Value {
    let Some(project) = &self.project else {
      return Value::Null;
    };
    let sequences: Vec<_> = project
      .sequences
      .iter()
      .map(|s| {
        let id = &s.sequence_id;
        let latest = self.latest_edit(id);
        let (shot_count, duration_ms) = self.sequence_size(s);
        let open = self.tabs.contains_key(id)
          || (!self.comparing_versions() && self.tape.sequence_id.as_ref() == Some(id));
        let bookmark = self.working_bookmark(id);
        let preview = self.tab_revision(id);
        json!({
          "sequence_id": id, "name": s.name, "shot_count": shot_count, "open": open,
          "playhead_ms": bookmark.map(|b| b.position.min(duration_ms)),
          "monitor": bookmark.unwrap_or_default().monitor,
          "history": self.drafts.book.state(id), "preview_revision": preview,
          "displayed_revision": if open {self.drafts.book.displayed(id, preview)} else {None},
          "draft": self.has_draft(id),
          "duration_ms": duration_ms, "latest_version": latest.and_then(|(_, version)| version),
          "export": s.export.as_ref().and_then(|p| p.file_name()).map(|v| v.to_string_lossy())
        })
      })
      .collect();
    json!({"name":project.name,"clip_count":self.library.clips.len(),
      "sequence_id":self.tape.sequence_id,"sequences":sequences,"schema_version":project.schema_version,"snapshots":project.snapshots})
  }

  pub(super) fn agent_project(
    &mut self,
    mut args: Value,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if self.project.is_none() {
      return Err("Open a project manifest first.".into());
    }
    args
      .as_object_mut()
      .ok_or("Invalid project command.")?
      .remove("op");
    let action: Action =
      serde_json::from_value(args).map_err(|_| "Invalid project action or fields.")?;
    if matches!(action, Action::List {}) {
      return Ok(());
    }
    self.project_action(action, window, cx)
  }

  fn project_action(
    &mut self,
    action: Action,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    match action {
      Action::List {} => {}
      Action::Menu { open, sequence_id } => {
        return self.set_sequence_menu(open, sequence_id.as_deref(), window, cx);
      }
      Action::Next {} | Action::Previous {} => {
        let id = self.adjacent_sequence(matches!(action, Action::Previous {}))?;
        self.open_sequence(&id, false, cx)?;
      }
      Action::Focus {} => {
        if !self.offscreen {
          cx.activate(true);
          window.activate_window();
        }
        return Ok(());
      }
      Action::Reload {} => self.reload_project(cx)?,
      Action::Snapshot { name } => self.pin_snapshot(&name, cx)?,
      Action::PreviewSnapshot { name, sequence_id } => {
        let revision = *self
          .project
          .as_ref()
          .and_then(|p| p.snapshots.get(&name))
          .and_then(|entries| entries.get(&sequence_id))
          .ok_or("Unknown sequence or snapshot.")?;
        self.agent_revisions(
          json!({"op":"history","action":"preview","sequence_id":sequence_id,"revision":revision}),
          cx,
        )?;
        return Ok(());
      }
      Action::Open {
        sequence_id,
        base,
        background,
      } => {
        self.prepare_sequence(&sequence_id, base, background, cx)?;
        if background {
          return Ok(());
        }
      }
      Action::Source {
        shot_id,
        segment_id: None,
      } => self.match_source(shot_id.as_deref(), cx)?,
      Action::Source {
        shot_id: None,
        segment_id: Some(id),
      } => {
        let index = self
          .library
          .clips
          .iter()
          .position(|c| c.segment_id == id)
          .ok_or("Unknown source clip.")?;
        self.open_library_clip(index, self.library.clips[index].start_ms, cx)?;
      }
      Action::OpenLayer(target) => self.open_linked_layer(target, window, cx)?,
      Action::MatchFrame {
        sequence_id,
        shot_id,
        clip_id,
        source_ms,
      } => {
        self.match_frame(&sequence_id, &shot_id, &clip_id, source_ms, cx)?;
      }
      Action::Source { .. } => return Err("Choose either a shot or a library clip.".into()),
      Action::Library {} => {
        self.can_navigate_project()?;
        self.show_library(cx);
        self.panels.show_pool();
        self.notes.open = false;
      }
      Action::Replace {
        sequence_id,
        shots,
        background,
      } => {
        let parked = background
          && (self.tabs.contains_key(&sequence_id)
            || self.tape.sequence_id.as_deref() != Some(&sequence_id));
        if !parked {
          self.can_navigate_project()?;
        }
        let base = self.sequence(&sequence_id)?;
        let music = base.soundtrack(shots == base.shots);
        let resolved =
          drafts::Sequence::assemble(&self.library.clips, shots.iter().map(Into::into).collect())?;
        let version = self.latest_edit(&sequence_id).and_then(|(_, v)| v);
        self.release_tab(&sequence_id)?;
        self.install_sequence(&sequence_id, resolved, music, version, parked, cx);
        if parked {
          self
            .tabs
            .get_mut(&sequence_id)
            .unwrap()
            .tape
            .mark_new_sequence();
          self.tabs.get_mut(&sequence_id).unwrap().tape.changed_cut = true;
          return Ok(());
        }
        self.tape.mark_new_sequence();
        self.tape.changed_cut = true;
      }
    }
    self.project_tabs.close();
    self.focus_player(window, cx);
    cx.notify();
    Ok(())
  }

  fn navigate_project(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
    if let Err(message) = self.project_action(action, window, cx) {
      self.drafts.error = Some(message);
      cx.notify();
    }
  }

  pub(super) fn project_bar(
    &self,
    pool: bool,
    inspector: bool,
    width: Pixels,
    cx: &Context<Self>,
  ) -> Option<Div> {
    let project = self.project.as_ref()?;
    let active_index = self.active_sequence_index();
    let active = active_index.map(|i| &project.sequences[i]);
    let export = active.and_then(|s| s.export.clone());
    let compact = width < px(1090.);
    let title = project
      .path
      .file_name()
      .unwrap_or_default()
      .to_string_lossy();
    Some(
      div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(38.))
        .px_2()
        .gap_1()
        .bg(rgb(BASE))
        .border_b_1()
        .border_color(rgb(BORDER))
        .when(width >= px(1200.), |bar| {
          bar.child(
            div()
              .id("project-name")
              .text_color(rgb(TEXT))
              .mx_1()
              .max_w(px(156.))
              .truncate()
              .tooltip(hint(title.into_owned()))
              .child(project.name.clone()),
          )
        })
        .child(self.library_tabs(compact, cx))
        .children(self.shots_tab(cx))
        .children(self.mesh_button(cx))
        .children(self.scene_button(inspector, cx))
        .child(div().w(px(1.)).h(px(16.)).mx_1().bg(rgb(BORDER)))
        .when(project.sequences.len() > 1, |bar| {
          bar.child(self.sequence_menu_button(cx))
        })
        .child(self.sequence_strip(&project.sequences, compact, active_index, cx))
        .when(self.preview.is_some(), |bar| {
          let history = self.history_button(compact, cx);
          let standalone_version = self
            .preview
            .as_ref()
            .and_then(|p| p.version)
            .filter(|_| history.is_none());
          bar
            .children(history)
            .children(self.history_return_button(cx))
            .children(self.timeline_compare_button(cx))
            .when_some(standalone_version, |bar, v| {
              bar.child(
                div()
                  .flex_none()
                  .px_2()
                  .text_color(rgb(ACCENT))
                  .child(format!(
                    "v{v}{}",
                    if self.sequence_changed() { " *" } else { "" }
                  )),
              )
            })
            .when(!self.comparison.active(), |bar| {
              bar.child(self.panel_buttons(pool, inspector, cx))
            })
            .child(
              icon_button(
                "match-source",
                Icon::Match,
                false,
                "Match this frame in Clips    ⇧F",
              )
              .on_click(cx.listener(|v, _, w, cx| {
                v.navigate_project(
                  Action::Source {
                    shot_id: None,
                    segment_id: None,
                  },
                  w,
                  cx,
                )
              })),
            )
            .children(self.file_match_button(cx))
        })
        .when(self.preview.is_none(), |bar| {
          bar.child(self.library_tools(pool, inspector, cx))
        })
        .when_some(export, |bar, file| {
          bar.child(
            icon_button(
              "reveal-export",
              Icon::Folder,
              false,
              "Show export in Finder",
            )
            .on_click(cx.listener(move |_, _, _, cx| cx.reveal_path(&file))),
          )
        }),
    )
  }
}
