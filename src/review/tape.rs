mod clip_gain;
pub(super) use clip_gain::Entry as AudioEntry;
pub(super) use clip_gain::{gain_at, position as gain_position};
mod clip_markers;
mod comparison;
mod cuts;
mod density;
mod display;
pub(super) use display::{OPTIONS_HEIGHT, Track};
mod fades;
mod video;
pub(super) use video::Entry as VideoEntry;
mod hidden;
mod index;
pub(super) use index::EditEvent;
mod lanes;
#[cfg(feature = "visual-tests")]
pub(super) use lanes::MotionLane;
mod map;
mod navigation;
mod navigator;
pub(super) mod number;
mod order;
pub(super) use order::{Descriptions, KeyChange, Subject, describe_music};
mod overview;
mod placements;
mod preload;
pub(super) use preload::PreloadStatus;
use preload::{Neighbors, Preparation};
mod recordings;
mod reuse;
pub(super) use recordings::SourceRequest;
mod ruler;
mod selection;
mod shots;
pub(super) use selection::{GRIP, TimelineMarks, grips};
mod skimming;
pub(super) mod snap;
mod transitions;
pub(super) use placements::Placements;
pub(super) use transitions::{Entry as TransitionEntry, TransitionTrim, duration_from_frames};

use super::viewport::Viewport;
use super::*;
use crate::player::WarmClip;
pub(super) use comparison::{Comparison, Side, Version as CutVersion};
pub(super) use cuts::{CutCommand, PairPass};
use map::TapeMap;
pub(super) use map::{ClipMarker, Cut};
pub(super) use navigation::{Zoom, time_link};
pub(super) const MIN_VIEWPORT_SPAN: u64 = Viewport::MIN_SPAN;

#[derive(Default)]
pub(super) struct SourceTape {
  pub(super) recipe: crate::effects::Recipe,
  pub(super) layers: scene::Selection,
  pub(super) placements: Placements,
  pub(super) sequence_id: Option<String>,
  pub(super) historical: Option<u64>,
  // Lives on the temporary preview tab and never in the sequence recipe.
  pub(super) output_comparison: Option<Box<cut::OutputComparison>>,
  // Only a temporary revision preview owns a return point. Further previews
  // transfer it, so browsing history never builds a chain of suspended tabs.
  pub(super) preview_return: Option<Box<projects::Tab>>,
  pub(super) changed_cut: bool,
  pub(super) baseline_music: Option<music::MusicSettings>,
  pub(super) enabled: bool,
  map: TapeMap,
  viewport: Viewport,
  shot_navigation: shots::Navigation,
  zoom_memory: viewport::ZoomMemory,
  // These marks live on the sequence clock and stay with a parked tab.
  timeline_marks: marks::Marks,
  thumb_grab: Option<f32>,
  detached: bool,
  drag: Option<Drag>,
  pub(super) music_drag: Option<music::Drag>,
  pub(super) transition_drag: Option<transitions::Drag>,
  pub(super) video_drag: Option<video::Drag>,
  pub(super) gain_drag: Option<clip_gain::Drag>,
  pub(super) mixer_drag: Option<mixer::Drag>,
  pub(super) wheel_seek: Option<(u64, std::time::Instant)>,
  order: order::Order,
  hover: Option<Hover>,
  neighbors: Neighbors,
  pub(super) used_neighbor: bool,
  waiting_rate: Option<f32>,
  landing: Option<Landing>,
  cut: Option<Cut>,
  pair_pass: Option<PairPass>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hover {
  Time(u64),
  Key(lanes::Key),
}

impl Hover {
  fn time(self) -> u64 {
    match self {
      Self::Time(ms) => ms,
      Self::Key(key) => key.ms,
    }
  }
}

#[derive(Clone, Copy)]
enum DragTarget {
  Tape,
  Ruler,
  Mark(selection::Handle),
  Key(lanes::Key, gpui::Point<Pixels>),
}

struct Drag {
  // Moving a pinned playhead changes the window underneath the pointer.
  // Resolve the entire gesture on the clock captured at mouse down.
  origin: Viewport,
  target: DragTarget,
  bounds: Bounds<Pixels>,
  time_ms: u64,
  resume_rate: f32,
  down_x: Pixels,
  last_x: Option<Pixels>,
  grid: snap::Grid,
  snapped: Option<snap::Point>,
  last_seek: Option<std::time::Instant>,
}

pub(super) struct Landing {
  pub(super) source_ms: u64,
  rate: f32,
  last_frame: bool,
}

impl Landing {
  pub(super) fn apply(self, player: &mut Player) {
    if self.last_frame {
      // A new player seeks to the exclusive end. A preloaded player can
      // still be at the start. Resolve the sample from the requested end.
      if let Some(frame) = player.frame_at_ms(self.source_ms.saturating_sub(1)) {
        player.pause();
        player.seek(frame.start);
      }
    } else if self.rate != 0. {
      player.shuttle(self.rate);
    }
  }
}

impl SourceTape {
  pub(super) fn shot_range(&self, row: usize) -> Option<std::ops::Range<u64>> {
    self.map.entry(row).map(|entry| entry.source.clone())
  }

