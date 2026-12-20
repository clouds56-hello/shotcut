//! The monitor is a presentation choice on one edit. It never modifies a
//! clip, and advisory paths are previewed only in library framing mode.
mod browser;
mod cadence;
mod commands;
mod difference;
pub(super) use commands::merge;
mod inputs;
pub(super) use inputs::{InputPicture, PictureSource};
mod inspector;
pub(super) use browser::{
  Destination, IndexFilter, PoolItem, PoolMode, PoolRequest, SavedBoard, Scope, ShotFilter,
};
pub(super) use inspector::Section;
mod jobs;
mod monitor;
pub(super) mod observer;
mod overlap;
mod program;
mod readout;
mod resolution;
mod video_preview;
mod view;

use super::*;
use crate::render::{self, Side, View};
use crate::session::PlaybackResolution;
use monitor::Monitor;
pub(super) use monitor::display_image;
pub(super) use readout::speed_label;
use std::{ops::Range, os::unix::fs::DirBuilderExt};

pub(super) fn monitor_label(view: View) -> &'static str {
  match view {
    View::Program => "Program",
    View::Source => "Source  ·  Outgoing",
    View::Framing => "Framing  ·  Outgoing",
    View::SourceIncoming => "Source  ·  Incoming",
    View::FramingIncoming => "Framing  ·  Incoming",
    View::SourceFollow => "Source  ·  Follow",
    View::FramingFollow => "Framing  ·  Follow",
  }
}

#[derive(Default)]
pub(super) struct Studio {
  pub(super) panels: workspace::Panels,
  pub(super) section: Section,
  parameters: gpui::ScrollHandle,
  parameter_focus: std::cell::Cell<Option<(Section, bool, bool)>>,
  pub(super) revision_list: UniformListScrollHandle,
  pub(super) revision_changes: std::collections::HashMap<String, gpui::ListState>,
  pub(super) output_scrolls: std::collections::HashMap<String, UniformListScrollHandle>,
  pub(super) revision_strip: gpui::ScrollHandle,
  pub(super) strip_focus: std::cell::RefCell<Option<(String, u64)>>,
  pub(super) revision_focus: std::cell::RefCell<Option<(String, u64)>>,
  key_list: UniformListScrollHandle,
  key_focus: std::cell::Cell<Option<(usize, Section, usize)>>,
  requested_key: std::cell::Cell<Option<usize>>,
  pub(super) scope: Scope,
  board: browser::Board,
  outline: std::cell::RefCell<Option<std::rc::Rc<browser::Outline>>>,
  pub(super) pool_recording: Option<String>,
  lookup: Option<browser::Lookup>,
  source_menu: Option<browser::SourceMenu>,
  pub(super) pool_mode: PoolMode,
  pub(super) grid_columns: grid::Columns,
  pub(super) index_filter: IndexFilter,
  index_scroll: UniformListScrollHandle,
  pub(super) index_focus: std::cell::Cell<Option<(IndexFilter, Option<usize>)>>,
  pool_scroll: UniformListScrollHandle,
  layer_sources: std::cell::RefCell<browser::LayerSources>,
  program: program::Posters,
  source_matches: std::cell::RefCell<Option<browser::SourceMatches>>,
  pub(super) pool_focus: std::cell::Cell<Option<browser::PoolFocus>>,
  pub(super) hide_curves: bool,
  pub(super) timeline_collapsed: bool,
  pub(super) volume_curve: bool,
  pub(super) transition_curve: bool,
  pub(super) clip_gain: bool,
  pub(super) mixer: mixer::Panel,
  pub(super) tracks: crate::session::TrackLayout,
  pub(super) timeline_options: bool,
  pub(super) playback_options: bool,
  pub(super) playback_resolution: PlaybackResolution,
  pub(super) fixed_playhead: bool,
  pub(super) disable_snapping: bool,
  pub(super) hide_preview_marks: bool,
  pub(super) hide_preload_indicators: bool,

