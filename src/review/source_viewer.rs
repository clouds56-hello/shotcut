//! A source player belongs to the open media folder. It has no placement on
//! the timeline, so scrubs, source marks and playback cannot edit the cut.
mod controls;
mod edges;
use edges::RulerDrag;
mod durations;
pub(super) use durations::DurationAction;
mod focus;
pub(super) use focus::Pane;
mod matching;
use matching::{MatchAction, MatchMenu};
mod preview_marks;
pub(super) use preview_marks::{PreviewAction, PreviewDrag};
mod resume;
pub(super) use resume::SavedSource;
mod view;
pub(super) use view::SOURCE;

use super::*;
use crate::player::PlayAround;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{ops::Range, rc::Rc};
use studio::PoolItem;

#[derive(Clone, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Request {
  Load {
    clip_id: Option<String>,
    source_file: Option<String>,
    source_ms: Option<u64>,
  },
  Match {},
  Matches {},
  ReverseMatch(matching::Target),
  MarkMatch(matching::Target),
  MatchMenu {
    open: bool,
    #[serde(default)]
    mark: bool,
    shot_id: Option<String>,
  },
  LoadSkim {},
  Reference {},
  Focus {
    viewer: Pane,
  },
  Show {},
  Hide {},
  Seek(Seek),
  GoStart {},
  GoEnd {},
  Play {},
  Pause {},
  Reverse {},
  Forward {},
  StepBack {},
  StepForward {},
  Jog {
    frames: i16,
  },
  In {},
  Out {},
  MarkAll {},
  Adjust {
    edge: marks::Mark,
    source_ms: u64,
  },
  GoIn {},
  GoOut {},
  ClearIn {},
  ClearOut {},
  Clear {},
  PlayRange {},
  Loop {},
  PlayAround {
    before_ms: Option<u64>,
    after_ms: Option<u64>,
  },
  Mute {
    muted: bool,
  },
  Close {},
}

#[derive(Clone, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub(super) enum Seek {
  At { source_ms: u64 },
  Time { source_time: String },
}

impl Request {
  pub(super) fn seek(source_ms: u64) -> Self {
    Self::Seek(Seek::At { source_ms })
  }
}

pub(super) struct SourceViewer {
  // The source library only appends while open. A reload drops this player.
  clip: Option<usize>,
  file: String,
  player: Player,
  snapshot: Snapshot,
  marks: marks::Marks,
  copied: reference::CopyFeedback,
  muted: bool,
  hidden: bool,
  focus: Pane,
  request: Rc<()>,
  drag: Option<RulerDrag>,
  match_menu: Option<MatchMenu>,
  match_anchor: Rc<std::cell::Cell<gpui::Point<Pixels>>>,
}

impl SourceViewer {
  pub(super) fn jog_target(&self, at: u64, frames: i16) -> Option<u64> {
    self.player.jog_target(at, frames)
  }

  pub(super) fn clock_position(&self) -> Option<playhead::Position> {
    let frame = &self.snapshot;
    (frame.ready && frame.error.is_none())
      .then(|| playhead::Position::source(frame.source_ms, frame.start_ms, frame.end_ms))
  }

  fn range(&self) -> Option<Range<u64>> {
    self
      .marks
      .range(self.snapshot.start_ms..self.snapshot.end_ms)
  }

  fn pending(&self) -> bool {
    self.snapshot.error.is_none() && (self.snapshot.seeking || !self.snapshot.ready)
  }

  fn play_around(&self) -> Option<PlayAround> {
    match self.snapshot.audition {
      Some(Audition::Around(around)) => Some(around),
      _ => None,
    }
  }

  fn bookmark_ms(&self) -> u64 {
    self
      .play_around()
      .map_or(self.snapshot.source_ms, |a| a.anchor_ms)
  }