  pub(super) fn shots(&self) -> impl ExactSizeIterator<Item = (usize, std::ops::Range<u64>)> + '_ {
    self
      .map
      .entries()
      .iter()
      .map(|e| (e.index, e.source.clone()))
  }

  // Validation, dry-run identities and history must use the same handles.
  pub(super) fn shots_after_trim(
    &self,
    trim: Option<crate::timing::TrimPlan>,
  ) -> impl ExactSizeIterator<Item = (usize, std::ops::Range<u64>)> + '_ {
    self
      .shots()
      .enumerate()
      .map(move |(row, (key, mut range))| {
        if let Some(plan) = trim {
          plan.adjust(row, &mut range);
        }
        (key, range)
      })
  }

  pub(super) fn keys(&self) -> impl ExactSizeIterator<Item = usize> + '_ {
    self.map.entries().iter().map(|e| e.index)
  }

  // Build this index only for maps viewed alongside a source. Replacing
  // the map after an edit also invalidates every cached placement.
  pub(super) fn recording_shots<'a>(
    &'a self,
    clips: &[Clip],
    file: &str,
  ) -> impl Iterator<Item = (usize, &'a std::ops::Range<u64>)> + 'a {
    let rows = self.map.by_recording.get_or_init(|| {
      let mut rows = std::collections::HashMap::<String, Vec<usize>>::new();
      for (row, key) in self.keys().enumerate() {
        let name = clips[self.placements.source(key)].recording_name();
        rows.entry(name.to_owned()).or_default().push(row);
      }
      rows
    });
    rows
      .get(file)
      .into_iter()
      .flatten()
      .map(|&row| (row, &self.map.entries()[row].source))
  }

  pub(super) fn shot_name<'a>(&'a self, clips: &'a [Clip], key: usize) -> &'a str {
    self
      .placements
      .shot_id(key)
      .unwrap_or(&clips[self.placements.source(key)].segment_id)
  }

  pub(super) fn duration(&self) -> u64 {
    self.map.duration_ms()
  }

  pub(super) fn monitor_cut_end(&self) -> Option<u64> {
    self.cut.map(|c| c.end_ms)
  }
  pub(super) fn checks(&self) -> &scene::Checks {
    &self.map.checks
  }

  pub(super) fn checks_mut(&mut self) -> &mut scene::Checks {
    &mut self.map.checks
  }

  pub(super) fn picture_token(&self) -> &std::sync::Arc<()> {
    &self.map.picture
  }

  pub(super) fn timing(&self) -> &crate::timing::Timeline {
    self.map.timing()
  }

  pub(super) fn note_position(
    &self,
    index: usize,
    source_ms: u64,
    preferred_ms: Option<u64>,
  ) -> Option<(usize, u64)> {
    let row = self.map.row(index)?;
    let entry = self.map.entry(row)?;
    if !entry.source.contains(&source_ms) {
      return None;
    }
    // A freeze can show a single source frame for many output frames.
    // Retain its reviewed instant only while the same shot still maps to it.
    let timing = self.timing();
    if let Some(time) = preferred_ms
      && (timing.start_ms(row)..timing.end_ms(row)).contains(&time)
      && let Some(at) = timing.source_at(row, time as f64)
      && (at.round() as u64).min(entry.source.end - 1) == source_ms
    {
      return Some((row, time));
    }
    Some((row, self.map.position(row, source_ms)?))
  }

  pub(super) fn audio_indices(&self) -> Vec<usize> {
    if !self.enabled {
      return Vec::new();
    }
    let rows = self
      .map
      .visible_entries(self.viewport.start(), self.viewport.end());
    if rows.len() > waveforms::MAX_VISIBLE {
      return Vec::new();
    }
    self.map.entries()[rows]
      .iter()
      .map(|entry| entry.index)
      .collect()
  }

  pub(super) fn park(&mut self) {
    // Keep the user's framing, including a viewport panned off the playhead.
    // Decoders and in-flight playback commands belong to the outgoing pass.
    self.neighbors = Neighbors::default();
    self.hover = None;
    self.landing = None;
    self.waiting_rate = None;
    self.clear_cut();
  }

  pub(super) fn has_markers(&self) -> bool {
    self.enabled && self.map.has_markers()
  }

  pub(super) fn for_sequence(id: &str, clips: &[Clip], resolved: drafts::Sequence) -> Self {
    let mut tape = Self::for_edit(
      clips,
      &resolved.indices,
      &resolved.trims,
      resolved.placements,
      resolved.effects,
    );
    tape.sequence_id = Some(id.to_owned());
    tape
  }

  pub(super) fn for_edit(
    clips: &[Clip],
    visible: &[usize],
    trims: &std::collections::HashMap<usize, std::ops::Range<u64>>,
    placements: Placements,
    recipe: crate::effects::Recipe,
  ) -> Self {
    let map = Self::edit_map(clips, visible, trims, &placements, &recipe);
    Self {
      layers: scene::Selection::for_scene(recipe.scene.is_some()),
      recipe,
      placements,
      enabled: true,
      viewport: Viewport::fit(map.duration_ms()),
      map,
      ..Self::default()
    }
  }

  fn edit_map(
    clips: &[Clip],
    visible: &[usize],
    trims: &std::collections::HashMap<usize, std::ops::Range<u64>>,
    placements: &Placements,
    recipe: &crate::effects::Recipe,
  ) -> TapeMap {
    let shots = visible.iter().map(|&key| {
      let c = &clips[placements.source(key)];
      (
        key,
        trims.get(&key).cloned().unwrap_or(c.start_ms..c.end_ms),
      )
    });
    TapeMap::from_timed_shots(clips, placements, shots, recipe).expect("validated edit")
  }

  pub(super) fn match_comparison_window(&mut self, view: Viewport) {
    self.viewport = view.resized(self.duration());
  }

  pub(super) fn relink_sources(&mut self, clips: &[Clip]) {
    self.map.relink_sources(clips);
    self.neighbors = Neighbors::default();
    self.used_neighbor = false;
    if let Some(tab) = self.preview_return.as_mut() {
      tab.tape.relink_sources(clips);
    }
  }

  pub(super) fn rebuild(&mut self, clips: &[Clip], visible: &[usize]) {
    self.set_map(TapeMap::new(clips, visible));
  }

  // New clips append to the source tape. Earlier entries, including any
  // decoder handoff or user drag already in progress, keep their positions.
  pub(super) fn extend_library(&mut self, clips: &[Clip], visible: &[usize]) {
    self.map = TapeMap::new(clips, visible);
    self.viewport = self.viewport.resized(self.map.duration_ms());
  }

  fn set_map(&mut self, map: TapeMap) {
    self.map = map;
    self.timeline_marks = Default::default();
    self.viewport = Viewport::fit(self.map.duration_ms());
    self.zoom_memory = Default::default();
    self.cancel();
    self.neighbors = Neighbors::default();
  }

  pub(super) fn reset_clip(&mut self) {
    self.cancel();
    self.neighbors = Neighbors::default();
    self.used_neighbor = false;
    self.landing = None;
  }

  // An explicit transport action wins over an in-progress handoff.
  pub(super) fn cancel(&mut self) {
    self.cancel_shot_scrub();
    self.stop_autoplay();
    self.cancel_move();
    self.music_drag = None;
    self.transition_drag = None;
    self.video_drag = None;
    self.gain_drag = None;
    self.mixer_drag = None;
    self.drag = None;
    self.wheel_seek = None;
    self.thumb_grab = None;
    self.detached = false;
    self.hover = None;
  }

  fn clear_cut(&mut self) {
    self.cut = None;
    self.pair_pass = None;
  }

  pub(super) fn stop_autoplay(&mut self) {
    self.clear_cut();
    self.waiting_rate = None;
    if let Some(landing) = &mut self.landing {
      landing.rate = 0.;
    }
  }

  pub(super) fn handoff_pending(&self) -> bool {
    self.waiting_rate.is_some()
  }

  pub(super) fn active_rate(&self) -> Option<f32> {
    self.waiting_rate.or_else(|| {
      self
        .landing
        .as_ref()
        .map(|target| target.rate)
        .filter(|rate| *rate != 0.)
    })
  }

  #[cfg(feature = "visual-tests")]
  pub(super) fn ruler_drag_x(&self) -> Option<Pixels> {
    let drag = self.drag.as_ref()?;
    if matches!(drag.target, DragTarget::Ruler) {
      drag.last_x
    } else {
      None
    }
  }

  pub(super) fn dragging(&self) -> bool {
    self.drag.is_some()
      || self.scrubbing_shot()
      || self.music_drag.is_some()
      || self.transition_drag.is_some()
      || self.video_drag.is_some()
      || self.gain_drag.is_some()
      || self.mixer_drag.is_some()
      || self.thumb_grab.is_some()
      || self.moving_shot()
      || self.wheel_seek.is_some()
  }

  pub(super) fn resume_follow(&mut self) {
    self.detached = false;
  }

  pub(super) fn requested_time(&self) -> Option<u64> {
    self.landing.as_ref().map(|target| target.source_ms)
  }

  pub(super) fn restore_paused(&mut self, source_ms: u64) {
    self.land_at(source_ms, 0., false);
  }

  pub(super) fn land_at(&mut self, source_ms: u64, rate: f32, last_frame: bool) {
    self.landing = Some(Landing {
      source_ms,
      rate,
      last_frame,
    });
  }

  pub(super) fn take_landing(&mut self) -> Option<Landing> {
    self.landing.take()
  }

  pub(super) fn at_edge(&self, snapshot: &Snapshot, rate: f32) -> bool {
    self.enabled
      && snapshot.ready
      && ((rate > 0. && snapshot.source_ms == snapshot.end_ms)
        || (rate < 0. && snapshot.source_ms == snapshot.start_ms))
  }
}

