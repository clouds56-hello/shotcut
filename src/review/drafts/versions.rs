pub(super) mod agent;
mod changes;
mod inspector;
mod mapping;
mod replay;
mod view;
mod wipe;
mod working;

use super::*;
use crate::render;
use mapping::{Frame, Miss, Mode, Timeline};
use std::{
  mem,
  sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
  },
};
use wipe::Wipe;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub(in crate::review::drafts) enum Side {
  A,
  B,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum Layout {
  Split,
  Single,
  Wipe,
}

impl Layout {
  fn paired(self) -> bool {
    self != Self::Single
  }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
struct Pair {
  a: Option<u64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  reference_revision: Option<u64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  reference_sequence: Option<String>,
  b: Option<u64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  timeline: Option<working::Origin>,
}

#[derive(Clone)]
pub(super) enum Choice {
  Automatic,
  Version(u64),
  Revision(u64),
  Sequence(String, Option<u64>),
}

impl Pair {
  fn choice(&self) -> Choice {
    if let Some(id) = &self.reference_sequence {
      Choice::Sequence(id.clone(), self.reference_revision)
    } else if let Some(r) = self.reference_revision {
      Choice::Revision(r)
    } else {
      self.a.map_or(Choice::Automatic, Choice::Version)
    }
  }

  fn recorded(&self, side: Side) -> Option<u64> {
    match side {
      Side::A => self.reference_revision,
      Side::B => self.timeline.as_ref()?.revision,
    }
  }

  fn revision(&self, side: Side, book: &cut::Book) -> Option<u64> {
    self
      .recorded(side)
      .or_else(|| book.by_version(self.number(side)?))
  }

  fn saved(a: u64, b: u64) -> Self {
    Self {
      a: Some(a),
      reference_revision: None,
      reference_sequence: None,
      b: Some(b),
      timeline: None,
    }
  }

  fn number(&self, side: Side) -> Option<u64> {
    match side {
      Side::A => self.a,
      Side::B => self.b,
    }
  }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
struct Settings {
  #[serde(flatten)]
  pair: Pair,
  side: Side,
  matching: Mode,
  layout: Layout,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  wipe: Option<Wipe>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
struct ListPosition {
  row: usize,
  offset_px: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub(in crate::review) struct SavedComparison {
  #[serde(flatten)]
  settings: Settings,
  tape_ms: u64,
  monitor: render::View,
  // A comparison opened inside History has three separate playheads.
  // The working cut already uses the normal workspace bookmark.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  preview_bookmark: Option<resume::Bookmark>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  change_list: Option<ListPosition>,
  edits_key: String,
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
  selection: Pair,
  edits: [Edit; 2],
  edits_key: String,
  changes: Option<changes::Changes>,
  music: music::PreparedPair,
}

impl Prepared {
  fn read(
    directory: &Path,
    pair: Pair,
    saved: [Option<Edit>; 2],
    expected: Option<&str>,
    cancelled: &AtomicBool,
  ) -> Result<Self, String> {
    let read = |version: u64, stored: Option<Edit>| -> Result<Edit, String> {
      let edit: Edit = stored
        .map_or_else(|| store::read(directory, version), Ok)
        .map_err(|_| format!("Could not read edit v{version}. Refresh the clip folder."))?;
      edit
        .validate()
        .map_err(|error| format!("Edit v{version}. {error}"))?;
      Ok(edit)
    };
    let [a, b] = saved;
    let current = if pair.timeline.is_some() {
      b.ok_or("Missing timeline snapshot.")?
    } else {
      read(pair.b.ok_or("Missing saved version B.")?, b)?
    };
    let reference = match pair.a {
      Some(v) => read(v, a)?,
      None => a.ok_or("Missing reference revision.")?,
    };
    let edits = [reference, current];
    // Display numbers can be reassigned when documents are added or removed.
    // Check both immutable edits once, before opening either soundtrack.
    let edits_key = control::fingerprint(&edits);
    if expected.is_some_and(|key| key != edits_key) {
      return Err("The compared edits changed. Choose the two sides again.".into());
    }
    let changes = changes::Changes::between(&edits, &pair, &edits_key)?;
    let music =
      music::PreparedPair::prepare(edits.each_ref().map(|edit| edit.music.clone()), cancelled)?;
    Ok(Self {
      selection: pair,
      edits,
      edits_key,
      changes,
      music,
    })
  }
}

struct Version {
  timeline: Arc<Timeline>,
  mix: String,
}

impl Version {
  fn new(sequence: &model::Sequence, clips: &[Clip], edit: &Edit) -> Result<Self, String> {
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
    let timing =
      sequence
        .effects
        .timeline_with_media(shots.clone().map(|(_, index, id, source)| {
          (
            id.unwrap_or(&clips[index].segment_id),
            source,
            (&clips[index]).into(),
          )
        }))?;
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
      timeline: Arc::new(timeline),
      mix,
    })
  }
}

// The active tape, music and visible rows stay in Review, so normal scrubbing,
// shuttle playback, cut previews and waveform caching use the same pipeline.
pub(in crate::review) struct Session {
  pair: Pair,
  versions: [Version; 2],
  edits_key: String,
  changes: Option<changes::Changes>,
  change_list: Option<gpui::ListState>,
  active: Side,
  mode: Mode,
  layout: Layout,
  wipe: Wipe,
  wipe_drag: Option<wipe::Drag>,
  track_scroll: gpui::ScrollHandle,
  other_tape: tape::SourceTape,
  other_indices: Vec<usize>,
  other_music: music::Music,
}

/// The comparison worker follows one transport. It borrows no UI state and
/// renders the other edit without opening a second soundtrack.
pub(in crate::review) struct Reference {
  pub(in crate::review) plan: render::Plan,
  mapping: ReferenceMapping,
}

enum ReferenceMapping {
  Layer {
    track: Option<usize>,
    isolated: bool,
  },
  Pin(std::ops::Range<u64>),
  Output {
    clock: render::clock::Output,
    file: render::output::Poster,
  },
  Versions {
    from: Arc<Timeline>,
    to: Arc<Timeline>,
    mode: Mode,
  },
}

// Both sides may be unnamed edits with identical source clocks and
// different pixels. A change of which mix is active keeps their identities.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::review) struct VersionFrame {
  side: Side,
  number: Option<u64>,
  revision: Option<u64>,
  frame: Frame,
}

impl Reference {
  pub(in crate::review) fn layer(plan: render::Plan, track: Option<usize>, isolated: bool) -> Self {
    Self {
      plan,
      mapping: ReferenceMapping::Layer { track, isolated },
    }
  }

  pub(in crate::review) fn pin(plan: render::Plan, range: std::ops::Range<u64>) -> Self {
    Self {
      plan,
      mapping: ReferenceMapping::Pin(range),
    }
  }

  pub(in crate::review) fn output(
    plan: render::Plan,
    clock: render::clock::Output,
    file: render::output::Poster,
  ) -> Self {
    Self {
      plan,
      mapping: ReferenceMapping::Output { clock, file },
    }
  }

  pub(in crate::review) fn output_clock(&self) -> Option<render::clock::Output> {
    match &self.mapping {
      ReferenceMapping::Output { clock, .. } => Some(*clock),
      _ => None,
    }
  }

  pub(in crate::review) fn still_available(&self) -> bool {
    match &self.mapping {
      ReferenceMapping::Output { file, .. } => file.path().is_some(),
      _ => true,
    }
  }

  pub(in crate::review) fn isolated_layer(&self) -> bool {
    matches!(
      self.mapping,
      ReferenceMapping::Layer {
        track: Some(_),
        isolated: true
      }
    )
  }

  pub(in crate::review) fn follows_time(&self) -> bool {
    !matches!(
      self.mapping,
      ReferenceMapping::Versions {
        mode: Mode::Source,
        ..
      }
    )
  }

  pub(in crate::review) fn picture(
    &self,
    time: u64,
    view: render::View,
  ) -> Option<(u64, render::View)> {
    match &self.mapping {
      ReferenceMapping::Layer { track, .. } => {
        // V1 spans the sequence. For an upper track the reference has
        // no picture in a gap, even if other tracks are still visible.
        if let Some(index) = *track {
          self
            .plan
            .recipe
            .scene
            .as_ref()?
            .tracks
            .get(index)?
            .at(time)?;
        }
        Some((time, view))
      }
      ReferenceMapping::Pin(range) => range.contains(&time).then_some((time, view)),
      ReferenceMapping::Output { clock, file } => {
        let sample = clock.sample(time)?;
        // Check the saved identity on the worker, including after a seek.
        if file.path().as_deref()? != self.plan.shots.first()?.path {
          return None;
        }
        Some((sample.file_ms, render::View::Program))
      }
      ReferenceMapping::Versions { from, to, mode } => {
        let matched = from.match_frame(Frame { time, view }, to, *mode).ok()?;
        Some((
          matched.time.min(to.duration().saturating_sub(1)),
          matched.view,
        ))
      }
    }
  }
}

impl Session {
  pub(in crate::review) fn relink_sources(&mut self, clips: &[Clip]) {
    self.other_tape.relink_sources(clips);
  }

  fn settings(&self) -> Settings {
    Settings {
      pair: self.pair.clone(),
      side: self.active,
      matching: self.mode,
      layout: self.layout,
      wipe: (self.layout == Layout::Wipe).then_some(self.wipe),
    }
  }

  // Elapsed-time matching clamps the shorter clock at its end so either
  // side remains selectable. A held picture is useful context, but it is
  // no longer a sample at the same time as the other side.
  fn held_end(&self, at: u64) -> Option<Side> {
    if self.mode != Mode::Time {
      return None;
    }
    let a = self.version(Side::A).timeline.duration();
    let b = self.version(Side::B).timeline.duration();
    (a != b && at >= a.min(b)).then_some(if a < b { Side::A } else { Side::B })
  }

  fn aligned(&self, active: Frame) -> bool {
    self.held_end(active.time).is_none() && self.target(active).is_ok()
  }

  fn last_common_ms(&self) -> Option<u64> {
    if self.mode != Mode::Time {
      return None;
    }
    let end = self.versions.iter().map(|v| v.timeline.duration()).min()?;
    // The duration itself is an addressable endpoint, not a picture. Use
    // the last sample of the intersection, including a partial final frame.
    (end > 0).then(|| render::clock::Grid::default().frame(end, end).start)
  }

  // Show the clocks and recovery actions side by side until the requested
  // wipe has two matching pictures again.
  fn displayed_layout(&self, active: Frame) -> Layout {
    if self.layout == Layout::Wipe && !self.aligned(active) {
      Layout::Split
    } else {
      self.layout
    }
  }

  pub(in crate::review) fn frames(&self, at: u64, view: render::View) -> [Option<VersionFrame>; 2] {
    let frame = |side, frame| VersionFrame {
      side,
      revision: self.pair.recorded(side),
      number: self.pair.number(side),
      frame,
    };
    let active = Frame { time: at, view };
    let other = self
      .layout
      .paired()
      .then(|| self.target(active).ok())
      .flatten();
    [
      Some(frame(self.active, active)),
      other.map(|target| frame(self.active.other(), target)),
    ]
  }

  fn version(&self, side: Side) -> &Version {
    &self.versions[side as usize]
  }

  fn tape<'a>(&'a self, active: &'a tape::SourceTape, side: Side) -> &'a tape::SourceTape {
    if self.active == side {
      active
    } else {
      &self.other_tape
    }
  }

  fn all_hidden(&self, tape: &tape::SourceTape, side: Side, frame: Frame) -> bool {
    let tape = self.tape(tape, side);
    let time = frame.time.min(tape.duration().saturating_sub(1));
    tape
      .recipe
      .scene
      .as_ref()
      .is_some_and(|s| s.all_hidden_at(time))
  }

  fn picture(&self, active: Frame, side: Side) -> Result<Frame, Miss> {
    if side == self.active {
      Ok(active)
    } else {
      self.target(active)
    }
  }

  fn target(&self, active: Frame) -> Result<Frame, Miss> {
    let from = &self.version(self.active).timeline;
    let to = &self.version(self.active.other()).timeline;
    from.match_frame(active, to, self.mode)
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

  pub(in crate::review) fn saved_comparison(&self) -> Option<SavedComparison> {
    let session = self.versions.as_ref()?;
    Some(SavedComparison {
      settings: session.settings(),
      tape_ms: self.resume_timeline_ms(),
      monitor: self.resume_monitor_view(),
      preview_bookmark: session
        .pair
        .timeline
        .as_ref()
        .filter(|origin| origin.preview)
        .and_then(|origin| self.tab_bookmark(&origin.sequence_id)),
      change_list: session.change_list.as_ref().map(|list| {
        let top = list.logical_scroll_top();
        ListPosition {
          row: top.item_ix,
          offset_px: f32::from(top.offset_in_item).round() as u16,
        }
      }),
      edits_key: session.edits_key.clone(),
    })
  }

  pub(in crate::review) fn resume_comparison(
    &mut self,
    saved: SavedComparison,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let pair = saved.settings.pair.clone();
    if let Some(origin) = &pair.timeline {
      if origin.preview {
        let rev = origin.revision.ok_or("Missing preview revision.")?;
        self.preview_checked(&origin.sequence_id, rev, cx, |_| Ok(()))?;
        if let Some(mut bookmark) = saved.preview_bookmark {
          let tab = self
            .tabs
            .get_mut(&origin.sequence_id)
            .ok_or("Missing history preview.")?;
          bookmark.position = bookmark.position.min(tab.tape.duration());
          tab.bookmark = bookmark;
        }
      }
      self.open_sequence(&origin.sequence_id, false, cx)?;
      if self.timeline_pair(pair.choice())? != pair {
        return Err("The timeline changed. Start a new comparison from this edit.".into());
      }
      return self.prepare_versions(pair, Some(saved), cx);
    }
    if pair.reference_revision.is_some() || pair.reference_sequence.is_some() {
      return Err("A revision comparison needs its source timeline.".into());
    }
    let a = pair.a.ok_or("Missing saved version A.")?;
    let b = pair.b.ok_or("Missing saved version B.")?;
    if !self.can_open_edit()
      || a == b
      || [a, b]
        .iter()
        .any(|v| self.drafts.versions.binary_search(v).is_err())
    {
      return Err("The saved comparison is unavailable. Choose two versions to compare.".into());
    }
    self.prepare_versions(pair, Some(saved), cx)
  }

  pub(in crate::review) fn paired_versions(&self) -> bool {
    self.versions.as_ref().is_some_and(|s| s.layout.paired())
  }

  pub(in crate::review) fn comparable_versions(&self) -> bool {
    self
      .versions
      .as_ref()
      .is_some_and(|s| s.layout.paired() && s.aligned(self.version_frame()))
  }

  pub(in crate::review) fn version_reference(&self) -> Result<Option<Reference>, String> {
    let Some(session) = self.versions.as_ref().filter(|s| s.layout.paired()) else {
      return Ok(None);
    };
    let view = control::EditView {
      tape: &session.other_tape,
      music: &session.other_music,
      clips: &self.library.clips,
      position: 0,
    };
    Ok(Some(Reference {
      plan: self.build_render_plan(view, false, false)?,
      mapping: ReferenceMapping::Versions {
        from: session.version(session.active).timeline.clone(),
        to: session.version(session.active.other()).timeline.clone(),
        mode: session.mode,
      },
    }))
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
    let pair = Pair::saved(
      self.drafts.versions[reference],
      self.drafts.versions[self.drafts.selected],
    );
    self.focus_player(window, cx);
    if let Err(message) = self.prepare_versions(pair, None, cx) {
      self.drafts.error = Some(message);
      cx.notify();
    }
  }

  fn prepare_versions(
    &mut self,
    pair: Pair,
    resume: Option<SavedComparison>,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let b = if pair.timeline.is_some() {
      Some(self.comparison_snapshot()?)
    } else {
      pair.b.and_then(|v| self.drafts.book.saved_edit(v).cloned())
    };
    let mut saved = [
      pair.a.and_then(|v| self.drafts.book.saved_edit(v).cloned()),
      b,
    ];
    let archived = match (&pair.timeline, pair.reference_revision, pair.a) {
      (Some(origin), Some(revision), None) => Some(
        self.drafts.book.comparison_reader(
          pair
            .reference_sequence
            .as_deref()
            .unwrap_or(&origin.sequence_id),
          revision,
        )?,
      ),
      _ => None,
    };
    self.drafts.error = None;
    let directory = self.clips_dir.clone();
    let token = Arc::new(AtomicBool::new(false));
    self.drafts.preparing = Some(Request(token.clone()));
    let cancelled = token.clone();
    let work = cx.background_spawn(async move {
      if let Some(read) = archived {
        saved[0] = Some(read(&directory)?);
      }
      let key = resume.as_ref().map(|saved| saved.edits_key.as_str());
      Prepared::read(&directory, pair, saved, key, &cancelled).map(|pair| (pair, resume))
    });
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
        view.drafts.error = result
          .and_then(|(pair, resume)| view.enter_versions(pair, resume, cx))
          .err();
        cx.notify();
      });
    })
    .detach();
    cx.notify();
    Ok(())
  }

  fn enter_versions(
    &mut self,
    pair: Prepared,
    resume: Option<SavedComparison>,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let working = pair.selection.timeline.is_some();
    if working {
      if self.timeline_pair(pair.selection.choice())? != pair.selection
        || !self.comparison_snapshot()?.same_cut(&pair.edits[1])
      {
        return Err("The timeline changed while loading. Start the comparison again.".into());
      }
    } else if !self.can_open_edit() {
      return Err("The viewer changed while loading. Start the comparison again.".into());
    }
    let clips = &self.library.clips;
    let resolve = |side: Side| {
      let edit = &pair.edits[side as usize];
      let sequence = edit
        .resolve(clips)
        .map_err(|error| format!("Version {}. {error}", side.label()))?;
      let version = Version::new(&sequence, clips, edit)?;
      let mut tape = tape::SourceTape::for_edit(
        clips,
        &sequence.indices,
        &sequence.trims,
        sequence.placements,
        sequence.effects,
      );
      // Keep the shot neighborhood visible on both snapshots without sharing
      // scroll handles or zoom history with the parked working timeline.
      if working {
        tape.match_comparison_window(self.projected_viewport());
      }
      tape.sequence_id = edit.sequence_id.clone();
      tape.baseline_music = edit.music.clone();
      Ok::<_, String>((version, tape, sequence.indices))
    };
    let (a, tape_a, indices_a) = resolve(Side::A)?;
    let (b, tape_b, indices_b) = resolve(Side::B)?;
    let [music_a, music_b] = pair.music.open(self.offscreen)?;
    // Start directly on the saved side. Its frame may have no source match
    // in the other edit, so switching from B after a seek would lose it.
    let active = resume.as_ref().map_or(Side::B, |s| s.settings.side);
    let versions = [a, b];
    let selected = pair.selection.number(active);
    let mut sides = [(tape_a, indices_a, music_a), (tape_b, indices_b, music_b)];
    if active == Side::B {
      sides.swap(0, 1);
    }
    let [
      (tape, indices, music),
      (other_tape, other_indices, other_music),
    ] = sides;
    let mut position = 0;
    let mut mode = Mode::Time;
    let mut layout = Layout::Split;
    let mut wipe = Wipe::default();
    if working {
      position = self
        .resume_timeline_ms()
        .min(versions[1].timeline.duration());
      let frame = Frame {
        time: position,
        view: render::View::Program,
      };
      if pair.selection.reference_sequence.is_none()
        && versions[1]
          .timeline
          .match_frame(frame, &versions[0].timeline, Mode::Source)
          .is_ok()
      {
        mode = Mode::Source;
      }
      self.park_tab();
      self.preview.as_mut().expect("parked timeline").version = selected;
      self.visible = indices;
      self.selected = None;
      self.drafts.clear_copy();
      self.prepare_monitor_view(render::View::Program);
    } else {
      self.park_review(indices, selected, cx);
    }
    let mut change_list = None;
    if let Some(saved) = resume {
      change_list = saved
        .change_list
        .and_then(|top| pair.changes.as_ref()?.open_list(top));
      position = saved
        .tape_ms
        .min(versions[active as usize].timeline.duration());
      mode = saved.settings.matching;
      layout = saved.settings.layout;
      wipe = saved.settings.wipe.unwrap_or_default();
      self.prepare_monitor_view(saved.monitor);
    }
    self.tape = tape;
    self.music = music;
    self.versions = Some(Session {
      pair: pair.selection,
      versions,
      edits_key: pair.edits_key,
      changes: pair.changes,
      change_list,
      active,
      mode,
      layout,
      wipe,
      wipe_drag: None,
      track_scroll: gpui::ScrollHandle::new(),
      other_tape,
      other_indices,
      other_music,
    });
    self.seek_tape(position, 0., cx);
    self.sync_music(cx);
    Ok(())
  }

  fn version_frame(&self) -> Frame {
    Frame {
      time: self.version_position(),
      view: self.monitor_view(),
    }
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

  // Apply side, layout and matching together so an agent request starts at
  // most one new pair of decoders. Validate before changing any setting.
  fn configure_versions(
    &mut self,
    side: Side,
    mode: Mode,
    layout: Layout,
    wipe: Wipe,
    cx: &mut Context<Self>,
  ) -> Result<(), &'static str> {
    if self.tape.dragging() || self.scrub.is_some() {
      return Err("Finish scrubbing before changing comparison settings.");
    }
    let position = self.tape_position();
    let view = self.monitor_view();
    let session = self
      .versions
      .as_mut()
      .ok_or("Open an A/B comparison first.")?;
    let switching = side != session.active;
    let target = if switching {
      let from = &session.version(session.active).timeline;
      let to = &session.version(side).timeline;
      let time = if mode == Mode::Source {
        from.held_position(position, self.selected)
      } else {
        position
      };
      from
        .match_frame(Frame { time, view }, to, mode)
        .map_err(Miss::message)?
    } else {
      Frame {
        time: position,
        view,
      }
    };
    // Split and wipe consume exactly the same decoded pair. Moving the
    // divider or changing its direction must not seek or reset a loop.
    let refresh =
      session.layout.paired() != layout.paired() || (layout.paired() && session.mode != mode);
    session.mode = mode;
    session.layout = layout;
    session.wipe = wipe;
    if switching {
      self.follow_monitor_input(target.view);
      self.show_version(side, target.time, self.transport_rate(), cx);
    } else if refresh {
      self.open_monitor(position, self.transport_rate(), cx);
    }
    cx.notify();
    Ok(())
  }

  fn set_version_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
    if let Some(session) = &self.versions {
      let _ = self.configure_versions(session.active, mode, session.layout, session.wipe, cx);
    }
  }

  fn toggle_version_layout(&mut self, wipe: bool, cx: &mut Context<Self>) {
    if let Some(session) = &self.versions {
      let layout = match (session.layout, wipe) {
        (Layout::Wipe, true) => Layout::Split,
        (_, true) => Layout::Wipe,
        (Layout::Split, false) => Layout::Single,
        (_, false) => Layout::Split,
      };
      let _ = self.configure_versions(session.active, session.mode, layout, session.wipe, cx);
    }
  }

  fn switch_version(&mut self, side: Side, restart: bool, cx: &mut Context<Self>) {
    let Some(session) = &self.versions else {
      return;
    };
    if restart {
      self.show_version(side, 0, 1., cx);
    } else if session.active != side {
      let _ = self.configure_versions(side, session.mode, session.layout, session.wipe, cx);
    }
  }

  fn show_version(&mut self, side: Side, time: u64, rate: f32, cx: &mut Context<Self>) {
    if self.tape.dragging() || self.scrub.is_some() {
      return;
    }
    let Some(session) = &mut self.versions else {
      return;
    };
    if session.active == side {
      self.seek_tape(time, rate, cx);
      return;
    }
    let Some(preview) = &mut self.preview else {
      return;
    };
    preview.version = session.pair.number(side);
    self.music.pause();
    // A placement key can refer to different footage on the other tape.
    self.media_generation += 1;
    self.tape.park();
    mem::swap(&mut self.music, &mut session.other_music);
    mem::swap(&mut self.visible, &mut session.other_indices);
    mem::swap(&mut self.tape, &mut session.other_tape);
    session.active = side;
    self.tape.resume_follow();
    self.drafts.clear_copy();
    // Identical source intervals can still have different grades, motion,
    // transitions and mixes. Always start the newly active render plan.
    self.selected = None;
    self.seek_tape(time, rate, cx);
    self.sync_music(cx);
    cx.notify();
  }

  pub(super) fn edit_active_version(&mut self, cx: &mut Context<Self>) {
    if self.tape.dragging() || self.scrub.is_some() {
      return;
    }
    if self.comparison_origin().is_some() {
      self.drafts.error = self.return_to_timeline(true, cx).err();
      cx.notify();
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
    let number = session
      .pair
      .number(session.active)
      .expect("saved comparison");
    self.tape.historical = self.drafts.book.by_version(number);
    if let Some(id) = self.tape.sequence_id.clone() {
      self.prepare_review_head(&id, cx);
    }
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
    if !(matches!(key, "a" | "b" | "tab" | "s" | "m" | "q" | "e" | "d")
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
        "d" => self.toggle_version_layout(shift, cx),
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