  fn run(&mut self, action: Request, preview: Option<Range<u64>>) -> Result<(), String> {
    let position = self.clock_position().ok_or("Wait for a playable source.")?;
    let bounds = self.snapshot.start_ms..self.snapshot.end_ms;
    let range = self.range();
    let marked = || {
      preview
        .or_else(|| range.clone())
        .ok_or("Mark a source range first.")
    };
    let anchor = self.bookmark_ms();
    let p = &mut self.player;
    match action {
      Request::Seek(target) => {
        let source_ms = match target {
          Seek::At { source_ms } => position.checked(source_ms),
          Seek::Time { source_time } => position.entered(&source_time),
        }
        .ok_or("Seek inside the loaded source.")?;
        p.pause();
        p.seek(source_ms);
      }
      Request::GoStart {} | Request::GoEnd {} => {
        p.pause();
        p.seek(if matches!(action, Request::GoStart {}) {
          bounds.start
        } else {
          bounds.end
        });
      }
      Request::Play {} => p.play(),
      Request::Pause {} => p.pause(),
      Request::Forward {} | Request::Reverse {} => {
        p.shuttle(transport::shuttle_rate(
          self.snapshot.rate,
          matches!(action, Request::Reverse {}),
        ));
      }
      Request::StepBack {} => p.step_frame(-1),
      Request::StepForward {} => p.step_frame(1),
      Request::In {} | Request::Out {} => {
        if self.snapshot.seeking {
          return Err("Wait for the selected frame before marking it.".into());
        }
        let edge = if matches!(action, Request::In {}) {
          marks::Mark::In
        } else {
          marks::Mark::Out
        };
        let frame = p.frame_bounds().ok_or("Source frame unavailable.")?;
        p.cancel_preview();
        self.marks.set(edge, frame);
      }
      Request::Adjust { edge, source_ms } => {
        let (marks, at) = self
          .marks
          .adjusted(edge, source_ms, bounds, |t| p.frame_at_ms(t))?;
        p.pause();
        p.seek(at);
        self.marks = marks;
      }
      Request::GoIn {} | Request::GoOut {} => {
        let range = marked()?;
        let target = if matches!(action, Request::GoIn {}) {
          range.start
        } else {
          p.last_frame_start(&range)
            .ok_or("Source frame unavailable.")?
        };
        p.pause();
        p.seek(target);
      }
      Request::MarkAll {} | Request::Clear {} | Request::ClearIn {} | Request::ClearOut {} => {
        p.cancel_preview();
        match action {
          Request::MarkAll {} => {
            self.marks.start = Some(bounds.start);
            self.marks.end = Some(bounds.end);
          }
          Request::ClearIn {} => self.marks.start = None,
          Request::ClearOut {} => self.marks.end = None,
          _ => self.marks = marks::Marks::default(),
        }
      }
      Request::PlayRange {} => p.play_range(marked()?, Audition::Once),
      Request::Loop {} if self.snapshot.audition == Some(Audition::Loop) => p.pause(),
      Request::Loop {} => p.play_range(marked()?, Audition::Loop),
      Request::PlayAround {
        before_ms,
        after_ms,
      } => {
        let around = PlayAround::bounded(
          anchor,
          bounds,
          before_ms.unwrap_or(transport::DEFAULT_ROLL_MS),
          after_ms.unwrap_or(transport::DEFAULT_ROLL_MS),
        )
        .ok_or("Choose a nonempty source preview.")?;
        p.play_range(around.start_ms..around.end_ms, Audition::Around(around));
      }
      Request::Mute { muted } => self.muted = muted,
      _ => return Err("Choose a source playback action.".into()),
    }
    if self.range() != range {
      self.copied.clear();
    }
    Ok(())
  }
}

impl Review {
  pub(super) fn can_toggle_source_viewer(&self) -> bool {
    self.can_show_source_viewer() && self.source_dir.is_some() && !self.visible.is_empty()
  }

  pub(super) fn source_viewer_skim(&self) -> Option<&skim::Preview> {
    let source = self.source_viewer.as_ref()?;
    if !self.source_viewer_visible() || source.snapshot.playing || source.drag.is_some() {
      return None;
    }
    self
      .large_skim()
      .filter(|f| matches!(f.item, skim::Item::Pool(_)))
  }

