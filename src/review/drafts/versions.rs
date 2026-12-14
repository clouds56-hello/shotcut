pub(super) mod agent;
mod mapping;
mod replay;
mod view;

use super::*;
use mapping::{Miss, Mode, Timeline};
use std::{
  mem,
  sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
  },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
  A,
  B,
}

impl Side {
  fn other(self) -> Self {
    match self {
      Self::A => Self::B,
      Self::B => Self::A,
    }
  }

  fn label(self) -> &'static str {
    match self {
      Self::A => "A",
      Self::B => "B",
    }
  }
}

pub(super) struct Request(Arc<AtomicBool>);

impl Drop for Request {
  fn drop(&mut self) {
    self.0.store(true, Ordering::Relaxed);
  }
}

struct Prepared {
  versions: [u64; 2],
  edits: [Edit; 2],
  music: music::PreparedPair,
}

impl Prepared {
  fn read(
    directory: &Path,
    versions: [u64; 2],
    saved: [Option<Edit>; 2],
    cancelled: &AtomicBool,
  ) -> Result<Self, String> {
    let read = |version, stored: Option<Edit>| -> Result<Edit, String> {
      let edit: Edit = stored
        .map_or_else(|| store::read(directory, version), Ok)
        .map_err(|_| format!("Could not read edit v{version}. Refresh the clip folder."))?;
      edit
        .validate()
        .map_err(|error| format!("Edit v{version}. {error}"))?;
      Ok(edit)
    };
    let [a, b] = saved;
    let edits = [read(versions[0], a)?, read(versions[1], b)?];
    let music =
      music::PreparedPair::prepare(edits.each_ref().map(|edit| edit.music.clone()), cancelled)?;
    Ok(Self {
      versions,
      edits,
      music,
    })
  }
}

struct Version {
  number: u64,
  timeline: Timeline,
  mix: String,
}

impl Version {
  fn new(
    number: u64,
    sequence: &model::Sequence,
    clips: &[Clip],
    edit: &Edit,
  ) -> Result<Self, String> {
    let shots = sequence.indices.iter().map(|&key| {
      let clip_index = sequence.placements.source(key);
      let clip = &clips[clip_index];
      let source = sequence
        .trims
        .get(&key)
        .cloned()
        .unwrap_or(clip.start_ms..clip.end_ms);
      (key, clip_index, sequence.placements.shot_id(key), source)
    });
    let timing = sequence.effects.timeline(
      shots
        .clone()
        .map(|(_, index, id, source)| (id.unwrap_or(&clips[index].segment_id), source)),
    )?;
    let timeline = Timeline::timed(edit.sequence_id.as_deref(), shots, timing);
    let mix = edit.music.as_ref().map_or_else(
      || "No music".into(),
      |track| {
        let name = track.path.file_name().unwrap_or_default().to_string_lossy();
        if !track.enabled {
          format!("{name}   Off")
        } else {
          let solo = if track.solo { "Solo   " } else { "" };
          format!("{name}   {solo}{}%   {:+} ms", track.level, track.start_ms)
        }
      },
    );
    Ok(Self {
      number,
      timeline,
      mix,
    })
  }
}

// The active tape, music and visible rows stay in Review, so normal scrubbing,
// shuttle playback, cut previews and waveform caching use the same pipeline.
pub(in crate::review) struct Session {
  versions: [Version; 2],
  active: Side,
  mode: Mode,
  other_tape: tape::SourceTape,
  other_indices: Vec<usize>,
  other_music: music::Music,
}

impl Session {
  fn version(&self, side: Side) -> &Version {
    &self.versions[side as usize]
  }

  fn target(&self, position: u64) -> Result<u64, Miss> {
    let from = &self.version(self.active).timeline;
    let to = &self.version(self.active.other()).timeline;
    from.target(position, to, self.mode)
  }
}

impl Drafts {
  fn version_label(&self, version: u64) -> String {
    self
      .owner(version)
      .map_or_else(|| format!("v{version}"), |id| format!("{id} · v{version}"))
  }

  // Keep automatic comparisons within a sequence. Explicit references can
  // still cross sequences, for example to compare two alternate edits.
  pub(super) fn reference_index(&self) -> Option<usize> {
    let selected = self.selected()?;
    if let Some(index) = self
      .reference
      .filter(|&i| i != self.selected && i < self.versions.len())
    {
      return Some(index);
    }
    let same = |&i: &usize| self.owner(self.versions[i]) == self.owner(selected);
    (0..self.selected)
      .rev()
      .chain(self.selected + 1..self.versions.len())
      .find(same)
  }

