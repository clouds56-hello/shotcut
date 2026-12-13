//! A project shares one immutable source library, native viewer and agent
//! connection. A named sequence owns a timeline, never a second clip folder.
use super::*;
use crate::project::Sequence;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
  List {},
  Focus {},
  Reload {},
  Library {},
  Open {
    sequence_id: String,
    #[serde(default)]
    base: bool,
  },
  Source {
    shot_id: Option<String>,
    segment_id: Option<String>,
  },
  Replace {
    sequence_id: String,
    shots: Vec<crate::project::Shot>,
  },
}

impl Sequence {
  fn resolve(&self, clips: &[Clip]) -> Result<drafts::Sequence, String> {
    let mut resolved =
      drafts::Sequence::assemble(clips, self.shots.iter().map(Into::into).collect())?;
    resolved.effects = self.effects.clone();
    Ok(resolved)
  }

  // A final mix is locked to the original cut. A new order or trim needs
  // the camera audio and standalone music instead.
  fn soundtrack(&self, base: bool) -> Option<music::MusicSettings> {
    let mix = self.mix.as_ref().filter(|path| base && path.is_file());
    let path = mix.or(self.music.as_ref())?;
    Some(music::MusicSettings {
      path: path.clone(),
      start_ms: 0,
      enabled: true,
      level: if mix.is_some() { 100 } else { 70 },
      solo: mix.is_some(),
    })
  }
}

impl Review {
  fn sequence(&self, id: &str) -> Result<&Sequence, String> {
    self
      .project
      .as_ref()
      .and_then(|p| p.sequences.iter().find(|s| s.sequence_id == id))
      .ok_or_else(|| "Unknown project sequence.".into())
  }