  #[cfg(feature = "visual-tests")]
  pub(super) fn source_viewer_still(&self) -> Option<(media::PreparedMedia, u64, u32)> {
    let source = self.source_viewer.as_ref()?;
    if !self.source_viewer_visible()
      || source.snapshot.playing
      || source.pending()
      || self.source_viewer_skim().is_some()
    {
      return None;
    }
    Some((
      source.player.loaded_asset()?,
      source.snapshot.source_ms,
      self.viewer.readback_extent(Pane::Source),
    ))
  }

  pub(super) fn source_viewer_click(
    &mut self,
    action: Request,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let choose_source = !matches!(
      action,
      Request::Show {} | Request::Hide {} | Request::Focus { .. }
    );
    let result = self.source_viewer_action(action, window, cx);
    if choose_source && result.is_ok() {
      self.select_pane(Pane::Source, cx);
    }
    self.finish_navigation(result, window, cx);
  }

  pub(super) fn toggle_source_viewer(
    &mut self,
    match_frame: bool,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let action = if match_frame {
      Request::Match {}
    } else if self.source_viewer_visible() {
      Request::Hide {}
    } else if self.skim.pool_target().is_some() && !self.skim.busy() && !self.skim.failed() {
      Request::LoadSkim {}
    } else if self.source_viewer.is_some() {
      Request::Show {}
    } else {
      Request::Match {}
    };
    self.source_viewer_click(action, window, cx);
  }

  fn can_show_source_viewer(&self) -> bool {
    self.preview.is_some()
      && self.mesh.is_none()
      && !self.assets.open()
      && !self.loading
      && !self.files.active()
      && !self.comparison.active()
      && !self.comparing_versions()
      && self.layer_comparison().is_none()
      && self.output_comparison().is_none()
      && !self.active_panels().cinema
  }

  pub(super) fn source_viewer_visible(&self) -> bool {
    self.source_viewer.as_ref().is_some_and(|s| !s.hidden) && self.can_show_source_viewer()
  }

  pub(super) fn dual_view(&self) -> bool {
    self.assets.docked() || self.source_viewer_visible()
  }

  pub(super) fn source_viewer_pending(&self) -> bool {
    self.resume_source.is_some()
      || self
        .source_viewer
        .as_ref()
        .is_some_and(SourceViewer::pending)
  }