  navigation: observer::Navigation,
  pub(super) views: std::collections::BTreeMap<String, observer::Settings>,
  view: View,
  previous: Option<View>,
  details: bool,
  jobs: jobs::Jobs,
  monitor: Option<Monitor>,
  video_preview: Option<video_preview::Preview>,
  audition: Option<MonitorPass>,
  deferred_play: bool,
  error: Option<String>,
}

// Different kinds of playback can cover identical time ranges. Keep the
// selected edit stable even during pre-roll across an adjacent cut.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MonitorTarget {
  Clip,
  Shot(usize),
  Marks,
  Join(usize),
}

struct MonitorPass {
  range: Range<u64>,
  mode: Audition,
  target: MonitorTarget,
}

impl Studio {
  pub(super) fn looped_shot(&self) -> Option<usize> {
    match self.audition.as_ref()?.target {
      MonitorTarget::Shot(row) => Some(row),
      _ => None,
    }
  }

  pub(super) fn looped_join(&self) -> Option<usize> {
    match self.audition.as_ref()?.target {
      MonitorTarget::Join(row) => Some(row),
      _ => None,
    }
  }
  pub(super) fn loop_range(&self) -> Option<&Range<u64>> {
    let preview = self.audition.as_ref()?;
    (preview.mode == Audition::Loop).then_some(&preview.range)
  }
}

pub(super) use playhead::frame_edge;

pub(super) fn source_aspect(clip: &Clip) -> f64 {
  clip
    .recommended_camera_path
    .as_ref()
    .and_then(|v| {
      let w = v["source_size"][0].as_u64()?;
      let h = v["source_size"][1].as_u64()?;
      (w > 0 && h > 0).then_some(w as f64 / h as f64)
    })
    .unwrap_or(16. / 9.)
}

impl Review {
  pub(super) fn playback_stats(&self) -> Option<serde_json::Value> {
    let report = &self.studio.monitor.as_ref()?.report;
    let mut state = report.cadence.as_ref()?.state();
    state["width"] = report.width.into();
    state["height"] = (report.width * 9 / 16).into();
    Some(state)
  }

  pub(super) fn playback_capabilities() -> serde_json::Value {
    serde_json::json!({
      "kind":"monitor","rate":1,"target_fps":render::FPS,
      "stall_threshold_ms":cadence::LATE_MS,
      "status":["measuring","on_time","slow","stalled"]
    })
  }

  #[cfg(feature = "visual-tests")]
  pub(super) fn previews_pending(&self) -> bool {
    self.thumbnails.pending()
      || self.studio.program.pending()
      || self.waveforms.pending()
      || self.studio.mixer.pending()
      || self.video_preview_pending()
  }

  // Exercise the GPUI scene, including processed monitor frames.
  // Keep pixel readback and its local-only storage out of production builds.
  #[cfg(feature = "visual-tests")]
  pub(super) fn capture_scene(&self, window: &Window) -> Result<serde_json::Value, String> {
    let image = window.render_to_image().map_err(|err| err.to_string())?;
    let now = std::time::SystemTime::now()
      .duration_since(std::time::UNIX_EPOCH)
      .unwrap_or_default();
    let name = format!("window-{}.png", now.as_nanos());
    let mut file = std::fs::File::create_new(self.studio_dir("ui-checks")?.join(&name))
      .map_err(|e| e.to_string())?;
    let width = f32::from(window.viewport_size().width).round() as u32;
    let frame = image::DynamicImage::ImageRgba8(image);
    let frame = if frame.width() > width {
      frame.resize(width, u32::MAX, image::imageops::FilterType::Triangle)
    } else {
      frame
    };
    frame
      .write_to(&mut file, image::ImageFormat::Png)
      .map_err(|e| e.to_string())?;
    Ok(serde_json::json!({
      "file":name, "width":frame.width(),"height":frame.height(),
      "previews_pending":self.previews_pending(),
      "pool_thumbnails":self.pool_thumbnail_bounds(),
    }))
  }