  pub(super) fn reload_project(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
    self.can_navigate_project()?;
    let previous = self.project.as_ref().ok_or("Open a project first.")?;
    let project = crate::project::Project::load(&previous.path)
      .map_err(|_| "Cannot reload project. Check the manifest and shot lists.")?;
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

  fn can_navigate_project(&self) -> Result<(), String> {
    if self.loading
      || self.flags.saving()
      || self.drafts.busy()
      || self.notes.saving()
      || self.notes.composing()
      || self.scrub.is_some()
      || self.tape.dragging()
      || self.comparison.playing()
      || self.comparison.decoding()
      || (self.music.loading()
        && !(self.tape.sequence_id.is_some()
          && self.music.restoring(self.tape.baseline_music.as_ref())))
    {
      return Err("Finish the current operation before switching views.".into());
    }
    if self.sequence_changed() || self.comparison.adjusted() {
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
    self.can_navigate_project()?;
    let sequence = self.sequence(id)?;
    // Resolve every source before leaving the currently playable timeline.
    let (resolved, music, version) =
      if let Some((number, edit)) = self.drafts.latest.get(id).filter(|_| !base) {
        (
          edit.resolve(&self.library.clips)?,
          edit.music.clone(),
          Some(*number),
        )
      } else {
        (
          sequence.resolve(&self.library.clips)?,
          sequence.soundtrack(!sequence.effects.changes_time()),
          None,
        )
      };
    self.install_sequence(id, resolved, music, version, cx);
    Ok(())
  }

  fn install_sequence(
    &mut self,
    id: &str,
    resolved: drafts::Sequence,
    music: Option<music::MusicSettings>,
    version: Option<u64>,
    cx: &mut Context<Self>,
  ) {
    if let Some(id) = &self.tape.sequence_id {
      self
        .sequence_positions
        .insert(id.clone(), self.tape_position());
    }
    if let Some(saved) = &mut self.preview {
      // Keep the parked source selection and avoid loading a source player
      // between sequences. A new seek will replace the previous decoder.
      saved.version = version;
      self.music.pause();
      self.versions = None;
      self.drafts.clear_copy();
      self.tape = Default::default();
      self.tape.enabled = true;
      self.visible = resolved.indices;
      self.selected = None;
    } else {
      self.park_review(resolved.indices, version, cx);
    }
    self.drafts.error = None;
    self.park_sequence_music();
    self.set_edit_tape(&resolved.trims, resolved.placements, resolved.effects);
    self.tape.sequence_id = Some(id.to_owned());
    self.tape.baseline_music = music.clone();
    self.restore_music(music, cx);
    let position = self
      .sequence_positions
      .get(id)
      .copied()
      .filter(|&t| t < self.tape_duration())
      .unwrap_or(0);
    self.seek_tape(position, 0., cx);
  }

  pub(super) fn sequence_music_changed(&self) -> bool {
    self.tape.sequence_id.is_some()
      && !self.comparing_versions()
      && self
        .music
        .settings()
        .is_ok_and(|current| current != self.tape.baseline_music)
  }

  pub(super) fn sequence_changed(&self) -> bool {
    self.tape.order_changed() || self.sequence_music_changed()
  }

  // Evaluate the retained ranges that will actually play. A comparison can
  // be saved directly, before its proposed edges reach the live timeline.
  pub(super) fn music_after_change(
    &self,
    current: Option<music::MusicSettings>,
    shots: impl Iterator<Item = (usize, std::ops::Range<u64>)>,
  ) -> Option<music::MusicSettings> {
    let Some(seq) = self
      .tape
      .sequence_id
      .as_deref()
      .and_then(|id| self.sequence(id).ok())
    else {
      return current;
    };
    let Some(mix) = &seq.mix else { return current };
    let base = !self.tape.recipe.changes_time()
      && shots
        .map(|(key, range)| {
          (
            self.shot_id(key),
            self.clip_at(key).segment_id.as_str(),
            range,
          )
        })
        .eq(seq.shots.iter().map(|shot| {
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
      if let Some(saved) = self.tape.baseline_music.as_ref().filter(|m| locked(m)) {
        return Some(saved.clone());
      }
      if current.is_some() {
        return seq.soundtrack(true);
      }
    }
    current
  }

  pub(super) fn project_soundtrack_changed(&mut self, cx: &mut Context<Self>) {
    let Ok(current) = self.music.settings() else {
      return;
    };
    let next = self.music_after_change(current.clone(), self.tape_shots());
    if next != current {
      self.restore_music(next, cx);
    }
  }

  fn match_source(&mut self, shot_id: Option<&str>, cx: &mut Context<Self>) -> Result<(), String> {
    self.can_navigate_project()?;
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
    self.open_library_clip(index, at, cx)
  }

  pub(super) fn open_library_clip(
    &mut self,
    index: usize,
    at: u64,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.can_navigate_project()?;
    self.return_to_review(cx);
    if !self.visible.contains(&index) {
      self.search.update(cx, |search, cx| search.clear(cx));
      self.usage = Usage::All;
      self.score = None;
      self.flag_filter = flags::Filter::Any;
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

  pub(super) fn project_summary(&self) -> Value {
    let Some(project) = &self.project else {
      return Value::Null;
    };
    let sequences: Vec<_> = project
      .sequences
      .iter()
      .map(|s| {
        let latest = self.drafts.latest.get(&s.sequence_id);
        let (shot_count, duration_ms) =
          latest.map(|(_, edit)| edit.summary()).unwrap_or_else(|| {
            (
              s.shots.len(),
              s.effects
                .timeline(
                  s.shots
                    .iter()
                    .map(|s| (s.shot_id.as_str(), s.start_ms..s.end_ms)),
                )
                .map(|t| t.duration_ms())
                .unwrap_or_default(),
            )
          });
        json!({"sequence_id":s.sequence_id,"name":s.name,"shot_count":shot_count,
        "duration_ms":duration_ms,"latest_version":latest.map(|(v,_)|v),
        "export":s.export.as_ref().and_then(|p|p.file_name()).map(|v|v.to_string_lossy())})
      })
      .collect();
    json!({"name":project.name,"clip_count":self.library.clips.len(),
      "sequence_id":self.tape.sequence_id,"sequences":sequences})
  }

  pub(super) fn agent_project(
    &mut self,
    mut args: Value,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<Value, String> {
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
      return Ok(self.project_summary());
    }
    self.project_action(action, window, cx)?;
    Ok(self.project_summary())
  }

  fn project_action(
    &mut self,
    action: Action,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    match action {
      Action::List {} => {}
      Action::Focus {} => {
        cx.activate(true);
        window.activate_window();
        return Ok(());
      }
      Action::Reload {} => self.reload_project(cx)?,
      Action::Open { sequence_id, base } => self.open_sequence(&sequence_id, base, cx)?,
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
      Action::Source { .. } => return Err("Choose either a shot or a library clip.".into()),
      Action::Library {} => {
        self.can_navigate_project()?;
        self.return_to_review(cx);
        self.panels.show_pool();
        self.notes.open = false;
      }
      Action::Replace { sequence_id, shots } => {
        self.can_navigate_project()?;
        let base = self.sequence(&sequence_id)?;
        let music = base.soundtrack(shots == base.shots);
        let resolved =
          drafts::Sequence::assemble(&self.library.clips, shots.iter().map(Into::into).collect())?;
        let version = self.drafts.latest.get(&sequence_id).map(|(v, _)| *v);
        self.install_sequence(&sequence_id, resolved, music, version, cx);
        self.tape.mark_new_sequence();
      }
    }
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

  pub(super) fn project_bar(&self, pool: bool, inspector: bool, cx: &Context<Self>) -> Option<Div> {
    let project = self.project.as_ref()?;
    let active = self
      .tape
      .sequence_id
      .as_deref()
      .and_then(|id| self.sequence(id).ok());
    let export = active.and_then(|s| s.export.clone());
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
        .h(px(42.))
        .px_2()
        .gap_1()
        .bg(rgb(BASE))
        .border_b_1()
        .border_color(rgb(BORDER))
        .child(
          div()
            .id("project-name")
            .text_color(rgb(TEXT))
            .mx_1()
            .max_w(px(156.))
            .truncate()
            .tooltip(hint(title.into_owned()))
            .child(project.name.clone()),
        )
        .child(
          button(
            "project-library",
            format!("Library   {}", self.library.clips.len()),
            self.preview.is_none(),
          )
          .flex_none()
          .on_click(cx.listener(|v, _, w, cx| v.navigate_project(Action::Library {}, w, cx))),
        )
        .child(div().w(px(1.)).h(px(16.)).mx_1().bg(rgb(BORDER)))
        .child(
          div()
            .id("project-sequences")
            .flex()
            .items_center()
            .flex_1()
            .min_w(px(0.))
            .gap_1()
            .overflow_x_scroll()
            .children(project.sequences.iter().enumerate().map(|(i, sequence)| {
              let id = sequence.sequence_id.clone();
              let selected = self.tape.sequence_id.as_ref() == Some(&id);
              button(("sequence", i), sequence.name.clone(), selected)
                .flex_none()
                .tooltip(hint(format!("Open sequence · {}", sequence.name)))
                .on_click(cx.listener(move |v, _, w, cx| {
                  v.navigate_project(
                    Action::Open {
                      sequence_id: id.clone(),
                      base: false,
                    },
                    w,
                    cx,
                  )
                }))
            })),
        )
        .when(self.preview.is_some(), |bar| {
          bar
            .when_some(self.preview.as_ref().and_then(|p| p.version), |bar, v| {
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
              button("match-source", "Match source", false)
                .flex_none()
                .tooltip(hint("Find this frame in the source library"))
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
        })
        .when_some(export, |bar, file| {
          bar.child(
            button("reveal-export", "Show export", false)
              .flex_none()
              .tooltip(hint("Reveal the original export in Finder"))
              .on_click(cx.listener(move |_, _, _, cx| cx.reveal_path(&file))),
          )
        }),
    )
  }
}