  pub(super) fn source_viewer_marker(&self) -> Option<viewer::ViewerMarker<'_>> {
    if !self.viewer.source.markers {
      return None;
    }
    let s = self.paused_source().ok()?;
    let time = s
      .snapshot
      .source_ms
      .min(s.snapshot.end_ms.saturating_sub(1));
    let (clip_index, file) = if let Some(clip) = s.clip {
      (clip, None)
    } else {
      let file = self.files.recording(self.files.find(&s.file)?)?;
      (self.file_clip_at(file, time)?, Some(file))
    };
    let clip = &self.library.clips[clip_index];
    if clip.time_points.is_empty() {
      return None;
    }
    let sample = s.player.frame_bounds().filter(|r| r.contains(&time));
    let point = Self::marker_on_frame(clip, time, None, sample)?;
    let number = file
      .and_then(|f| {
        f.marker_index(library::FileMarker {
          source_ms: clip.time_points[point].time_ms,
          clip: clip_index,
          point,
        })
      })
      .map(|i| i + 1);
    Some(viewer::ViewerMarker::source(clip, point, number))
  }

  pub(super) fn source_viewer_dragging(&self) -> bool {
    self
      .source_viewer
      .as_ref()
      .is_some_and(|s| s.drag.is_some())
  }

  fn source_silent(&self) -> bool {
    self.muted || self.transport_rate() != 0. || !self.source_viewer_visible()
  }

  pub(super) fn poll_source_viewer(&mut self, cx: &mut Context<Self>) -> bool {
    if self.source_viewer.is_none() {
      return false;
    }
    let visible = self.source_viewer_visible();
    let silent = self.source_silent();
    let Some(s) = self.source_viewer.as_mut() else {
      return false;
    };
    s.player.set_muted(s.muted || silent);
    if s.copied.expire() {
      cx.notify();
    }
    if !visible {
      s.drag = None;
      if s.snapshot.playing {
        s.player.pause();
      }
    }
    if s.snapshot.error.is_some() || (!s.snapshot.ready && !s.snapshot.seeking) {
      return false;
    }
    let snapshot = s.player.snapshot();
    if s.snapshot != snapshot {
      s.snapshot = snapshot;
      cx.notify();
    }
    s.snapshot.playing || s.snapshot.seeking
  }

  pub(super) fn source_viewer_state(&self) -> Option<Value> {
    let s = self.source_viewer.as_ref()?;
    let frame = &s.snapshot;
    let range = s
      .range()
      .map(|r| json!({"start_ms":r.start,"end_ms":r.end}));
    Some(json!({
      "visible":self.source_viewer_visible(), "hidden":s.hidden,
      "focus":self.source_viewer_visible().then_some(s.focus),
      "clip_id":s.clip.map(|i| &self.library.clips[i].segment_id),
      "source_file":s.file,"proxy":s.player.using_proxy(),
      "start_ms":frame.start_ms, "end_ms":frame.end_ms, "source_ms":frame.source_ms,
      "source_time":s.clock_position().map(|_|format_time(frame.source_ms)),
      "playing":frame.playing, "muted":s.muted, "silent":s.muted || self.source_silent(),
      "ready":frame.ready && !frame.seeking, "pending":s.pending(), "error":frame.error,
      "in_ms":s.marks.start,"out_ms":s.marks.end,"range":range,
      "mark_drag":self.source_viewer_edge(),
      "rate":frame.rate,
      "playing_range":matches!(frame.audition, Some(Audition::Once | Audition::Loop)),
      "looping":frame.audition==Some(Audition::Loop),
      "play_around":s.play_around().map(|a|json!({"anchor_ms":a.anchor_ms,"start_ms":a.start_ms,"end_ms":a.end_ms})),
      "skimming":self.source_viewer_skim().is_some(),
    }))
  }

  pub(super) fn source_viewer_selected(&self, item: PoolItem) -> bool {
    self.source_viewer_visible()
      && self.source_viewer.as_ref().is_some_and(|s| match item {
        PoolItem::Clip(index) => s.clip == Some(index),
        PoolItem::File(_) => item.recording_name(self) == Some(s.file.as_str()),
        PoolItem::Shot { .. } => false,
      })
  }

  pub(super) fn source_viewer_reference(&self) -> Result<Value, String> {
    let s = self
      .source_viewer
      .as_ref()
      .filter(|s| s.snapshot.ready && s.snapshot.error.is_none())
      .ok_or("Load a playable source first.")?;
    if self.source_viewer_skim().is_some() {
      return Err("Load or dismiss the skim before copying a range.".into());
    }
    let range = self
      .source_play_range()
      .unwrap_or(s.snapshot.start_ms..s.snapshot.end_ms);
    let mut value = json!({"source_file":s.file, "start_ms":range.start, "end_ms":range.end});
    if let Some(index) = s.clip {
      value["clip_id"] = json!(self.library.clips[index].segment_id);
    }
    Ok(value)
  }

  fn timeline_source(&self) -> Result<(PoolItem, u64), String> {
    let timing = self.tape.timing();
    let time = self.tape_position().min(
      timing
        .duration_ms()
        .checked_sub(1)
        .ok_or("Empty timeline.")?,
    );
    let row = self.monitor_view().point(timing.sample(time as f64)).row;
    let index = self.tape.placements.source(self.tape.shot_key(row));
    Ok((PoolItem::Clip(index), timing.source_ms(row, time)))
  }

  pub(super) fn source_viewer_action(
    &mut self,
    action: Request,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_sequence_seek()?;
    if self.assets.open() {
      return Err("Close Images & Audio to use the video source viewer.".into());
    }
    if !self.can_show_source_viewer() {
      return Err("Open a timeline outside cinema or comparison to use the source viewer.".into());
    }
    let (item, at) = match action {
      Request::Jog { frames } => {
        let source = self.source_viewer.as_ref().ok_or("Load a source first.")?;
        if source.pending() {
          return Err("Wait for the source frame before jogging.".into());
        }
        return self.jog_by(playhead::Target::SourceViewer, frames, window, cx);
      }
      Request::Focus { viewer } => {
        if !self.source_viewer_visible() {
          return Err("Show both viewers before choosing a keyboard target.".into());
        }
        self.select_pane(viewer, cx);
        return Ok(());
      }
      Request::Close {} => {
        self.clear_skim(cx);
        self.source_viewer = None;
        self.viewer.source = Default::default();
        cx.notify();
        return Ok(());
      }
      Request::Hide {} | Request::Show {} => {
        let source = self.source_viewer.as_mut().ok_or("Load a source first.")?;
        source.hidden = matches!(action, Request::Hide {});
        self.clear_skim(cx);
        self.poll_source_viewer(cx);
        cx.notify();
        return Ok(());
      }
      Request::Load {
        clip_id,
        source_file,
        source_ms,
      } => {
        let item = match (clip_id, source_file) {
          (Some(id), None) => PoolItem::Clip(
            self
              .library
              .clips
              .iter()
              .position(|c| c.segment_id == id)
              .ok_or("Unknown clip.")?,
          ),
          (None, Some(name)) => PoolItem::File(self.files.find(&name).ok_or("Unknown recording.")?),
          _ => return Err("Use exactly one clip_id or source_file.".into()),
        };
        (item, source_ms)
      }
      Request::Match {} => {
        let (item, time) = self.timeline_source()?;
        (item, Some(time))
      }
      Request::ReverseMatch(target) => {
        return self.apply_source_match(MatchAction::Reverse, target, cx);
      }
      Request::MarkMatch(target) => return self.apply_source_match(MatchAction::Mark, target, cx),
      Request::MatchMenu {
        open,
        mark,
        shot_id,
      } => {
        if !open {
          if mark || shot_id.is_some() {
            return Err("Choose a shot or mark action only when opening the menu.".into());
          }
          self.dismiss_match_menu(cx);
          return Ok(());
        }
        let action = if mark {
          MatchAction::Mark
        } else {
          MatchAction::Reverse
        };
        return self.show_match_menu(action, shot_id.as_deref(), cx);
      }
      Request::LoadSkim {} => {
        let (item, _, _) = self
          .skim
          .pool_target()
          .ok_or("Skim a Media Pool source first.")?;
        let frame = self
          .skim
          .pool_preview(item)
          .filter(|_| !self.skim.busy())
          .ok_or("Wait for the source preview.")?;
        (item, Some(frame.source_ms))
      }
      _ => {
        if self.source_viewer_skim().is_some() {
          return Err("Load or dismiss the skim before using source controls.".into());
        }
        let preview = self.implied_range(
          Pane::Source,
          matches!(action, Request::GoIn {} | Request::GoOut {}),
        );
        let s = self
          .source_viewer
          .as_mut()
          .filter(|s| !s.hidden)
          .ok_or("Load a clip in the source viewer first.")?;
        s.run(action, preview)?;
        self.clear_skim(cx);
        self.poll_source_viewer(cx);
        cx.notify();
        return Ok(());
      }
    };
    self.prepare_source_viewer(item, at, None, Some(window), cx)
  }

  pub(super) fn load_source_viewer(
    &mut self,
    item: PoolItem,
    at: Option<u64>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_sequence_seek()?;
    if !self.can_show_source_viewer() {
      return Err("Finish the current comparison first.".into());
    }
    self.prepare_source_viewer(item, at, None, Some(window), cx)?;
    self.select_pane(Pane::Source, cx);
    Ok(())
  }

  pub(super) fn relink_source_viewer(
    &mut self,
    names: &std::collections::HashMap<String, String>,
    cx: &mut Context<Self>,
  ) {
    let Some(source) = self.source_viewer.as_ref() else {
      return;
    };
    let Some(file) = names.get(&source.file) else {
      return;
    };
    let item = source
      .clip
      .map(PoolItem::Clip)
      .or_else(|| self.files.find(file).map(PoolItem::File));
    if let Some(item) = item {
      let saved = self.saved_source_viewer();
      let at = Some(source.bookmark_ms());
      let hidden = source.hidden;
      if let Err(error) = self.prepare_source_viewer(item, at, saved, None, cx)
        && let Some(source) = self.source_viewer.as_mut()
      {
        source.snapshot.error = Some(error);
      }
      if let Some(source) = self.source_viewer.as_mut() {
        source.hidden = hidden;
      }
    }
  }

  fn prepare_source_viewer(
    &mut self,
    item: PoolItem,
    at: Option<u64>,
    restore: Option<SavedSource>,
    window: Option<&mut Window>,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let file = item
      .recording_name(self)
      .ok_or("Unknown source.")?
      .to_owned();
    let index = item.clip_index();
    let (path, clip) = if let Some(i) = index {
      let c = &self.library.clips[i];
      if at.is_some_and(|time| !(c.start_ms..=c.end_ms).contains(&time)) {
        return Err("Choose a frame in the specified clip.".into());
      }
      (
        self.source_dir.clone().ok_or("Choose a source folder.")?,
        Some(c.clone()),
      )
    } else if let PoolItem::File(i) = item {
      (
        self
          .files
          .path(i)
          .ok_or("The recording is unavailable.")?
          .to_owned(),
        None,
      )
    } else {
      return Err("Unknown Media Pool source.".into());
    };
    self.clear_skim(cx);
    if window.is_some()
      && let Some(s) = &mut self.source_viewer
      && s.file == file
      && s.clip == index
      && s.snapshot.ready
      && s.snapshot.error.is_none()
    {
      let frame = &s.snapshot;
      let source_ms = at
        .unwrap_or(frame.start_ms)
        .clamp(frame.start_ms, frame.end_ms);
      s.hidden = false;
      s.run(Request::seek(source_ms), None)?;
      self.poll_source_viewer(cx);
      cx.notify();
      return Ok(());
    }
    let focus = restore
      .as_ref()
      .map(|r| r.focus)
      .or_else(|| self.source_viewer.as_ref().map(|s| s.focus))
      .unwrap_or_default();
    let (mut player, muted) = if let Some(mut old) = self.source_viewer.take() {
      old.player.unload();
      (old.player, old.muted)
    } else {
      (
        Self::native_player(window.ok_or("Source viewer closed.")?, cx, self.offscreen)?,
        false,
      )
    };
    let muted = restore.as_ref().map_or(muted, |r| r.muted);
    player.set_muted(muted || self.muted || self.transport_rate() != 0.);
    let request = Rc::new(());
    self.source_viewer = Some(SourceViewer {
      clip: index,
      file,
      player,
      snapshot: Snapshot {
        source_ms: at
          .or_else(|| clip.as_ref().map(|c| c.start_ms))
          .unwrap_or_default(),
        ..Default::default()
      },
      marks: marks::Marks::default(),
      copied: Default::default(),
      muted,
      hidden: restore.as_ref().is_some_and(|r| r.hidden),
      focus,
      request: request.clone(),
      drag: None,
      match_menu: None,
      match_anchor: Default::default(),
    });
    let root = self.clips_dir.clone();
    let asset = cx.background_spawn(async move { media::preview(&root, &path, clip.as_ref()) });
    cx.spawn(async move |view, cx| {
      let result = asset.await;
      let _ = view.update(cx, |v, cx| {
        // A slower request must never replace a more recent choice or a
        // recording from a different folder with the same filename.
        let Some(s) = v
          .source_viewer
          .as_mut()
          .filter(|s| Rc::ptr_eq(&s.request, &request))
        else {
          return;
        };
        let loaded = result.and_then(|media| {
          if let Some(saved) = restore {
            s.marks = saved.marks(&media);
          }
          let time = at
            .unwrap_or(media.start_ms)
            .clamp(media.start_ms, media.end_ms);
          s.player.load(media, time)
        });
        s.snapshot = match loaded {
          Ok(()) => s.player.snapshot(),
          Err(error) => Snapshot {
            source_ms: s.snapshot.source_ms,
            error: Some(error),
            ..Default::default()
          },
        };
        cx.notify();
      });
    })
    .detach();
    cx.notify();
    Ok(())
  }
}