  fn step_reference(&self, forward: bool) -> Option<usize> {
    let index = self.reference_index().unwrap_or(self.selected);
    let step = if forward { 1 } else { -1 };
    let next = index.checked_add_signed(step)?;
    let next = if next == self.selected {
      next.checked_add_signed(step)?
    } else {
      next
    };
    (next < self.versions.len()).then_some(next)
  }
}

impl Review {
  pub(in crate::review) fn comparing_versions(&self) -> bool {
    self.versions.is_some()
  }

  pub(in crate::review) fn cancel_version_load(&mut self, cx: &mut Context<Self>) -> bool {
    if self.drafts.preparing.take().is_none() {
      return false;
    }
    cx.notify();
    true
  }

  pub(in crate::review) fn compare_versions(
    &mut self,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if !self.can_open_edit() {
      return;
    }
    let Some(reference) = self.drafts.reference_index() else {
      return;
    };
    let versions = [
      self.drafts.versions[reference],
      self.drafts.versions[self.drafts.selected],
    ];
    self.focus_player(window, cx);
    self.drafts.error = None;
    let directory = self.clips_dir.clone();
    let token = Arc::new(AtomicBool::new(false));
    self.drafts.preparing = Some(Request(token.clone()));
    let cancelled = token.clone();
    let saved = versions.map(|v| self.drafts.book.saved.get(&v).cloned());
    let work =
      cx.background_spawn(async move { Prepared::read(&directory, versions, saved, &cancelled) });
    cx.spawn(async move |view, cx| {
      let result = work.await;
      let _ = view.update(cx, |view, cx| {
        let Some(_request) = view
          .drafts
          .preparing
          .take_if(|pending| Arc::ptr_eq(&pending.0, &token))
        else {
          return;
        };
        view.drafts.error = result.and_then(|pair| view.enter_versions(pair, cx)).err();
        cx.notify();
      });
    })
    .detach();
    cx.notify();
  }

  fn enter_versions(&mut self, pair: Prepared, cx: &mut Context<Self>) -> Result<(), String> {
    if !self.can_open_edit() {
      return Err("The viewer changed while loading. Select A/B again.".into());
    }
    let clips = &self.library.clips;
    let resolve = |side: usize| {
      let number = pair.versions[side];
      let edit = &pair.edits[side];
      let sequence = edit
        .resolve(clips)
        .map_err(|error| format!("Edit v{number}. {error}"))?;
      Ok::<_, String>((Version::new(number, &sequence, clips, edit)?, sequence))
    };
    let (a, reference) = resolve(0)?;
    let (b, selected) = resolve(1)?;
    let [other_music, active_music] = pair.music.open()?;
    let mut other_tape = tape::SourceTape::for_edit(
      clips,
      &reference.indices,
      &reference.trims,
      reference.placements,
      reference.effects,
    );
    other_tape.sequence_id = pair.edits[0].sequence_id.clone();
    other_tape.baseline_music = pair.edits[0].music.clone();
    self.park_review(selected.indices, Some(b.number), cx);
    self.set_edit_tape(&selected.trims, selected.placements, selected.effects);
    self.tape.sequence_id = pair.edits[1].sequence_id.clone();
    self.tape.baseline_music = pair.edits[1].music.clone();
    self.music = active_music;
    self.versions = Some(Session {
      versions: [a, b],
      active: Side::B,
      mode: Mode::Source,
      other_tape,
      other_indices: reference.indices,
      other_music,
    });
    self.seek_tape(0, 0., cx);
    self.sync_music(cx);
    Ok(())
  }

  fn version_position(&self) -> u64 {
    let time = self.tape_position();
    if let Some(session) = &self.versions
      && session.mode == Mode::Source
      && !self.tape.dragging()
    {
      return session
        .version(session.active)
        .timeline
        .held_position(time, self.selected);
    }
    time
  }