impl Review {
  pub(super) fn review_position(&self, clip: &Clip) -> u64 {
    // Once the native player accepts a pending seek it owns the target,
    // even before the first frame attaches to the viewer.
    if self.snapshot.ready
      || self.snapshot.seeking
      || self.tape.requested_time().is_some()
      || (matches!(self.media, MediaState::Failed(_)) && self.snapshot.source_ms >= clip.start_ms)
    {
      self.source_position(clip)
    } else {
      self.selected_time(clip)
    }
  }

  pub(super) fn jump_marker(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
    if self.preview.is_some() {
      if self.step_index_marker(forward, window, cx).is_ok() {
        self.select_timeline(cx);
        self.focus_player(window, cx);
      }
      return;
    }
    let Some(row) = self.current_row() else {
      return;
    };
    let Some(clip) = self.current() else { return };
    let source_ms = self.review_position(clip);
    let selected = self.point_index.filter(|_| {
      self
        .point(clip)
        .is_some_and(|point| point.time_ms == source_ms)
    });
    let Some((target, point)) = self
      .tape
      .map
      .adjacent_marker(row, source_ms, selected, forward)
    else {
      return;
    };
    if target == row || self.tape.enabled {
      self.open_marker(target, point, window, cx);
    }
  }

  pub(super) fn open_marker(
    &mut self,
    row: usize,
    point: usize,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let Some(&index) = self.visible.get(row) else {
      return;
    };
    if self.clip_at(index).time_points.get(point).is_none() {
      return;
    }
    self.select(index, cx);
    self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
    self.set_point(Some(point), window, cx);
  }