  fn studio_dir(&self, leaf: &str) -> Result<PathBuf, String> {
    let mut path = self.clips_dir.clone();
    for folder in [".clip-review", leaf] {
      path.push(folder);
      if let Err(e) = std::fs::DirBuilder::new().mode(0o700).create(&path)
        && e.kind() != std::io::ErrorKind::AlreadyExists
      {
        return Err("Cannot create local render storage.".into());
      }
      if !path.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err("Local render storage must use real directories.".into());
      }
    }
    Ok(path)
  }

  pub(super) fn render_plan(
    &self,
    parked: Option<&str>,
    audio: bool,
  ) -> Result<render::Plan, String> {
    self.build_render_plan(
      self.edit_view(parked),
      audio,
      parked.is_none() && self.preview.is_none(),
    )
  }

  pub(super) fn build_render_plan(
    &self,
    target: control::EditView<'_>,
    audio: bool,
    is_library: bool,
  ) -> Result<render::Plan, String> {
    if self
      .clips_dir
      .join(".clip-review")
      .symlink_metadata()
      .is_ok_and(|m| !m.is_dir())
    {
      return Err("Local render storage must use a real directory.".into());
    }
    let root = self.source_dir.as_ref().ok_or("Choose a source folder.")?;
    let mut recipe = target.tape.recipe.clone();

    let shots = target
      .tape
      .shots()
      .map(|(key, source)| {
        let clip = target.clip_at(key);
        let id = target.shot_id(key).to_owned();
        if is_library && let Ok(path) = crate::effects::recommend(clip, None) {
          recipe.shots.entry(id.clone()).or_default().camera = Some(path);
        }
        Ok::<_, String>(render::Shot {
          id,
          path: clip.media_path(root)?,
          source,
          audio: audio && clip.image_sha256.is_none(),
          still: clip.image_sha256.is_some(),
          guides: crate::effects::guides(clip),
        })
      })
      .collect::<Result<Vec<_>, _>>()?;
    let music = if audio && target.tape.enabled {
      target
        .music
        .settings()?
        .filter(|m| m.enabled)
        .map(|m| render::Music {
          path: m.path,
          region: target.music.region(target.tape.duration()),
          curve: m.volume_keys,
          level: m.level,
          solo: m.solo,
        })
    } else {
      None
    };
    let stack = render::Bindings::compile(
      &recipe,
      target.clips,
      root,
      &self.clips_dir,
      target.tape.sequence_id.as_deref(),
    )?;
    Ok(render::Plan {
      stack,
      shots,
      timeline: target.tape.timing().clone(),
      recipe,
      music,
      lut_dir: self.clips_dir.join(".clip-review/luts"),
    })
  }

  pub(super) fn pick_coverage(&self, at: u64) -> Option<&render::Coverage> {
    let m = self.studio.monitor.as_ref()?;
    if !self.can_pick_layer()
      || self.studio.video_preview.is_some()
      || m.pending
      || m.failed.is_some()
      || m.image.is_none()
      || m.rate != 0.
      || at != m.time.min(self.tape.duration().saturating_sub(1))
    {
      return None;
    }
    m.coverage.as_deref()
  }

  pub(super) fn prepare_layer_pick(&mut self, cx: &mut Context<Self>) {
    if let Some(m) = self.studio.monitor.as_ref()
      && m.failed.is_none()
      && (m.rate != 0. || (!m.pending && m.coverage.is_none()))
    {
      let at = m.time;
      self.pause_monitor(cx);
      if self.studio.monitor.as_ref().is_some_and(|m| !m.pending) {
        self.open_monitor(at, 0., cx);
      }
    }
  }

  pub(super) fn monitor_position(&self) -> Option<u64> {
    self.studio.monitor.as_ref().map(|m| m.time)
  }
  pub(super) fn use_monitor(&self) -> bool {
    self.source_dir.is_some()
      && self.tape_duration() > 0
      && (self.comparing_versions()
        || self.output_comparison().is_some()
        || self.external_lens().is_some()
        || self.timeline_resolution() != PlaybackResolution::Auto
        || !self.tape.recipe.is_empty()
        || self.studio.audition.is_some()
        || self.studio.view.is_framing()
        || (self.preview.is_some() && self.studio.view != View::Program))
  }
  pub(super) fn clear_monitor_audition(&mut self) {
    self.studio.audition = None;
  }
  pub(super) fn marked_playback_range(&self) -> Option<&Range<u64>> {
    let pass = self.studio.audition.as_ref()?;
    (pass.target == MonitorTarget::Marks).then_some(&pass.range)
  }
  pub(super) fn marked_playback(&self) -> Option<Audition> {
    self
      .studio
      .audition
      .as_ref()
      .filter(|pass| pass.target == MonitorTarget::Marks)
      .map(|pass| pass.mode)
  }
  pub(super) fn reset_monitor(&mut self, cx: &mut App) {
    if let Some(mut m) = self.studio.monitor.take() {
      m.drop_images(cx);
    }
    self.clear_monitor_audition();
    self.studio.deferred_play = false;
    self.studio.error = None;
  }

  pub(super) fn monitor_view(&self) -> View {
    self.studio.view
  }

  pub(super) fn resume_monitor_view(&self) -> View {
    self.studio.previous.unwrap_or(self.studio.view)
  }

  pub(super) fn holding_source(&self) -> bool {
    self.studio.previous.is_some()
  }

  pub(super) fn inspection_view(&self, framing: bool) -> View {
    if self.preview.is_none() {
      return if framing { View::Framing } else { View::Source };
    }
    View::single(framing, self.studio.view.locked_side())
  }
  // The next seek opens a new monitor. Avoid opening one on the outgoing tape.
  pub(super) fn prepare_monitor_view(&mut self, view: View) {
    self.studio.previous = None;
    self.follow_monitor_input(view);
  }

  // Moving to the matching input in another version keeps any temporary
  // hold alive until the reviewer releases it.
  pub(super) fn follow_monitor_input(&mut self, view: View) {
    self.studio.view = view;
  }

  // Program keeps the blended output. When reviewing a single source at a
  // dissolve, show the side that owns the note, even after a reorder.
  pub(super) fn follow_note_side(&mut self, row: usize, at: u64) {
    if self.studio.previous.is_some() || self.studio.view == View::Program {
      return;
    }
    self.follow_shot_side(row, at);
  }

  // A local key can lie on the lighter side of a dissolve. Only lock the
  // monitor when the current mode would show a different shot's parameters.
  pub(super) fn follow_shot_side(&mut self, row: usize, at: u64) {
    let sample = self.tape.timing().sample(at as f64);
    self.follow_monitor_input(self.studio.view.for_row(sample, row));
  }

  pub(super) fn set_monitor_view(&mut self, view: View, cx: &mut Context<Self>) {
    // Choosing a different monitor leaves the temporary render comparison.
    // Holding the original only hides it until the key is released.
    self.clear_monitor_comparisons();
    self.switch_monitor(view, cx);
  }

  pub(super) fn clear_monitor_comparisons(&mut self) {
    self.tape.output_comparison = None;
    self.tape.layers.filter.solo_tracks.clear();
    self.tape.layers.confirm_visibility = false;
  }

  pub(super) fn switch_monitor(&mut self, view: View, cx: &mut Context<Self>) {
    if self.comparison.active() {
      return;
    }
    let time = self.tape_position();
    let rate = if self.studio.deferred_play {
      1.
    } else {
      self.transport_rate()
    };
    self.prepare_monitor_view(view);
    if self.use_monitor() {
      self.open_monitor(time, rate, cx);
    } else if self.studio.monitor.is_some() {
      self.reset_monitor(cx);
      self.selected = None;
      self.seek_tape(time, rate, cx);
    }
    cx.notify()
  }
  pub(super) fn hold_original(&mut self, down: bool, cx: &mut Context<Self>) {
    if down && self.studio.previous.is_none() && !self.comparison.active() {
      let previous = self.studio.view;
      self.switch_monitor(self.inspection_view(false), cx);
      self.studio.previous = Some(previous);
    } else if !down && let Some(view) = self.studio.previous.take() {
      self.switch_monitor(view, cx)
    }
  }

  pub(in crate::review) fn output_comparison_state(&self) -> serde_json::Value {
    let Some(file) = self.output_comparison() else {
      return serde_json::Value::Null;
    };
    let m = self.studio.monitor.as_ref();
    file.state(
      m.map_or_else(|| self.tape_position(), |m| m.time),
      m.is_none_or(|m| m.pending),
      m.is_some_and(|m| m.failed.is_none() && m.other_image.is_some()),
    )
  }

  pub(super) fn monitor_surface(
    &self,
    width: Pixels,
    cx: &Context<Self>,
  ) -> Option<gpui::AnyElement> {
    let trial = self
      .studio
      .video_preview
      .as_ref()
      .and_then(|p| p.image.as_ref());
    if let Some(image) = trial
      && self.layer_comparison().is_none()
      && self.output_comparison().is_none()
    {
      return Some(
        self
          .viewer_picture(still_image(image.clone()), 16. / 9., cx)
          .into_any_element(),
      );
    }
    let m = self.studio.monitor.as_ref()?;
    if self.paired_versions() {
      return self.version_surface(
        width,
        m.image.as_ref(),
        m.other_image.as_ref(),
        m.failed.as_deref(),
        cx,
      );
    }
    if let Some(file) = self.output_comparison() {
      return Some(
        file
          .surface(
            self,
            m.time,
            m.image.as_ref().filter(|_| !m.pending),
            m.other_image.as_ref(),
            m.failed.as_deref(),
            cx,
          )
          .into_any_element(),
      );
    }
    if self.layer_comparison().is_some() {
      return Some(
        self
          .layer_pair(
            width,
            trial.or(m.image.as_ref()),
            m.layer_input(self.show_layer_alpha()),
            m.failed.as_deref(),
            cx,
          )
          .into_any_element(),
      );
    }
    if self.external_lens().is_some() && m.failed.is_none() {
      return Some(self.observer_surface(width, m, cx).into_any_element());
    }
    let image = match (&m.failed, &m.image) {
      (Some(e), _) => player_message(e.clone()),
      (_, Some(image)) => {
        let size = image.size(0);
        self.viewer_picture(
          still_image(image.clone()),
          size.width.0 as f32 / size.height.0 as f32,
          cx,
        )
      }
      _ => player_message("Preparing preview…"),
    };
    Some(
      div()
        .id("monitor-surface")
        .absolute()
        .inset_0()
        .child(image)
        .when(m.image.is_none() && m.failed.is_none(), |stage| {
          stage
            .cursor_pointer()
            .on_click(cx.listener(|v, _, w, cx| v.toggle_playback(w, cx)))
        })
        .when(m.show_wait && m.pending && m.failed.is_none(), |stage| {
          stage.child(
            div()
              .absolute()
              .bottom_2()
              .left_2()
              .px_2()
              .py_1()
              .bg(rgb(BASE))
              .text_color(rgb(MUTED))
              .child("Preparing…"),
          )
        })
        .into_any_element(),
    )
  }

  fn playhead_sample(&self) -> Option<(u64, crate::timing::Sample)> {
    let timing = self.tape.timing();
    if timing.is_empty() {
      return None;
    }
    let t = self.tape_position().min(timing.duration_ms() - 1);
    Some((t, timing.sample(t as f64)))
  }

  pub(super) fn monitor_point(&self) -> Option<(u64, crate::timing::Point)> {
    let (t, sample) = self.playhead_sample()?;
    Some((t, self.studio.view.point(sample)))
  }

  fn update_monitor_position(&mut self) {
    let Some(m) = self.studio.monitor.as_ref() else {
      return;
    };
    let timing = self.tape.timing();
    let s = timing.sample(m.time.min(timing.duration_ms() - 1) as f64);
    let point = self.studio.view.point(s);
    let key = self.visible[point.row];
    if self.selected != Some(key) {
      self.selected = Some(key);
      self.point_index = None;
      self.marks = marks::Marks::default();
      self
        .scroll
        .scroll_to_item(point.row, ScrollStrategy::Nearest);
    }
    let used = timing.used_source(point.row);
    self.snapshot = Snapshot {
      start_ms: used.start,
      end_ms: used.end,
      source_ms: timing.source_ms(point.row, m.time),
      ready: m.image.is_some() && m.failed.is_none(),
      playing: m.rate != 0.,
      rate: m.rate,
      seeking: m.pending,
      error: m.failed.clone(),
      audition: self.studio.audition.as_ref().map(|preview| preview.mode),
    };
  }

  pub(super) fn open_monitor(&mut self, time: u64, rate: f32, cx: &mut Context<Self>) {
    self.open_monitor_with_prediction(time, rate, None, cx);
  }

  pub(super) fn open_monitor_with_prediction(
    &mut self,
    time: u64,
    rate: f32,
    predicted_ms: Option<u64>,
    cx: &mut Context<Self>,
  ) {
    self.studio.deferred_play = rate == 1. && self.music.loading();
    let rate = if self.studio.deferred_play { 0. } else { rate };
    self.media_generation += 1;
    self.music.pause();
    if let Ok(player) = &mut self.player {
      player.pause();
      player.unload()
    }
    self.comparison.clear(cx);
    self.tape.reset_clip();
    self.clear_skim(cx);
    self.restore = None;
    self.studio.error = None;
    let duration = self.tape_duration();
    let time = time.min(duration);
    let row = self
      .tape
      .timing()
      .at(time)
      .map(|(r, _)| r)
      .unwrap_or_default();
    let bounds = self
      .studio
      .audition
      .as_ref()
      .map(|preview| preview.range.clone())
      .unwrap_or_else(|| {
        if self.preview.is_none() && !self.tape.enabled {
          self.tape.timing().start_ms(row)..self.tape.timing().end_ms(row)
        } else {
          0..duration
        }
      });
    let build = || -> Result<Monitor, String> {
      let plan = self.monitor_plan(rate == 1.)?;
      let cache = if rate == 1. {
        self.studio_dir("cache")?
      } else {
        PathBuf::new()
      };
      let predict = rate == 0.
        && self.preview.is_some()
        && !self.tape.dragging()
        && self.scrub.is_none()
        && !self.source_viewer_dragging();
      Ok(Monitor::start(
        self.studio.monitor.as_ref(),
        {
          let reference = self
            .version_reference()?
            .or_else(|| self.layer_reference(&plan))
            .or_else(|| self.output_comparison().map(|file| file.reference()));
          (plan, reference)
        },
        self.studio.view,
        monitor::Playback {
          sequence: self.preview.is_some(),
          predicted_ms: predicted_ms.filter(|_| predict),
          paired_mark: if predict {
            self.opposite_mark(time)
          } else {
            None
          },
          time,
          rate,
          bounds,
          looping: self.studio.loop_range().is_some(),
          resolution: self.timeline_resolution(),
        },
        cache,
        self.music.settings().ok().flatten(),
        self.monitor_lens(rate),
      ))
    };
    match build() {
      Ok(mut monitor) => {
        monitor.layer_filter = self.layer_filter().clone();
        monitor.frames = self
          .versions
          .as_ref()
          .map(|s| s.frames(time, self.studio.view));
        if let Some(mut old) = self.studio.monitor.take() {
          monitor.retain_matching_images(&mut old, cx);
        }
        self.studio.monitor = Some(monitor);
        self.media = MediaState::Loaded {
          aspect_ratio: 16. / 9.,
        };
        self.update_monitor_position();
      }
      Err(e) => {
        self.reset_monitor(cx);
        self.studio.error = Some(e.clone());
        self.selected = self.visible.get(row).copied();
        self.snapshot = Snapshot {
          error: Some(e.clone()),
          ..Default::default()
        };
        self.media = MediaState::Failed(e);
      }
    }
    cx.notify()
  }

  pub(super) fn pause_monitor(&mut self, cx: &mut Context<Self>) {
    self.clear_monitor_audition();
    self.studio.deferred_play = false;
    let sharpen = self.external_lens().is_some()
      || self.studio.monitor.as_ref().is_some_and(|m| {
        m.observing() && m.report.width < self.timeline_resolution().width(1., false)
      })
      || self.output_comparison().is_some()
      || self.layer_comparison().is_some()
      || self.paired_versions()
      || self.picking_layer()
      || matches!(
        self.timeline_resolution(),
        PlaybackResolution::Half | PlaybackResolution::Quarter
      );
    if let Some(m) = &mut self.studio.monitor {
      if m.pending && m.rate != 0. {
        let t = m.time;
        self.open_monitor(t, 0., cx);
        return;
      }
      if sharpen && m.rate != 0. && m.failed.is_none() {
        let time = m.time;
        self.refresh_paused_frame(time, cx);
        return;
      }
      m.pause();
      self.update_monitor_position();
      cx.notify()
    }
  }

  pub(super) fn poll_monitor(&mut self, cx: &mut Context<Self>) -> bool {
    let inspecting = self.external_lens().is_some();
    let Some(m) = &mut self.studio.monitor else {
      return false;
    };
    if m.refresh_indicators() {
      cx.notify();
    }
    if self.studio.deferred_play && !self.music.loading() {
      let t = m.time;
      self.open_monitor(t, 1., cx);
      return true;
    }
    if m.end {
      return true;
    }
    if m.rate == 1. && !self.music.loading() && self.music.settings().ok().flatten() != m.settings {
      let t = m.time;
      self.open_monitor(t, 1., cx);
      return true;
    }
    let playing = m.rate != 0.;
    match m.poll(self.offscreen, self.muted, cx) {
      Ok(false) => return true,
      Ok(true) if m.end && m.rate != 0. => {
        if let Some(preview) = &self.studio.audition {
          match preview.mode {
            Audition::Loop => {
              self.open_monitor(preview.range.start, 1., cx);
              return true;
            }
            Audition::Around(around) => {
              // At an exclusive end the next clip may own the timestamp.
              // Resolve the original clip from the start of the audition.
              if self.preview.is_some() {
                self.seek_tape(around.anchor_ms, 0., cx);
              } else if let Some((row, _)) = self.tape.timing().at(preview.range.start) {
                self.seek_row(row, around.anchor_ms, 0., cx);
              }
              return true;
            }
            Audition::Once if preview.target == MonitorTarget::Marks => {
              // The monitor already holds the last included picture. Moving
              // to the exclusive edge could select the next shot.
              self.studio.audition = None;
              m.pause();
              if inspecting {
                let t = m.time;
                self.refresh_paused_frame(t, cx);
                return true;
              }
              self.update_monitor_position();
              cx.notify();
              return true;
            }
            Audition::Once => {}
          }
        }
        self.studio.audition = None;
        m.time = m.boundary();
        m.pause();
      }
      Ok(true) => {
        m.frames = self
          .versions
          .as_ref()
          .map(|s| s.frames(m.time, self.studio.view));
        if m.rate > 0.
          && let Some(end) = self.tape.monitor_cut_end()
          && m.time >= end
        {
          m.pause();
          m.time = end;
        }
      }
      Err(e) => {
        m.failed = Some(e.clone());
        m.pending = false;
        m.pause();
        self.studio.audition = None;
        self.studio.error = Some(e);
      }
    }
    // A last-frame perspective change may arrive after the final video
    // block has been queued. Resolve it on the exact stopped frame, then
    // retain that frame for interactive inspection just like manual pause.
    if inspecting && playing && m.rate == 0. && m.failed.is_none() {
      let t = m.time;
      self.refresh_paused_frame(t, cx);
      return true;
    }
    self.update_monitor_position();
    cx.notify();
    true
  }

  pub(super) fn sync_monitor_audio(&self) -> bool {
    if let Some(m) = &self.studio.monitor {
      m.mute(self.muted);
      true
    } else {
      false
    }
  }
  pub(super) fn monitor_transport(
    &mut self,
    cmd: transport::Transport,
    cx: &mut Context<Self>,
  ) -> bool {
    use transport::Transport::*;
    let Some(m) = &self.studio.monitor else {
      return false;
    };
    let t = m.time;
    let rate = m.rate;
    let duration = self.tape_duration();
    match cmd {
      Stop => self.pause_monitor(cx),
      Toggle if rate != 0. => self.pause_monitor(cx),
      StepBack | StepForward => {
        self.clear_monitor_audition();
        let step = if matches!(cmd, StepBack) { -1 } else { 1 };
        let target = self.tape.frame_grid().offset(t, step, duration);
        self.open_monitor(target, 0., cx);
      }
      Toggle | Forward | Reverse => {
        if matches!(self.snapshot.audition, Some(Audition::Around(_)))
          || self.marked_playback().is_some()
        {
          self.clear_monitor_audition();
        }
        let speed = if matches!(cmd, Toggle) {
          1.
        } else {
          transport::shuttle_rate(rate, matches!(cmd, Reverse))
        };
        let t = if t == duration && speed > 0. {
          0
        } else if t == 0 && speed < 0. {
          duration
        } else {
          t
        };
        self.open_monitor(t, speed, cx)
      }
      _ => return false,
    }
    true
  }
  pub(super) fn monitor_range(
    &mut self,
    range: Range<u64>,
    mode: Audition,
    cx: &mut Context<Self>,
  ) {
    if mode == Audition::Loop && self.snapshot.audition == Some(mode) {
      self.pause_monitor(cx);
      return;
    }
    let Some(row) = self.current_row() else {
      return;
    };
    let timing = self.tape.timing();
    let Some(start) = timing.position(row, range.start) else {
      return;
    };
    let Some(end) = timing.position(row, range.end) else {
      return;
    };
    if start >= end {
      return;
    }
    self.audition_monitor(start..end, mode, MonitorTarget::Clip, cx)
  }

  pub(super) fn audition_monitor(
    &mut self,
    range: Range<u64>,
    mode: Audition,
    target: MonitorTarget,
    cx: &mut Context<Self>,
  ) {
    let start = range.start;
    self.studio.audition = Some(MonitorPass {
      range,
      mode,
      target,
    });
    self.open_monitor(start, 1., cx)
  }

  pub(super) fn loop_join(&mut self, cx: &mut Context<Self>) {
    if self.studio.loop_range().is_some() {
      self.pause_monitor(cx);
      return;
    }
    if let Err(e) = self.start_join_loop(None, 950, cx) {
      self.studio.error = Some(e);
      cx.notify()
    }
  }
  pub(super) fn loop_transition(
    &mut self,
    point: crate::timing::EditPoint,
    cx: &mut Context<Self>,
  ) {
    if self.studio.looped_join() == Some(point.row) {
      self.focus_transition(point, cx);
    } else if self.tape.timing().edit_point(point.row) == Some(point)
      && let Err(error) = self.start_join_loop(Some(point.row + 2), 950, cx)
    {
      self.studio.error = Some(error);
      cx.notify();
    }
  }

  fn start_join_loop(
    &mut self,
    incoming: Option<usize>,
    pad: u64,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if self.preview.is_none() || self.comparison.active() || self.visible.len() < 2 {
      return Err("Select a sequence with at least two shots in single view.".into());
    }
    let timing = self.tape.timing();
    let row = if let Some(n) = incoming {
      n.saturating_sub(1)
    } else {
      self.current_edit().ok_or("Choose an edit to loop.")?.row + 1
    };
    if row == 0 || row >= self.visible.len() || pad == 0 {
      return Err("Choose an incoming shot from 2 onward and positive padding.".into());
    }
    let start = timing.start_ms(row).saturating_sub(pad);
    let end = timing
      .end_ms(row - 1)
      .saturating_add(pad)
      .min(self.tape_duration());
    self.prepare_monitor_view(View::Program);
    self.audition_monitor(start..end, Audition::Loop, MonitorTarget::Join(row - 1), cx);
    Ok(())
  }
}