  fn set_version_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
    if let Some(session) = &mut self.versions {
      session.mode = mode;
      cx.notify();
    }
  }

  fn switch_version(&mut self, side: Side, restart: bool, cx: &mut Context<Self>) {
    let Some(session) = &self.versions else {
      return;
    };
    if restart {
      self.show_version(side, 0, 1., cx);
    } else if session.active != side
      && let Ok(time) = session.target(self.version_position())
    {
      self.show_version(side, time, self.transport_rate(), cx);
    }
  }

  fn show_version(&mut self, side: Side, time: u64, rate: f32, cx: &mut Context<Self>) {
    if self.tape.dragging() || self.scrub.is_some() {
      return;
    }
    let position = self.version_position();
    let Some(session) = &mut self.versions else {
      return;
    };
    if session.active == side {
      self.seek_tape(time, rate, cx);
      return;
    }
    let current = &session.version(session.active).timeline;
    let next = &session.version(side).timeline;
    let same_range =
      current
        .locate(position)
        .zip(next.locate(time))
        .is_some_and(|((i, _), (j, _))| {
          let old = &current.spans()[i];
          let new = &next.spans()[j];
          old.key == new.key
            && old.clip_index == new.clip_index
            && old.source == new.source
            && self.selected == Some(old.key)
        });
    let Some(preview) = &mut self.preview else {
      return;
    };
    preview.version = Some(session.version(side).number);
    self.music.pause();
    // An in-flight neighbor from the old tape can have the same library
    // index but a different trim, even when the current frame is reusable.
    self.media_generation += 1;
    self.tape.park();
    mem::swap(&mut self.music, &mut session.other_music);
    mem::swap(&mut self.visible, &mut session.other_indices);
    mem::swap(&mut self.tape, &mut session.other_tape);
    session.active = side;
    self.tape.resume_follow();
    self.drafts.clear_copy();
    // A source match within the same retained range needs no player seek.
    // A different trim requires a fresh native item even for the same file.
    if !same_range || !self.snapshot.ready || self.snapshot.error.is_some() {
      self.selected = None;
    }
    if self.selected.is_none()
      || self.tape_position() != time
      || self.snapshot.rate != rate
      || self.snapshot.audition.is_some()
    {
      self.seek_tape(time, rate, cx);
    }
    self.sync_music(cx);
    cx.notify();
  }

  pub(super) fn edit_active_version(&mut self, cx: &mut Context<Self>) {
    if self.tape.dragging() || self.scrub.is_some() {
      return;
    }
    if let Some(id) = self.tape.sequence_id.clone()
      && let Err(message) = self.release_tab(&id)
    {
      self.drafts.error = Some(message);
      cx.notify();
      return;
    }
    let time = self.version_position();
    let Some(session) = self.versions.take() else {
      return;
    };
    let number = session.version(session.active).number;
    self.tape.historical = self.drafts.book.by_version(number);
    if let Some(selected) = self.drafts.versions.iter().position(|&v| v == number) {
      self.drafts.select_version(selected);
    }
    self.seek_tape(time, 0., cx);
  }

  pub(in crate::review) fn version_key(
    &mut self,
    key: &str,
    shift: bool,
    held: bool,
    cx: &mut Context<Self>,
  ) -> bool {
    let Some(session) = &self.versions else {
      return false;
    };
    if !(matches!(key, "a" | "b" | "tab" | "s" | "m" | "q" | "e")
      || matches!(key, "h" | "c") && shift)
    {
      return false;
    }
    if !held {
      match key {
        "a" => self.switch_version(Side::A, shift, cx),
        "b" => self.switch_version(Side::B, shift, cx),
        "tab" => self.switch_version(session.active.other(), false, cx),
        "s" if !shift => self.set_version_mode(
          if session.mode == Mode::Source {
            Mode::Time
          } else {
            Mode::Source
          },
          cx,
        ),
        "e" if !shift => self.edit_active_version(cx),
        "c" if shift => self.play_version_cuts(cx),
        _ => {}
      }
    }
    true
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn references_follow_the_sequence_until_the_reviewer_chooses_another() {
    let mut d = Drafts::default();
    d.versions = vec![1, 3, 4, 7, 9];
    d.owners = [(1, "one"), (3, "two"), (4, "one"), (7, "three"), (9, "two")]
      .map(|(n, id)| (n, id.to_owned()))
      .into();
    d.follow_version(9);
    assert_eq!(d.reference_index(), Some(1));
    d.reference = d.step_reference(true);
    assert_eq!(d.reference_index(), Some(2));
    d.follow_version(7);
    assert_eq!(d.reference_index(), None);
    assert_eq!(d.step_reference(false), Some(2));
    assert_eq!(d.step_reference(true), Some(4));
    d.follow_version(1);
    assert_eq!(d.reference_index(), Some(2));
    d.follow_version(4);
    assert_eq!(d.reference_index(), Some(0));
  }

  #[test]
  fn reference_picker_skips_the_selected_edit_and_missing_numbers() {
    let mut drafts = Drafts::default();
    drafts.versions = vec![2, 4, 8, 10];
    drafts.selected = 2;
    assert_eq!(drafts.reference_index(), Some(1));
    assert_eq!(drafts.step_reference(true), Some(3));
    drafts.reference = Some(3);
    assert_eq!(drafts.step_reference(false), Some(1));
    drafts.selected = 3;
    assert_eq!(drafts.reference_index(), Some(2));
    drafts.selected = 0;
    drafts.reference = None;
    assert_eq!(drafts.reference_index(), Some(1));
    assert_eq!(drafts.step_reference(false), None);
    drafts.versions.truncate(1);
    assert_eq!(drafts.reference_index(), None);
  }
}