  pub(super) fn toggle_tape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.clear_skim(cx);
    self.tape.hover = None;
    self.tape.enabled = !self.tape.enabled;
    self.tape.cancel();
    self.tape.neighbors = Neighbors::default();
    if let Some(t) = self.monitor_position() {
      self.open_monitor(t, self.snapshot.rate, cx)
    }
    self.sync_music(cx);
    self.status = None;
    self.focus_player(window, cx);
    cx.notify();
  }

  pub(super) fn current_row(&self) -> Option<usize> {
    self.tape.map.row(self.selected?)
  }

  pub(super) fn clip_at(&self, index: usize) -> &Clip {
    &self.library.clips[self.tape.placements.source(index)]
  }

  pub(super) fn shot_id(&self, key: usize) -> &str {
    self
      .tape
      .placements
      .shot_id(key)
      .unwrap_or(&self.clip_at(key).segment_id)
  }

  // Show the same name as Shots. Keep the stable id available for a
  // handoff even when the strip is too short to display both.
  pub(super) fn shot_title(&self, key: usize) -> &str {
    let id = self.shot_id(key);
    self.shot_caption(id).unwrap_or(id)
  }

  pub(super) fn shot_tip(&self, key: usize) -> String {
    let id = self.shot_id(key);
    let title = self.shot_title(key);
    if title == id {
      id.to_owned()
    } else {
      format!("{title}  ·  {id}")
    }
  }

  // Player items use the retained range. Thumbnails, comparison handles
  // and audio caches keep the full source so a later edit can extend it.
  pub(super) fn playback_clip(&self, index: usize) -> Clip {
    let mut clip = self.clip_at(index).clone();
    if let Some(entry) = self
      .tape
      .map
      .row(index)
      .and_then(|row| self.tape.map.entry(row))
    {
      clip.start_ms = entry.source.start;
      clip.end_ms = entry.source.end;
    }
    clip
  }

  pub(super) fn tape_shots(&self) -> impl Iterator<Item = (usize, std::ops::Range<u64>)> + '_ {
    self.tape.shots()
  }

  pub(super) fn set_edit_tape(
    &mut self,
    trims: &std::collections::HashMap<usize, std::ops::Range<u64>>,
    placements: Placements,
    recipe: crate::effects::Recipe,
  ) {
    let map = SourceTape::edit_map(
      &self.library.clips,
      &self.visible,
      trims,
      &placements,
      &recipe,
    );
    self.tape.recipe = recipe;
    self.tape.layers.refresh(self.tape.recipe.scene.as_deref());
    self.tape.placements = placements;
    self.tape.set_map(map);
  }

  pub(super) fn compare_at(
    &mut self,
    incoming: usize,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let cut = self
      .tape
      .map
      .cut_at(incoming)
      .ok_or("That shot has no incoming cut.")?;
    self.compare_cut(cut, window, cx);
    Ok(())
  }

  pub(super) fn resume_join(&mut self, incoming: usize, cx: &mut Context<Self>) {
    if let Some(cut) = self.tape.map.cut_at(incoming) {
      self.load_join(cut, cx);
    }
  }

  pub(super) fn music_position(&self) -> Option<u64> {
    if !self.snapshot.ready
      || self.snapshot.seeking
      || self.snapshot.rate != 1.
      || self.snapshot.error.is_some()
      || self.tape.drag.is_some()
      || self.tape.moving_shot()
    {
      return None;
    }
    if self.comparison.active() {
      self
        .comparison
        .music_position(&self.tape.map, self.snapshot.source_ms)
    } else {
      self
        .tape
        .map
        .position(self.current_row()?, self.snapshot.source_ms)
    }
  }

  pub(super) fn tape_duration(&self) -> u64 {
    self.tape.duration()
  }

  pub(super) fn transport_rate(&self) -> f32 {
    self.tape.active_rate().unwrap_or(self.snapshot.rate)
  }

  pub(super) fn stop_handoff(&mut self, cx: &mut Context<Self>) -> bool {
    self.tape.clear_cut();
    if self.snapshot.playing
      && !self.snapshot.ready
      && let Ok(player) = &mut self.player
    {
      player.pause();
      self.refresh_player(cx);
      return true;
    }
    if self.tape.active_rate().is_none() {
      return false;
    }
    self.tape.stop_autoplay();
    cx.notify();
    true
  }

  pub(super) fn follow_tape(&mut self, boundary: Option<f32>, cx: &mut Context<Self>) {
    if self.comparison.active()
      || !self.snapshot.ready
      || self.loading
      || self.scrub.is_some()
      || self.tape.drag.is_some()
      || self.tape.moving_shot()
      || self.snapshot.audition.is_some()
    {
      return;
    }
    let continuous = if self.files.active() {
      self.files.file_tape_enabled()
    } else {
      self.tape.enabled
    };
    // Preparing the next item in single-clip mode must never start it.
    if !continuous {
      self.tape.waiting_rate = None;
    } else if let Some(rate) = boundary {
      self.tape.waiting_rate = Some(rate);
    }
    let Some((index, prepared, rate)) = self.poll_neighbors(continuous, cx) else {
      return;
    };
    self.media_generation += 1;
    let row = if self.files.active() {
      self.select_warm_file(index, cx);
      None
    } else {
      self.selected = Some(index);
      self.inspector_scroll = gpui::ScrollHandle::new();
      self.point_index = None;
      self.marks = marks::Marks::default();
      self.status = None;
      let row = self.current_row();
      if let Some(row) = row {
        self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
      }
      row
    };
    let Ok(player) = &mut self.player else { return };
    self.tape.used_neighbor = false;
    self.media = match prepared {
      Preparation::Loaded(mut warm, aspect_ratio) => {
        if let Some(cut) = self.tape.cut
          && self.visible.get(cut.incoming) == Some(&index)
          && rate > 0.
        {
          warm.preview_intro(cut.end_ms - cut.join_ms);
        }
        let delay = row
          .and_then(|row| self.tape.map.entry(row))
          .and_then(|entry| self.music.handoff_delay(entry.start_ms));
        if player.swap(&mut warm, rate, delay) {
          self.tape.used_neighbor = true;
          MediaState::Loaded { aspect_ratio }
        } else {
          player.unload();
          MediaState::Failed("Could not switch to the prepared clip.".into())
        }
      }
      Preparation::Failed(error) => {
        player.unload();
        MediaState::Failed(error)
      }
      Preparation::Opening => unreachable!(),
    };
    self.snapshot = player.snapshot();
    cx.notify();
  }

  // Restart from the far edge only on explicit play. Natural playback stops
  // after the final result, and an audition always stops inside its own clip.
  pub(super) fn start_at_cut(&mut self, rate: f32, cx: &mut Context<Self>) -> bool {
    if self.files.active() {
      return self.start_file_tape(rate, cx);
    }
    if !self.tape.at_edge(&self.snapshot, rate) || self.visible.len() < 2 {
      return false;
    }
    if self.tape_neighbor(rate < 0.).is_some() {
      if let Ok(player) = &mut self.player {
        player.pause();
        self.snapshot = player.snapshot();
      }
      self.follow_tape(Some(rate), cx);
    } else {
      self.seek_tape(
        if rate > 0. {
          0
        } else {
          self.tape.map.duration_ms()
        },
        rate,
        cx,
      );
    }
    cx.notify();
    true
  }

  pub(super) fn tape_edge(&mut self, last: bool, cx: &mut Context<Self>) {
    self.seek_tape(if last { self.tape.map.duration_ms() } else { 0 }, 0., cx);
  }

  // A successful swap has no pending file-open callback to consume a landing.
  pub(in crate::review) fn finish_native_switch(
    &mut self,
    source_ms: u64,
    rate: f32,
    last_frame: bool,
    cx: &mut Context<Self>,
  ) {
    if matches!(self.media, MediaState::Loading) {
      self.tape.land_at(source_ms, rate, last_frame);
    } else if matches!(self.media, MediaState::Loaded { .. })
      && let Ok(player) = &mut self.player
    {
      Landing {
        source_ms,
        rate,
        last_frame,
      }
      .apply(player);
      self.refresh_player(cx);
    }
  }

  pub(super) fn step_across_cut(&mut self, back: bool, cx: &mut Context<Self>) -> bool {
    let Some(entry) = self.current_row().and_then(|row| self.tape.map.entry(row)) else {
      return false;
    };
    if back {
      if self.snapshot.source_ms > self.snapshot.start_ms || entry.start_ms == 0 {
        return false;
      }
      self.move_selection(-1, cx);
      if let Some(target) = self.current_row().and_then(|row| self.tape.map.entry(row)) {
        self.finish_native_switch(target.source.end, 0., true, cx);
      }
    } else {
      if entry.end_ms == self.tape.map.duration_ms()
        || !self
          .player
          .as_ref()
          .ok()
          .and_then(Player::frame_bounds)
          .is_some_and(|frame| frame.end == self.snapshot.end_ms)
      {
        return false;
      }
      self.seek_tape(entry.end_ms, 0., cx);
    }
    true
  }

  pub(super) fn seek_tape(&mut self, time_ms: u64, rate: f32, cx: &mut Context<Self>) {
    self.seek_with_prediction(time_ms, rate, None, cx);
  }

  // Only explicit clip and edit steps predict a repeat. Arbitrary seeks
  // and drag events keep the normal idle delay.
  pub(super) fn seek_with_prediction(
    &mut self,
    time_ms: u64,
    rate: f32,
    predicted_ms: Option<u64>,
    cx: &mut Context<Self>,
  ) {
    let Some((row, source_ms)) = self.tape.map.playback_at(time_ms, rate) else {
      return;
    };
    let rate =
      if (rate < 0. && time_ms == 0) || (rate > 0. && time_ms >= self.tape.map.duration_ms()) {
        0.
      } else {
        rate
      };
    self.clear_monitor_audition();
    if self.use_monitor() {
      self.open_monitor_with_prediction(time_ms, rate, predicted_ms, cx);
    } else {
      self.seek_native(row, source_ms, rate, cx)
    }
  }

  pub(super) fn seek_row(&mut self, row: usize, source_ms: u64, rate: f32, cx: &mut Context<Self>) {
    self.clear_monitor_audition();
    if self.use_monitor() {
      if let Some(t) = self.tape.map.position(row, source_ms) {
        self.open_monitor(t, rate, cx)
      }
      return;
    }
    self.seek_native(row, source_ms, rate, cx)
  }

  fn seek_native(&mut self, row: usize, source_ms: u64, rate: f32, cx: &mut Context<Self>) {
    if self.monitor_position().is_some() {
      self.reset_monitor(cx);
      self.selected = None
    }
    let Some(&index) = self.visible.get(row) else {
      return;
    };
    self.comparison.clear(cx);
    self.tape.cancel();
    self.tape.take_landing();
    self.point_index = None;
    self.scrub = None;
    self.restore = None;
    self.status = None;
    self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
    let changed = self.selected != Some(index);
    self.select(index, cx);
    if matches!(self.media, MediaState::Loading) {
      self.tape.land_at(source_ms, rate, false);
    } else if matches!(self.media, MediaState::Loaded { .. })
      && let Ok(player) = &mut self.player
    {
      if !changed || !self.tape.used_neighbor || self.snapshot.source_ms != source_ms {
        player.pause();
        player.seek(source_ms);
      }
      if rate != 0. {
        player.shuttle(rate);
      }
      self.refresh_player(cx);
    }
    cx.notify();
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn pause_cancels_a_queued_handoff_in_either_direction() {
    for rate in [1., -2.] {
      let mut tape = SourceTape {
        waiting_rate: Some(rate),
        ..SourceTape::default()
      };
      assert!(tape.handoff_pending());
      assert_eq!(tape.active_rate(), Some(rate));
      tape.stop_autoplay();
      assert!(!tape.handoff_pending());
      assert_eq!(tape.active_rate(), None);
    }
  }

  #[test]
  fn pausing_an_explicit_load_keeps_the_requested_frame() {
    let mut tape = SourceTape {
      landing: Some(Landing {
        source_ms: 350,
        rate: 1.,
        last_frame: false,
      }),
      ..SourceTape::default()
    };
    assert!(!tape.handoff_pending());
    assert_eq!(tape.active_rate(), Some(1.));
    tape.stop_autoplay();
    assert_eq!(tape.active_rate(), None);
    assert_eq!(tape.requested_time(), Some(350));
  }
}
