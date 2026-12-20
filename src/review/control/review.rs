use super::*;
use crate::{decisions::Decision, session::WaveformScale};

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Flag {
  Pick,
  Maybe,
  Reject,
  Clear,
}

impl Flag {
  fn decision(self) -> Option<Decision> {
    match self {
      Self::Pick => Some(Decision::Pick),
      Self::Maybe => Some(Decision::Maybe),
      Self::Reject => Some(Decision::Reject),
      Self::Clear => None,
    }
  }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Filter {
  query: Option<String>,
  decision: Option<flags::Filter>,
  score: Option<u8>,
  usage: Option<Usage>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct View {
  solo_tracks: Option<Vec<String>>,
  preview_visibility: Option<scene::PreviewVisibility>,
  source_tape: Option<bool>,
  filmstrips: Option<bool>,
  waveforms: Option<bool>,
  curves: Option<bool>,
  volume_curve: Option<bool>,
  clip_gain: Option<bool>,
  mixer: Option<bool>,
  reset_mixer_peaks: Option<bool>,
  timeline_collapsed: Option<bool>,
  perspective: Option<crate::render::observer::Perspective>,
  observer: Option<studio::observer::Change>,
  timeline_mode: Option<studio::observer::TimelineMode>,
  timeline_options: Option<bool>,
  playback_options: Option<bool>,
  playback_resolution: Option<crate::session::PlaybackResolution>,
  fixed_playhead: Option<bool>,
  snapping: Option<bool>,
  preview_marks: Option<bool>,
  preload_indicators: Option<bool>,
  timeline_thumbnails: Option<crate::session::TimelineThumbnails>,
  timeline_markers: Option<bool>,
  timeline_reuse: Option<bool>,
  timeline_occupied_only: Option<bool>,
  video_height: Option<u8>,
  audio_height: Option<u8>,
  waveform_scale: Option<WaveformScale>,
  viewer_zoom: Option<f32>,
  viewer_center: Option<[f32; 2]>,
  viewer_tools: Option<bool>,
  viewer_markers: Option<bool>,
  viewer_guides: Option<viewer::GuideChange>,
  source_monitor: Option<viewer::Change>,
  zoom: Option<tape::Zoom>,
  viewport_start_ms: Option<u64>,
  viewport_center_ms: Option<u64>,
  viewport_span_ms: Option<u64>,
  media_pool: Option<bool>,
  media_pool_width: Option<u16>,
  inspector_width: Option<u16>,
  notes_width: Option<u16>,
  inspector: Option<bool>,
  library_scope: Option<studio::Scope>,
  library_mode: Option<studio::PoolMode>,
  library_grid_columns: Option<grid::Columns>,
  file_grid_columns: Option<grid::Columns>,
  file_mode: Option<files::Mode>,
  file_sort_menu: Option<bool>,
  file_tape: Option<bool>,
  file_inspector: Option<files::Inspector>,
  file_markers: Option<bool>,
  file_marker_query: Option<String>,
  index_filter: Option<studio::IndexFilter>,
  library_query: Option<String>,
  library_source_file: Option<String>,
  inspector_section: Option<studio::Section>,
  key_index: Option<usize>,
  skim: Option<bool>,
  cinema: Option<bool>,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Marks {
  In {},
  Out {},
  GoIn {},
  GoOut {},
  #[cfg(feature = "visual-tests")]
  TestDrag {
    edge: marks::Mark,
    delta_px: i16,
    #[serde(default)]
    cancel: bool,
  },
  Adjust {
    edge: marks::Mark,
    source_ms: u64,
  },
  Clear {},
  Set {
    start_ms: u64,
    end_ms: u64,
  },
  Marker {
    number: usize,
    range: Option<bool>,
  },
  Previous {},
  Next {},
  Play {},
  Loop {},
}

impl Review {
  pub(super) fn agent_clips(
    &self,
    offset: usize,
    limit: usize,
    visible: bool,
    pool: bool,
    cx: &App,
  ) -> Result<Value, String> {
    if !(1..=500).contains(&limit) {
      return Err("Use a page size of 1 to 500 clips.".into());
    }
    if pool && (visible || self.preview.is_none()) {
      return Err("Use pool alone on an open sequence.".into());
    }
    if pool && self.studio.scope == studio::Scope::Layers {
      return Err("Use scene.placements with pool:true for layer inputs.".into());
    }
    if pool && self.studio.scope == studio::Scope::Files {
      return Err("Use files.list with pool:true for whole recordings.".into());
    }
    let uses = &self.library_uses;
    let matches = pool.then(|| self.pool_rows(cx));
    let program = pool && self.studio.scope == studio::Scope::Program;
    let visible = visible || program || (pool && self.studio.scope == studio::Scope::InCut);
    let total = if let Some(rows) = &matches {
      rows.len()
    } else if visible {
      self.visible.len()
    } else {
      self.library.clips.len()
    };
    let clips: Vec<_> = (offset..total)
      .take(limit)
      .map(|offset| {
        let row = matches.as_ref().map_or(offset, |rows| {
          rows.get(offset).expect("pool position within total")
        });
        let index = if visible {
          self.tape.placements.source(self.visible[row])
        } else {
          row
        };
        let source = &self.library.clips[index];
        let mut clip = json!(source);
        if source.image_sha256.is_some() {
          clip["kind"] = json!("image");
          clip["max_hold_ms"] = json!(library::inputs::HOLD_MS);
          clip["image_quality"] = json!(source.reviewed_quality());
        } else {
          clip["kind"] = json!("video");
        }
        clip["used"] = json!(uses.used(source));
        if let Some(placements) = uses.placements(source) {
          clip["project_uses"] = json!(placements);
          clip["layer_uses"] = json!(uses.layers(source));
        }
        clip["clip_id"] = clip["segment_id"].clone();
        if visible && self.preview.is_some() {
          clip["shot_id"] = json!(self.shot_id(self.visible[row]));
          if pool {
            clip["shot"] = json!(row + 1);
            clip["retained"] = json!(self.tape.shot_range(row));
            if program {
              clip["program"] = self.program_sample_info(row, cx);
            }
          }
        }
        clip["decision"] = json!(self.flags.get(index));
        clip["flag_blocked"] = json!(self.flags.blocked(index));
        clip
      })
      .collect();
    Ok(json!({"offset":offset,"total":total,"clips":clips}))
  }

  pub(super) fn agent_reference(&self) -> Result<Value, String> {
    if self.files.active() {
      self.require_frame()?;
      let (file, range) = self.file_reference().ok_or("Choose a recording first.")?;
      return Ok(json!({"source_file":file,"start_ms":range.start,"end_ms":range.end}));
    }
    let index = self.selected.ok_or("Select a source clip first.")?;
    let clip = self.playback_clip(index);
    let range = self.selection().unwrap_or(clip.start_ms..clip.end_ms);
    let point = self
      .point(&clip)
      .filter(|point| range.contains(&point.time_ms));
    let mut result = json!(reference::SourceReference::new(&clip, range));
    result["marker"] = json!(point);
    result["clip_id"] = json!(clip.segment_id);
    if self.preview.is_some() {
      result["shot_id"] = json!(self.shot_id(index));
      result["sequence_id"] = json!(self.tape.sequence_id);
    }
    Ok(result)
  }

  pub(super) fn agent_view(
    &mut self,
    view: View,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let track_controls = view.timeline_options == Some(true) || view.mixer == Some(true);
    let tracks = studio::observer::TimelineMode::Tracks;
    if track_controls && view.timeline_mode.is_some_and(|mode| mode != tracks) {
      return Err("Choose Tracks to open the mixer or timeline options.".into());
    }
    let mode = view
      .timeline_mode
      .or_else(|| track_controls.then_some(tracks));
    let settings = self.next_review_settings(view.perspective, view.observer, mode)?;
    if let Some(preview) = &view.preview_visibility {
      if view.solo_tracks.is_some() {
        return Err("Set preview_visibility and solo_tracks separately.".into());
      }
      self.validate_visibility_preview(preview)?;
    }
    if let Some(ids) = &view.solo_tracks {
      self.validate_solo(ids)?;
    }
    if view.source_tape.is_some() || view.filmstrips.is_some() {
      self.require_review()?;
    }
    if (view.file_mode.is_some()
      || view.file_grid_columns.is_some()
      || view.file_inspector.is_some()
      || view.file_markers.is_some()
      || view.file_marker_query.is_some()
      || view.file_tape.is_some()
      || view.file_sort_menu.is_some())
      && !self.files.active()
    {
      return Err("Open Files to change the source file layout.".into());
    }
    if view.file_sort_menu == Some(true)
      && (view.media_pool == Some(false) || view.cinema == Some(true))
    {
      return Err("Show the file pane to open its sort menu.".into());
    }
    if view.file_inspector == Some(files::Inspector::Shots) && self.project.is_none() {
      return Err("Open a project to inspect timeline uses.".into());
    }
    if view
      .file_marker_query
      .as_ref()
      .is_some_and(|q| q.contains(['\r', '\n', '\0']))
    {
      return Err("Use a single-line marker search.".into());
    }
    if self.preview.is_none()
      && (view.library_scope.is_some()
        || view.library_mode.is_some()
        || view.library_grid_columns.is_some()
        || view.index_filter.is_some()
        || view.library_query.is_some()
        || view.library_source_file.is_some()
        || view.inspector_section.is_some()
        || view.curves.is_some()
        || view.volume_curve.is_some()
        || view.clip_gain.is_some()
        || view.mixer.is_some()
        || view.reset_mixer_peaks.is_some()
        || view.playback_resolution.is_some()
        || view.playback_options.is_some()
        || view.timeline_collapsed.is_some()
        || view.timeline_options.is_some()
        || view.fixed_playhead.is_some()
        || view.snapping.is_some()
        || view.preview_marks.is_some()
        || view.timeline_thumbnails.is_some()
        || view.timeline_markers.is_some()
        || view.timeline_reuse.is_some()
        || view.timeline_occupied_only.is_some()
        || view.video_height.is_some()
        || view.audio_height.is_some())
    {
      return Err("Open a sequence to inspect shots.".into());
    }
    let opening_track_tool = view.playback_options == Some(true)
      || view.timeline_options == Some(true)
      || view.mixer == Some(true);
    if view.timeline_collapsed == Some(true) && opening_track_tool {
      return Err("Show the timeline tracks before opening timeline tools.".into());
    }
    let collapsed = view
      .timeline_collapsed
      .or_else(|| (opening_track_tool || view.timeline_mode.is_some()).then_some(false));
    if collapsed.is_some_and(|state| state != self.studio.timeline_collapsed)
      && !self.can_resize_timeline()
    {
      return Err("Finish the comparison or drag before resizing the timeline.".into());
    }
    if view.playback_options == Some(true) && view.timeline_options == Some(true) {
      return Err("Open either playback or timeline options.".into());
    }
    let viewer = self.active_panels().viewer.updated(viewer::Change {
      zoom: view.viewer_zoom,
      center: view.viewer_center,
      markers: view.viewer_markers,
      guides: view.viewer_guides,
    })?;
    let source = if let Some(change) = view.source_monitor {
      if !self.source_viewer_visible() || view.cinema == Some(true) {
        return Err("Show both viewers to adjust the source monitor.".into());
      }
      if self.source_viewer_skim().is_some() {
        return Err("Load or dismiss the skim before adjusting the source monitor.".into());
      }
      Some(self.viewer.source.updated(change)?)
    } else {
      None
    };
    use workspace::Panel::*;
    let mut widths = self.active_panels().widths;
    for (panel, requested) in [
      (MediaPool, view.media_pool_width),
      (Inspector, view.inspector_width),
      (Notes, view.notes_width),
    ] {
      if let Some(width) = requested {
        widths = widths.with_width(panel, width, self.preview.is_some())?;
      }
    }
    let current = self.studio.tracks;
    let tracks = crate::session::TrackLayout {
      thumbnails: view.timeline_thumbnails.unwrap_or(current.thumbnails),
      occupied_only: view.timeline_occupied_only.unwrap_or(current.occupied_only),
      hide_reuse: view.timeline_reuse.map_or(current.hide_reuse, |show| !show),
      hide_clip_markers: view
        .timeline_markers
        .map_or(current.hide_clip_markers, |show| !show),
      video_height: view.video_height.unwrap_or(current.video_height),
      audio_height: view.audio_height.unwrap_or(current.audio_height),
    }
    .validated()?;
    if view
      .library_query
      .as_ref()
      .is_some_and(|q| q.contains(['\n', '\r']))
    {
      return Err("Use a single-line Media Pool search.".into());
    }
    if let Some(file) = &view.library_source_file
      && !file.is_empty()
    {
      if self.files.find(file).is_none() {
        return Err("Unknown recording in the Media Pool.".into());
      }
      if view.library_scope.is_some_and(|s| s != studio::Scope::All)
        || view.library_mode == Some(studio::PoolMode::Index)
      {
        return Err("Use library_source_file with Clips in grid or list view.".into());
      }
    }
    if let Some(index) = view.key_index {
      self.validate_key(view.inspector_section.unwrap_or(self.studio.section), index)?;
    }
    let zoom = match (view.zoom, view.viewport_span_ms) {
      (Some(_), Some(_)) => return Err("Choose zoom or viewport_span_ms.".into()),
      (_, Some(0)) => return Err("Use a positive viewport_span_ms.".into()),
      (_, Some(span)) => Some(tape::Zoom::Span(span)),
      (zoom, None) => zoom,
    };
    let anchor = viewport::Anchor::parse(view.viewport_start_ms, view.viewport_center_ms)?;
    let viewport = if let Some(anchor) = anchor {
      if view.zoom.is_some() {
        return Err("Choose a viewport position or a zoom action.".into());
      }
      self.require_frame()?;
      if self.files.active() {
        Some(self.file_window_from(anchor, view.viewport_span_ms)?)
      } else {
        if !view.source_tape.unwrap_or(self.tape.enabled) {
          return Err("Enable Source Tape before panning.".into());
        }
        if view.fixed_playhead.unwrap_or(self.fixed_playhead()) {
          return Err("Release the fixed playhead to pan independently.".into());
        }
        Some(anchor.window(
          self.projected_viewport(),
          0,
          view.viewport_span_ms,
          self.tape_zoom_return(),
        )?)
      }
    } else {
      None
    };
    if matches!(zoom, Some(tape::Zoom::ToggleFit)) && view.fixed_playhead.is_some() {
      return Err("Toggle zoom and change the fixed playhead in separate requests.".into());
    }
    if matches!(zoom, Some(tape::Zoom::Recording)) {
      self.require_review()?;
      if self.current_row().is_none() {
        return Err("Select a clip to frame its recording.".into());
      }
    }
    if zoom.is_some() {
      if self.files.active() {
        self.require_frame()?
      } else if !view.source_tape.unwrap_or(self.tape.enabled) {
        return Err("Enable Source Tape before zooming.".into());
      }
    }
    if view
      .source_tape
      .is_some_and(|enabled| enabled != self.tape.enabled)
    {
      self.toggle_tape(window, cx);
    }
    self.active_panels_mut().viewer = viewer;
    if let Some(tools) = view.viewer_tools {
      self.active_panels_mut().viewer_tools = tools;
    }
    if let Some(source) = source {
      self.viewer.source = source;
    }
    self.active_panels_mut().widths = widths;
    if view.library_mode.is_some()
      || view.library_scope.is_some()
      || view.library_query.is_some()
      || view.library_source_file.is_some()
      || view.index_filter.is_some()
    {
      self.assets.close_dock();
    }
    self.set_panels(view.media_pool, view.inspector);
    if let Some(section) = view.inspector_section {
      self.inspect_shot_section(section, cx);
    }
    if let Some(index) = view.key_index {
      self.browse_key(index);
    }
    if let Some(panel) = view.file_inspector {
      self.select_file_inspector(panel, cx);
    }
    if let Some(show) = view.file_markers {
      self.files.hide_markers = !show;
    }
    if let Some(query) = view.file_marker_query {
      self.set_file_marker_query(query, cx);
    }
    if let Some(enabled) = view.file_tape {
      self.set_file_tape(enabled, cx);
    }
    if let Some(mode) = view.file_mode {
      self.set_file_mode(mode, cx);
    }
    if let Some(columns) = view.file_grid_columns {
      self.set_grid_columns(grid::Pool::Files, columns, cx);
    }
    if let Some(columns) = view.library_grid_columns {
      self.set_grid_columns(grid::Pool::Library, columns, cx);
    }
    if let Some(open) = view.file_sort_menu {
      self.files.sort_open = open;
      if open {
        self.panels.show_pool();
        self.focus_player(window, cx);
      }
    }
    if self.skim.pool_target().is_some()
      && (view.library_mode.is_some()
        || view.library_scope.is_some()
        || view.library_query.is_some()
        || view.library_source_file.is_some())
    {
      self.clear_skim(cx);
    }
    if let Some(mode) = view.library_mode {
      self.studio.set_pool_mode(mode);
    }
    if let Some(filter) = view.index_filter {
      self.studio.index_filter = filter;
    }
    if let Some(file) = view.library_source_file {
      self.filter_pool_recording((!file.is_empty()).then_some(file), cx);
    }
    if let Some(query) = view.library_query {
      self
        .pool_search
        .update(cx, |input, cx| input.set_text(query, cx));
      self.studio.pool_focus.set(None);
    }
    if let Some(scope) = view.library_scope {
      self.studio.set_pool_scope(scope);
    }
    if view
      .skim
      .is_some_and(|enabled| enabled == self.skim.disabled)
    {
      self.toggle_skim(window, cx);
    }
    if let Some(filmstrips) = view.filmstrips
      && self.panels.filmstrips != filmstrips
    {
      self.panels.filmstrips = filmstrips;
      self.scroll = UniformListScrollHandle::new();
      if let Some(row) = self.current_row() {
        self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
      }
    }
    if let Some(settings) = settings {
      self.apply_review_settings(
        settings,
        view.perspective.is_some() || view.observer.is_some(),
        cx,
      );
    }
    self.studio.tracks = tracks;
    if let Some(enabled) = view.preload_indicators {
      self.studio.hide_preload_indicators = !enabled;
    }
    if let Some(enabled) = view.preview_marks {
      self.studio.hide_preview_marks = !enabled;
    }
    if let Some(enabled) = view.snapping {
      self.studio.disable_snapping = !enabled;
    }
    if let Some(state) = collapsed {
      self.set_timeline_collapsed(state, cx);
    }
    if let Some(open) = view.timeline_options {
      self.set_timeline_options(open);
    }
    if let Some(open) = view.playback_options {
      self.set_playback_options(open);
    }
    if let Some(resolution) = view.playback_resolution {
      self.set_playback_resolution(resolution, cx);
    }
    if let Some(visible) = view.curves {
      self.studio.hide_curves = !visible;
    }
    if let Some(visible) = view.volume_curve {
      self.studio.volume_curve = visible;
    }
    if let Some(visible) = view.clip_gain {
      self.studio.clip_gain = visible;
    }
    if let Some(visible) = view.mixer {
      self.studio.mixer.open = visible;
    }
    if view.reset_mixer_peaks == Some(true) {
      self.studio.mixer.reset_peaks();
    }
    if let Some(visible) = view.waveforms {
      self.waveforms.hidden = !visible;
    }
    if let Some(scale) = view.waveform_scale {
      self.waveforms.scale = scale;
    }
    if view
      .cinema
      .is_some_and(|on| on != self.active_panels().cinema)
    {
      self.toggle_cinema(window, cx);
    }
    if let Some(enabled) = view.fixed_playhead
      && !matches!(zoom, Some(tape::Zoom::Fit))
    {
      self.set_fixed_playhead(enabled);
    }
    if let Some(viewport) = viewport {
      if self.files.active() {
        self.set_file_view(viewport, cx);
      } else {
        self.set_tape_window(viewport, cx);
      }
      self.focus_player(window, cx);
    } else if let Some(zoom) = zoom {
      if self.files.active() {
        self.zoom_file(zoom, window, cx)
      } else {
        self.zoom_tape(zoom, window, cx);
      }
    }
    if view.fixed_playhead == Some(true) && matches!(zoom, Some(tape::Zoom::Fit)) {
      self.set_fixed_playhead(true);
    }
    if let Some(preview) = view.preview_visibility {
      self.set_visibility_preview(preview, cx);
    }
    if let Some(ids) = view.solo_tracks {
      self.set_solo_tracks(ids, cx);
    }
    Ok(())
  }

  pub(super) fn agent_filter(
    &mut self,
    filter: Filter,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_review()?;
    if filter.score.is_some_and(|score| !(1..=5).contains(&score)) {
      return Err("Choose an image quality score from 1 to 5.".into());
    }
    let query = filter.query.unwrap_or_default();
    if query.contains(['\n', '\r', '\0']) {
      return Err("Use one line for the search query.".into());
    }
    self
      .search
      .update(cx, |search, cx| search.set_text(query, cx));
    self.usage = filter.usage.unwrap_or(Usage::All);
    self.score = filter.score;
    self.flag_filter = filter.decision.unwrap_or_default();
    self.filter(cx, false);
    Ok(())
  }

  pub(super) fn agent_flag(
    &mut self,
    id: &str,
    flag: Flag,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_review()?;
    let row = self.agent_row(Some(id), None)?;
    let index = self.visible[row];
    if self.flags.blocked(index) {
      return Err("Flag unavailable for this clip.".into());
    }
    self.select(index, cx);
    self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
    let decision = flag.decision();
    self.flag_current(decision, false, window, cx);
    if self.flags.get(index) != decision {
      return Err("Could not apply the flag.".into());
    }
    Ok(())
  }

  pub(super) fn agent_history(
    &mut self,
    redo: bool,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if self.preview.is_some() {
      if !self.can_revisit_order(redo) {
        return Err("No available edit history in this sequence.".into());
      }
      if redo {
        self.redo_order(cx);
      } else {
        self.undo_order(cx);
      }
    } else {
      let step = if redo {
        flags::Step::Redo
      } else {
        flags::Step::Undo
      };
      if !self.can_revisit_flag(step) {
        return Err("No available flag history.".into());
      }
      self.revisit_flag(step, window, cx);
    }
    Ok(())
  }

  pub(super) fn agent_marks(
    &mut self,
    action: Marks,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    #[cfg(feature = "visual-tests")]
    if let Marks::TestDrag {
      edge,
      delta_px,
      cancel,
    } = action
    {
      return self.test_mark_drag(edge, delta_px, cancel, window, cx);
    }
    if self.preview.is_some() && matches!(action, Marks::Next {} | Marks::Previous {}) {
      return self.step_index_marker(matches!(action, Marks::Next {}), window, cx);
    }
    if !self.files.active() {
      self.require_review()?;
    }
    self.require_frame()?;
    match action {
      Marks::In {} => self.mark(marks::Mark::In, window, cx),
      Marks::Out {} => self.mark(marks::Mark::Out, window, cx),
      Marks::GoIn {} => self.jump_mark(marks::Mark::In, window, cx)?,
      Marks::GoOut {} => self.jump_mark(marks::Mark::Out, window, cx)?,
      #[cfg(feature = "visual-tests")]
      Marks::TestDrag { .. } => unreachable!(),
      Marks::Adjust { edge, source_ms } => self.adjust_mark(edge, source_ms, window, cx)?,
      Marks::Clear {} => self.clear_marks(cx),
      Marks::Set { start_ms, end_ms } => {
        if start_ms < self.snapshot.start_ms || end_ms > self.snapshot.end_ms || start_ms >= end_ms
        {
          return Err("Marks must stay inside the current source.".into());
        }
        self.replace_source_marks(
          marks::Marks {
            start: Some(start_ms),
            end: Some(end_ms),
          },
          cx,
        );
      }
      Marks::Marker { number, range } => {
        let index = number
          .checked_sub(1)
          .ok_or("Marker numbers start at one.")?;
        if self.files.active() {
          return self.seek_file_marker(index, range.unwrap_or(false), cx);
        }
        let point = self
          .current()
          .and_then(|clip| clip.time_points.get(index))
          .ok_or("Unknown marker.")?;
        if range.unwrap_or(false) {
          self
            .playable_marker(point)
            .ok_or("The marker has no range.")?;
          self.use_marker_range(index, window, cx);
        } else {
          self.set_point(Some(index), window, cx);
        }
      }
      Marks::Next {} | Marks::Previous {} => {
        if self.files.active() {
          return self.step_file_marker(matches!(action, Marks::Next {}), window, cx);
        }
        self.jump_marker(matches!(action, Marks::Next {}), window, cx)
      }
      Marks::Play {} | Marks::Loop {} => {
        self
          .selection()
          .ok_or("Set marks before playing a range.")?;
        let mode = if matches!(action, Marks::Loop {}) {
          Audition::Loop
        } else {
          Audition::Once
        };
        if mode != Audition::Loop || self.snapshot.audition != Some(Audition::Loop) {
          self.preview_range(mode, window, cx);
        }
      }
    }
    Ok(())
  }
}
