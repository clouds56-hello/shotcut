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
mod index;
pub(super) use index::EditEvent;
mod lanes;
mod map;
mod navigation;
mod navigator;
mod number;
mod order;
mod overview;
mod placements;
mod recordings;
mod reuse;
pub(super) use recordings::SourceRequest;
mod ruler;
mod selection;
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
pub(super) use navigation::Zoom;
pub(super) const MIN_VIEWPORT_SPAN: u64 = Viewport::MIN_SPAN;

#[derive(Default)]
pub(super) struct SourceTape {
  pub(super) recipe: crate::effects::Recipe,
  pub(super) placements: Placements,
  pub(super) sequence_id: Option<String>,
  pub(super) historical: Option<u64>,
  // Only a temporary revision preview owns a return point. Further previews
  // transfer it, so browsing history never builds a chain of suspended tabs.
  pub(super) preview_return: Option<Box<projects::Tab>>,
  pub(super) changed_cut: bool,
  pub(super) baseline_music: Option<music::MusicSettings>,
  pub(super) enabled: bool,
  map: TapeMap,
  viewport: Viewport,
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
  neighbor: Option<Neighbor>,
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

struct Neighbor {
  request: std::rc::Rc<()>,
  path: PathBuf,
  range: Option<std::ops::Range<u64>>,
  index: usize,
  reverse: bool,
  state: Preparation,
}

enum Preparation {
  Opening,
  Loaded(WarmClip, f32),
  Failed(String),
}

impl Preparation {
  fn ready(&mut self) -> bool {
    match self {
      Self::Opening => false,
      Self::Failed(_) => true,
      Self::Loaded(warm, _) => match warm.prepare() {
        Ok(ready) => ready,
        Err(error) => {
          *self = Self::Failed(error);
          true
        }
      },
    }
  }
}

pub(super) struct Landing {
  pub(super) source_ms: u64,
  rate: f32,
  last_frame: bool,
}

impl Landing {
  pub(super) fn apply(self, player: &mut Player) {
    if self.last_frame {
      player.step_frame(-1);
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
    self.neighbor = None;
    self.hover = None;
    self.landing = None;
    self.waiting_rate = None;
    self.clear_cut();
  }

  pub(super) fn has_markers(&self) -> bool {
    self.enabled && self.map.has_markers()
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
    self.neighbor = None;
  }

  pub(super) fn reset_clip(&mut self) {
    self.cancel();
    self.neighbor = None;
    self.used_neighbor = false;
    self.landing = None;
  }

  pub(super) fn neighbor_ready(&self) -> bool {
    self
      .neighbor
      .as_ref()
      .is_some_and(|n| matches!(&n.state, Preparation::Loaded(warm, _) if warm.ready()))
  }

  // A manual selection must not inherit autoplay, an old trim or a file
  // with the same list index after a rescan. Never wait for speculative work.
  pub(super) fn take_prepared(
    &mut self,
    index: usize,
    path: &std::path::Path,
    range: Option<std::ops::Range<u64>>,
  ) -> Option<WarmClip> {
    let next = self.neighbor.as_mut()?;
    if next.index != index
      || next.reverse
      || next.path != path
      || next.range != range
      || self.landing.is_some()
      || !next.state.ready()
    {
      return None;
    }
    match self.neighbor.take()?.state {
      Preparation::Loaded(warm, _) => Some(warm),
      _ => None,
    }
  }

  // An explicit transport action wins over an in-progress handoff.
  pub(super) fn cancel(&mut self) {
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
    if self.snapshot.ready || self.snapshot.seeking || self.tape.requested_time().is_some() {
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
    self.tape.neighbor = None;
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

  fn tape_neighbor(&self, reverse: bool) -> Option<usize> {
    if self.files.active() {
      return if self.files.file_tape_enabled() {
        self.files.adjacent_file(reverse, false)
      } else {
        self.files.next_visible_file()
      };
    }
    let row = self
      .current_row()?
      .checked_add_signed(if reverse { -1 } else { 1 })?;
    self.tape.map.entry(row).map(|item| item.index)
  }

  // Only the next visible item is decoded offscreen. Filters and directory
  // changes discard it, and a late result cannot start a different clip.
  fn prepare_neighbor(&mut self, index: usize, reverse: bool, cx: &mut Context<Self>) {
    if self
      .tape
      .neighbor
      .as_ref()
      .is_some_and(|n| n.index == index && n.reverse == reverse)
    {
      return;
    }
    let (path, clip) = if self.files.active() {
      let Some(path) = self.files.path(index) else {
        return;
      };
      (path.to_owned(), None)
    } else {
      let Some(path) = self.source_dir.clone() else {
        return;
      };
      (path, Some(self.playback_clip(index)))
    };
    // A rescan can reuse the same row for another recording while the
    // original asset is still opening on the background executor.
    let request = std::rc::Rc::new(());
    let generation = self.media_generation;
    let (media_path, range) = if let Some(clip) = &clip {
      let Ok(media_path) = clip.media_path(&path) else {
        return;
      };
      (media_path, Some(clip.start_ms..clip.end_ms))
    } else {
      (path.clone(), None)
    };
    self.tape.neighbor = Some(Neighbor {
      request: request.clone(),
      path: media_path,
      range,
      index,
      reverse,
      state: Preparation::Opening,
    });
    let work = cx.background_spawn(async move {
      match clip {
        Some(clip) => media::prepare_media(&path, &clip),
        None => media::prepare_file(&path),
      }
    });
    cx.spawn(async move |view, cx| {
      let result = work.await;
      let _ = view.update(cx, |view, cx| {
        let Some(next) = &mut view.tape.neighbor else {
          return;
        };
        if view.media_generation != generation
          || !std::rc::Rc::ptr_eq(&next.request, &request)
          || !matches!(next.state, Preparation::Opening)
        {
          return;
        }
        let Ok(player) = &view.player else { return };
        next.state = result
          .and_then(|asset| {
            let aspect_ratio = asset.aspect_ratio;
            player
              .warm(asset, reverse)
              .map(|warm| Preparation::Loaded(warm, aspect_ratio))
          })
          .unwrap_or_else(Preparation::Failed);
        view.refresh_player(cx);
      });
    })
    .detach();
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
    let rate = self.transport_rate();
    let reverse = continuous
      && if rate == 0. {
        self.tape.neighbor.as_ref().is_some_and(|n| n.reverse)
      } else {
        rate < 0.
      };
    let Some(index) = self.tape_neighbor(reverse) else {
      self.tape.neighbor = None;
      self.tape.waiting_rate = None;
      return;
    };
    self.prepare_neighbor(index, reverse, cx);
    let Some(next) = &mut self.tape.neighbor else {
      return;
    };
    if !next.state.ready() {
      return;
    }
    let Some(rate) = self.tape.waiting_rate.take() else {
      return;
    };
    let Some(next) = self.tape.neighbor.take() else {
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
    self.media = match next.state {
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

  pub(super) fn step_across_cut(&mut self, back: bool, cx: &mut Context<Self>) -> bool {
    let Some(entry) = self.current_row().and_then(|row| self.tape.map.entry(row)) else {
      return false;
    };
    if back {
      if self.snapshot.source_ms > self.snapshot.start_ms || entry.start_ms == 0 {
        return false;
      }
      self.move_selection(-1, cx);
      if matches!(self.media, MediaState::Loading)
        && let Some(target) = self.current_row().and_then(|row| self.tape.map.entry(row))
      {
        self.tape.land_at(target.source.end, 0., true);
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
