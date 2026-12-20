mod assets;
mod control;
mod drafts;
pub(crate) use drafts::cut;
mod files;
mod filmstrip;
mod flags;
mod grid;
mod icons;
mod input_tip;
mod labels;
use icons::{Icon, icon_button};
mod marker_pins;
mod marks;
mod mesh;
mod mixer;
mod music;
mod notes;
mod playhead;
mod pool;
mod preview;
mod preview_cache;
mod projects;
mod reference;
mod resume;
pub(crate) use resume::Workspace as ResumeWorkspace;
mod rows;
use rows::PoolRows;
mod scene;
mod skim;
mod slider;
mod source_viewer;
mod studio;
mod tape;
mod timeline;
mod transport;
mod viewer;
mod viewport;
mod waveforms;
mod workspace;

use crate::{
  library::{self, Clip, Library, TimePoint, format_time},
  media,
  player::{Audition, Player, Snapshot},
  search::{SearchChanged, SearchInput},
  thumbnails::Thumbnails,
};
use gpui::{
  App, Bounds, ClipboardItem, Context, Div, Entity, FocusHandle, KeyBinding, MouseButton,
  PathPromptOptions, Pixels, ScrollStrategy, SharedString, Stateful, Subscription, Task,
  UniformListScrollHandle, Window, actions, canvas, div, prelude::*, px, relative, rgb,
  uniform_list,
};
use std::{path::PathBuf, time::Duration};

const BASE: u32 = 0x111315;
const PANEL: u32 = 0x1b1e22;
const RAISED: u32 = 0x25292e;
const BORDER: u32 = 0x353a41;
const TEXT: u32 = 0xe8eaed;
const MUTED: u32 = 0xa2aab4;
const ACCENT: u32 = 0x73d6ce;
const SPEED: u32 = 0x97b9ff;
const SELECTED: u32 = 0x233f41;
const TRANSITION: u32 = 0xf2b76a;
const GOLD: u32 = 0xffcd78;
const PLAYHEAD: u32 = 0xff564c;
const PRELOAD_READY: u32 = 0x469fff;
const PRELOAD_PREPARING: u32 = 0xff776c;

actions!(
  clip_review,
  [
    FocusSearch,
    ReloadClips,
    TogglePlayback,
    SaveEdit,
    LoopRange,
    UndoReview,
    RedoReview
  ]
);

pub fn install_key_bindings(cx: &mut App) {
  cx.bind_keys([
    KeyBinding::new("cmd-f", FocusSearch, Some("ClipReview")),
    KeyBinding::new("cmd-f", FocusSearch, Some("MediaInputs")),
    KeyBinding::new("cmd-r", ReloadClips, Some("ClipReview")),
    KeyBinding::new("cmd-s", SaveEdit, Some("ClipReview && !ClipSearch")),
    KeyBinding::new("space", TogglePlayback, Some("ClipReview && !ClipSearch")),
    KeyBinding::new("cmd-l", LoopRange, Some("ClipReview && !ClipSearch")),
    KeyBinding::new("cmd-z", UndoReview, Some("ClipReview && !ClipSearch")),
    KeyBinding::new("cmd-shift-z", RedoReview, Some("ClipReview && !ClipSearch")),
  ]);
}

#[derive(Clone, Copy, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum Usage {
  #[default]
  All,
  Used,
  Unused,
}

impl Usage {
  const OPTIONS: [(Self, &'static str); 3] = [
    (Self::All, "All clips"),
    (Self::Used, "Used"),
    (Self::Unused, "Unused"),
  ];

  fn matches(self, used: bool) -> bool {
    match self {
      Self::All => true,
      Self::Used => used,
      Self::Unused => !used,
    }
  }
}

enum MediaState {
  Empty,
  Loading,
  Loaded { aspect_ratio: f32 },
  Failed(String),
}

struct Scrub {
  mark: Option<marks::Drag>,
  span: timeline::Span,
  source_ms: u64,
  resume_rate: f32,
}

#[derive(Clone, Copy)]
enum Directory {
  Clips,
  Source,
}

pub struct Review {
  mesh_path: Option<PathBuf>,
  mesh: Option<mesh::Panel>,
  project: Option<crate::project::Project>,
  project_start: Option<String>,
  project_tabs: projects::TabStrip,
  resume_workspace: Option<ResumeWorkspace>,
  layer_bookmarks: std::collections::BTreeMap<String, scene::LayerBookmark>,
  sequence_bookmarks: std::collections::HashMap<String, resume::Bookmark>,
  tabs: std::collections::HashMap<String, projects::Tab>,
  offscreen: bool,
  exporting_png: bool,
  clips_dir: PathBuf,
  source_dir: Option<PathBuf>,
  library: Library,
  assets: assets::Pool,
  files: files::Browser,
  file_search: Entity<SearchInput>,
  file_marker_search: Entity<SearchInput>,
  search_index: Vec<String>,
  visible: Vec<usize>,
  selected: Option<usize>,
  restore: Option<(String, u64)>,
  point_index: Option<usize>,
  marks: marks::Marks,
  flags: flags::Store,
  drafts: drafts::Drafts,
  versions: Option<drafts::VersionSession>,
  flag_filter: flags::Filter,
  flag_counts: flags::Counts,
  tape: tape::SourceTape,
  preview: Option<preview::ReturnPoint>,
  comparison: tape::Comparison,
  usage: Usage,
  library_uses: projects::ClipUses,
  score: Option<u8>,
  search: Entity<SearchInput>,
  pool_search: Entity<SearchInput>,
  asset_search: Entity<SearchInput>,
  notes: notes::Notes,
  note_input: Entity<SearchInput>,
  note_scroll: gpui::ScrollHandle,
  thumbnails: Thumbnails,
  inspections: scene::Inspections,
  waveforms: waveforms::Waveforms,
  music: music::Music,
  skim: skim::Skimmer,
  source_viewer: Option<source_viewer::SourceViewer>,
  resume_source: Option<source_viewer::SavedSource>,
  panels: workspace::Panels,
  viewer: viewer::Interaction,
  panel_drag: Option<workspace::PanelDrag>,
  slider_drag: Option<slider::Slider>,
  visits: workspace::FolderViews,
  focus: FocusHandle,
  clock: playhead::Clock,
  jog: Option<playhead::Jog>,
  preview_drag: Option<source_viewer::PreviewDrag>,
  transition_entry: Option<tape::TransitionEntry>,
  transition_trim: Option<tape::TransitionTrim>,
  video_entry: Option<tape::VideoEntry>,
  scene_entry: Option<scene::Entry>,
  audio_entry: Option<tape::AudioEntry>,
  scroll: UniformListScrollHandle,
  inspector_scroll: gpui::ScrollHandle,
  load_generation: u64,
  media_generation: u64,
  loading: bool,
  load_error: Option<String>,
  status: Option<String>,
  player: Result<Player, String>,
  media: MediaState,
  snapshot: Snapshot,
  scrub: Option<Scrub>,
  muted: bool,
  control: control::Connection,
  studio: studio::Studio,
  agent_tracks: Vec<PathBuf>,
  _poll_player: Task<()>,
  _search_subscriptions: [Subscription; 5],
}

impl Review {
  pub fn new(
    clips_dir: PathBuf,
    source_dir: Option<PathBuf>,
    project: Option<crate::project::Project>,
    offscreen: bool,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Self {
    let search = cx.new(SearchInput::new);
    let subscription = cx.subscribe(&search, |view, _, _: &SearchChanged, cx| {
      view.filter(cx, false);
    });
    let file_search = cx.new(SearchInput::for_files);
    let file_subscription = cx.subscribe(&file_search, |view, _, _: &SearchChanged, cx| {
      view.filter_files(cx);
    });
    let file_marker_search = cx.new(SearchInput::for_file_markers);
    let marker_subscription =
      cx.subscribe(&file_marker_search, |view, _, _: &SearchChanged, cx| {
        view.files.reset_marker_search();
        cx.notify();
      });
    let asset_search = cx.new(SearchInput::for_assets);
    let asset_subscription = cx.subscribe(&asset_search, |view, input, _: &SearchChanged, cx| {
      view.assets.filter(input.read(cx).query());
      cx.notify();
    });
    let pool_search = cx.new(SearchInput::for_pool);
    let pool_subscription = cx.subscribe(&pool_search, |view, _, _: &SearchChanged, cx| {
      if view.skim.pool_target().is_some() {
        view.clear_skim(cx);
      }
      view.studio.pool_focus.set(None);
      view.studio.index_focus.set(None);
      cx.notify();
    });
    let focus = cx.focus_handle();
    let player = Self::native_player(window, cx, offscreen);
    let poll_player = cx.spawn(async move |view, cx| {
      let mut interval_ms = 16;
      loop {
        cx.background_executor()
          .timer(Duration::from_millis(interval_ms))
          .await;
        let Ok(active) = view.update(cx, |view, cx| {
          view.poll_flags(cx);
          view.poll_render(cx);
          view.poll_video_preview(cx);
          view.poll_assets(cx);
          view.poll_edit(cx);
          view.flush_history(cx);
          view.poll_notes(cx);
          view.pan_during_move(cx);
          view.poll_wheel_seek(cx);
          if view.comparison.expire_feedback() {
            cx.notify();
          }
          view.refresh_player(cx);
          view.advance_version_cuts(cx);
          // Offscreen and occluded windows do not get a draw for every
          // decoded picture. Keep the meter snapshot on the playback clock.
          if view.studio.mixer.open {
            view.request_meters(cx);
          }
          let motion = view.poll_mesh(cx);
          view.poll_source_viewer(cx)
            || motion
            || view.drafts.busy()
            || view.notes.saving()
            || view.snapshot.playing
            || view.snapshot.seeking
            || view.comparison.playing()
            || view.scrub.is_some()
            || view.video_preview_pending()
            || view.tape.moving_shot()
            || view.tape.wheel_seek.is_some()
            || view.tape.active_rate().is_some()
        }) else {
          break;
        };
        interval_ms = if active { 16 } else { 80 };
      }
    });
    let mesh_path = project
      .as_ref()
      .map(|p| p.path.with_extension("mesh.json"))
      .unwrap_or_else(|| clips_dir.join(".clip-review/mesh.json"));
    let mut view = Self {
      mesh_path: mesh_path.is_file().then_some(mesh_path),
      mesh: None,
      offscreen,
      exporting_png: false,
      project_start: project.as_ref().and_then(|p| p.default_sequence_id.clone()),
      project_tabs: Default::default(),
      resume_workspace: None,
      project,
      sequence_bookmarks: Default::default(),
      layer_bookmarks: Default::default(),
      tabs: Default::default(),
      clips_dir,
      source_dir,
      assets: Default::default(),
      library: Library {
        clips: Vec::new(),
        errors: Vec::new(),
      },
      files: files::Browser::default(),
      file_search,
      file_marker_search,
      search_index: Vec::new(),
      visible: Vec::new(),
      selected: None,
      restore: None,
      point_index: None,
      marks: marks::Marks::default(),
      flags: flags::Store::default(),
      drafts: Default::default(),
      versions: None,
      flag_filter: flags::Filter::Any,
      flag_counts: flags::Counts::default(),
      tape: tape::SourceTape::default(),
      preview: None,
      comparison: tape::Comparison::default(),
      usage: Usage::All,
      library_uses: Default::default(),
      score: None,
      search,
      pool_search,
      asset_search,
      notes: Default::default(),
      note_input: cx.new(SearchInput::for_note),
      note_scroll: gpui::ScrollHandle::new(),
      thumbnails: Thumbnails::default(),
      inspections: Default::default(),
      waveforms: Default::default(),
      music: Default::default(),
      skim: skim::Skimmer::default(),
      source_viewer: None,
      resume_source: None,
      panels: workspace::Panels::default(),
      viewer: viewer::Interaction::default(),
      panel_drag: None,
      slider_drag: None,
      visits: workspace::FolderViews::default(),
      focus,
      clock: playhead::Clock::new(cx),
      jog: None,
      preview_drag: None,
      transition_entry: None,
      transition_trim: None,
      video_entry: None,
      scene_entry: None,
      audio_entry: None,
      scroll: UniformListScrollHandle::new(),
      inspector_scroll: gpui::ScrollHandle::new(),
      load_generation: 0,
      media_generation: 0,
      loading: false,
      load_error: None,
      status: None,
      player,
      media: MediaState::Empty,
      snapshot: Snapshot::default(),
      scrub: None,
      muted: false,
      control: Default::default(),
      studio: Default::default(),
      agent_tracks: Vec::new(),
      _poll_player: poll_player,
      _search_subscriptions: [
        subscription,
        pool_subscription,
        asset_subscription,
        file_subscription,
        marker_subscription,
      ],
    };
    view.reload(cx);
    view
  }

  fn native_player(window: &mut Window, cx: &mut App, offscreen: bool) -> Result<Player, String> {
    let player = Player::new(window, cx, offscreen)?;
    let surface = player.view();
    surface.reserve_action::<FocusSearch>();
    surface.reserve_action::<ReloadClips>();
    surface.reserve_action::<TogglePlayback>();
    surface.reserve_action::<SaveEdit>();
    surface.reserve_action::<LoopRange>();
    surface.reserve_action::<UndoReview>();
    surface.reserve_action::<RedoReview>();
    Ok(player)
  }

  pub(crate) fn offscreen(&self) -> bool {
    self.offscreen
  }

  pub fn focus_player(&self, window: &mut Window, cx: &mut Context<Self>) {
    self.focus.focus(window, cx);
  }

  pub fn resume_at(&mut self, id: String, source_ms: u64) {
    self.restore = Some((id, source_ms));
  }

  pub(crate) fn layout(&self) -> crate::session::Layout {
    crate::session::Layout {
      source_tape: self.review_tape().enabled,
      filmstrips: self.panels.filmstrips,
      hide_waveforms: self.waveforms.hidden,
      waveform_scale: self.waveforms.scale,
      tracks: self.studio.tracks,
      library_widths: self.panels.widths,
      sequence_widths: self.studio.panels.widths,
      fixed_playhead: self.studio.fixed_playhead,
      disable_snapping: self.studio.disable_snapping,
      hide_preview_marks: self.studio.hide_preview_marks,
      hide_preload_indicators: self.studio.hide_preload_indicators,
      playback_resolution: self.studio.playback_resolution,
    }
  }

  pub(crate) fn restore_layout(&mut self, layout: crate::session::Layout) {
    self.tape.enabled = layout.source_tape;
    self.panel_drag = None;
    self.slider_drag = None;
    self.jog = None;
    self.preview_drag = None;
    self.viewer = viewer::Interaction::default();
    self.panels.viewer = viewer::Settings::default();
    self.studio.panels.viewer = viewer::Settings::default();
    self.panels.viewer_tools = false;
    self.studio.panels.viewer_tools = false;
    self.panels.widths = layout.library_widths.sanitized(false);
    self.studio.panels.widths = layout.sequence_widths.sanitized(true);
    self.waveforms.hidden = layout.hide_waveforms;
    self.waveforms.scale = layout.waveform_scale;
    self.studio.tracks = layout.tracks.validated().unwrap_or_default();
    self.studio.fixed_playhead = layout.fixed_playhead;
    self.studio.disable_snapping = layout.disable_snapping;
    self.studio.hide_preview_marks = layout.hide_preview_marks;
    self.studio.hide_preload_indicators = layout.hide_preload_indicators;
    self.studio.playback_resolution = layout.playback_resolution;
    self.studio.playback_options = false;
    self.set_timeline_options(false);
    if self.panels.filmstrips != layout.filmstrips {
      self.panels.filmstrips = layout.filmstrips;
      self.scroll = UniformListScrollHandle::new();
    }
  }

  pub fn resume_position(&self) -> Option<(&str, u64)> {
    // The session writer keeps the last playable position during a preview.
    if self.preview.is_some()
      || self.files.before_review().is_some()
      || self.loading
      || self.scrub.is_some()
      || self.tape.dragging()
      || !self.snapshot.ready
    {
      return None;
    }
    Some((&self.current()?.segment_id, self.resume_source_ms()))
  }

  pub fn clips_dir(&self) -> &std::path::Path {
    &self.clips_dir
  }

  fn current(&self) -> Option<&Clip> {
    self
      .selected
      .and_then(|index| self.library.clips.get(self.tape.placements.source(index)))
  }

  fn point<'a>(&self, clip: &'a Clip) -> Option<&'a TimePoint> {
    clip.time_points.get(self.point_index?)
  }

  fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.assets.open() {
      self.assets.focus = source_viewer::Pane::Source;
      cx.focus_view(&self.asset_search, window);
      cx.notify();
      return;
    }
    self.notes.open = false;
    if self.files.active() {
      self.panels.show_pool();
      cx.focus_view(&self.file_search, window);
    } else if self.preview.is_some() {
      self.studio.panels.show_pool();
      cx.focus_view(&self.pool_search, window);
    } else {
      self.panels.show_pool();
      cx.focus_view(&self.search, window);
    }
    cx.notify();
  }

  fn reload(&mut self, cx: &mut Context<Self>) {
    if self.files.saving() || self.notes.saving() || self.notes.composing() {
      return;
    }
    self.project_tabs.close();
    self.close_files(cx);
    self.restore_before_file_review(cx);
    // Returning from Files or a timeline can leave a paused seek pending.
    // Only the decoder opened after the rescan may consume that position.
    self.media_generation += 1;
    if self.restore.is_none() && !self.snapshot.seeking {
      self.restore = self
        .tape
        .requested_time()
        .and_then(|ms| self.current().map(|clip| (clip.segment_id.clone(), ms)))
        .or_else(|| self.resume_position().map(|(id, ms)| (id.to_owned(), ms)));
    }
    let note_panel = self.notes.open && self.current().is_some();
    self.notes = Default::default();
    self.note_scroll = gpui::ScrollHandle::new();
    self.flags.finish();
    self.drafts = Default::default();
    self.source_viewer = None;
    self.viewer.source = Default::default();
    self.resume_source = None;
    self.clear_skim(cx);
    self.tape.reset_clip();
    let path = self.clips_dir.clone();
    let project = self.project.clone();
    let sources = self.source_dir.clone();
    self.load_generation += 1;
    let generation = self.load_generation;
    self.loading = true;
    self.load_error = None;
    cx.notify();
    let work = cx.background_spawn(async move {
      let result = library::load(&path).and_then(|mut library| {
        let edits = if let Some(project) = project.as_ref().filter(|p| p.portable()) {
          let book = cut::Book::load(project, &mut library).map_err(std::io::Error::other)?;
          drafts::Drafts::from_book(book)
        } else {
          drafts::Drafts::load(&path, project.is_some())
        };
        let search_index = library.clips.iter().map(search_text).collect();
        let flags = flags::Store::load(&path, &library.clips);
        let notes = if project.as_ref().is_some_and(|p| p.portable()) {
          notes::Notes::load_with_history(&path, &library.clips, &edits.book)
        } else {
          notes::Notes::load(&path, &library.clips)
        };
        Ok((library, search_index, flags, edits, notes))
      });
      let clips = result
        .as_ref()
        .map_or(&[][..], |(library, ..)| library.clips.as_slice());
      let files = library::SourceFiles::scan(sources.as_deref(), clips);
      let assets = library::inputs::scan(&path, sources.as_deref());
      (result, files, assets)
    });
    cx.spawn(async move |view, cx| {
      let (result, files, assets) = work.await;
      let _ = view.update(cx, |view, cx| {
        if view.load_generation != generation {
          return;
        }
        view.loading = false;
        view.assets.clear_preview(cx);
        view.assets = assets::Pool::new(assets);
        view.asset_search.update(cx, |input, cx| input.clear(cx));
        view.thumbnails.clear(cx);
        view.waveforms.clear();
        match result {
          Ok((library, search_index, flags, edits, notes)) => {
            let retain = view
              .restore
              .as_ref()
              .map(|(id, _)| id.clone())
              .or_else(|| view.current().map(|clip| clip.segment_id.clone()));
            view.library = library;
            view.flags = flags;
            edits.book.register_tracks(&mut view.agent_tracks);
            view.drafts = edits;
            view.library_uses = view.clip_uses();
            view.replace_files(files, cx);
            view.notes = notes;
            view.notes.open = note_panel;
            view.search_index = search_index;
            view.selected = retain.and_then(|id| {
              view
                .library
                .clips
                .iter()
                .position(|clip| clip.segment_id == id)
            });
            view.point_index = None;
            view.filter(cx, true);
            if let Err(error) = view.open_start_page(cx) {
              view.drafts.error = Some(error);
            }
          }
          Err(error) => {
            eprintln!("Could not load the library or its sequence documents. {error}");
            view.load_error = Some(format!("Could not load clips: {error}"));
            view.search_index.clear();
            view.flags = flags::Store::default();
            view.library = Library {
              clips: Vec::new(),
              errors: Vec::new(),
            };
            view.library_uses = Default::default();
            view.replace_files(files, cx);
            view.filter(cx, true);
          }
        }
        if view.project.is_none() && view.library.clips.is_empty() && view.files.count() > 0 {
          // A fresh card can be reviewed before any ranges have been authored.
          let _ = view.open_files(None, cx);
        }
      });
    })
    .detach();
  }

  fn filters_active(&self, cx: &App) -> bool {
    self.flag_filter != flags::Filter::Any
      || self.usage != Usage::All
      || self.score.is_some()
      || !self.search.read(cx).query().is_empty()
  }

  fn reset_library_filters(&mut self, cx: &mut Context<Self>) {
    self.search.update(cx, |search, cx| search.clear(cx));
    self.usage = Usage::All;
    self.score = None;
    self.flag_filter = flags::Filter::Any;
  }

  fn clear_filters_button(&self, id: &'static str, cx: &Context<Self>) -> Stateful<Div> {
    icon_button(
      id,
      Icon::ClearFilters,
      true,
      "Clear search and all clip filters",
    )
    .on_click(cx.listener(|v, _, window, cx| {
      v.focus_player(window, cx);
      v.reset_library_filters(cx);
      v.filter(cx, false);
    }))
  }

  fn matches_library_filters(&self, index: usize, clip: &Clip, terms: &[&str]) -> bool {
    self.files.includes_clip(clip)
      && self.usage.matches(self.library_uses.used(clip))
      && self.score.is_none_or(|score| {
        clip
          .reviewed_quality()
          .is_some_and(|quality| quality.score == score)
      })
      && terms
        .iter()
        .all(|term| self.search_index[index].contains(term))
  }

  fn filter(&mut self, cx: &mut Context<Self>, reload_media: bool) {
    self.filter_near(cx, reload_media, None);
  }

  fn filter_near(&mut self, cx: &mut Context<Self>, reload_media: bool, near: Option<usize>) {
    if self.preview.is_some() || self.files.active() {
      return;
    }
    self.clear_skim(cx);
    let query = self.search.read(cx).query().trim().to_lowercase();
    let terms: Vec<_> = query.split_whitespace().collect();
    let mut counts = flags::Counts::default();
    let visible: Vec<_> = self
      .library
      .clips
      .iter()
      .enumerate()
      .filter_map(|(index, clip)| {
        if !self.matches_library_filters(index, clip, &terms) {
          return None;
        }
        counts.include(&self.flags, index);
        self
          .flag_filter
          .matches(&self.flags, index)
          .then_some(index)
      })
      .collect();
    self.flag_counts = counts;
    let changed = visible != self.visible;
    if near.is_none() || changed {
      self.visible = visible;
      self.tape.rebuild(&self.library.clips, &self.visible);
    }
    let previous = self.selected;
    self.selected = near
      .filter(|value| self.visible.binary_search(value).is_ok())
      .or_else(|| previous.filter(|value| self.visible.binary_search(value).is_ok()))
      .or_else(|| near.and_then(|anchor| flags::nearest(&self.visible, anchor)))
      .or_else(|| self.visible.first().copied());
    if self.selected != previous {
      self.restore = None;
    }
    if self.visible.is_empty() && self.filters_active(cx) {
      self.panels.show_pool();
    }
    if reload_media || self.selected != previous {
      self.point_index = None;
      self.load_media(cx);
    } else if changed
      && self.monitor_position().is_some()
      && let Some(row) = self.current_row()
    {
      self.seek_row(row, self.snapshot.source_ms, self.snapshot.rate, cx);
    }
    if let Some(position) = self.current_row() {
      self
        .scroll
        .scroll_to_item(position, ScrollStrategy::Nearest);
    }
    cx.notify();
  }

  fn choose_dir(&self, kind: Directory, cx: &mut Context<Self>) {
    let pick = cx.prompt_for_paths(PathPromptOptions {
      files: false,
      directories: true,
      multiple: false,
      prompt: Some(
        match kind {
          Directory::Clips => "Choose clip JSON folder",
          Directory::Source => "Choose source video folder",
        }
        .into(),
      ),
    });
    cx.spawn(async move |view, cx| {
      let result = pick.await;
      let _ = view.update(cx, |view, cx| match result {
        Ok(Ok(Some(paths))) => {
          if let Some(path) = paths.into_iter().next() {
            if view.files.saving() || view.notes.composing() || view.notes.saving() {
              return;
            }
            view.end_pick_preview(cx);
            if view.preview.is_some() {
              return;
            }
            view.status = None;
            view.close_files(cx);
            match kind {
              Directory::Clips => view.open_clip_folder(path, cx),
              Directory::Source => {
                view.reset_source_folder(cx);
                view.source_dir = Some(path);
                view.reload(cx);
              }
            }
          }
        }
        Ok(Err(error)) => {
          view.status = Some(format!("Could not open the folder picker: {error}"));
          cx.notify();
        }
        _ => {}
      });
    })
    .detach();
  }

  fn select(&mut self, index: usize, cx: &mut Context<Self>) {
    if self.skim.tape_target().is_some() {
      self.clear_skim(cx);
    }
    if self.selected != Some(index) {
      self.restore = None;
      if self.preview.is_none()
        && self.monitor_position().is_some()
        && self.use_monitor()
        && let Some(row) = self.visible.iter().position(|&key| key == index)
      {
        // Library framing already owns the viewer. Going through the
        // native player here would drop the prepared picture and seek twice.
        self.inspector_scroll = gpui::ScrollHandle::new();
        self.status = None;
        self.seek_tape(self.tape.timing().join_ms(row), 0., cx);
        return;
      }
      let origin = self.selected.replace(index);
      self.point_index = None;
      self.status = None;
      self.load_media_from(origin, cx);
    } else if self.tape.enabled {
      self.tape.resume_follow();
      cx.notify();
    }
  }

  fn move_selection(&mut self, direction: isize, cx: &mut Context<Self>) {
    let Some(position) = self.current_row() else {
      return;
    };
    let Some(target) = position.checked_add_signed(direction) else {
      return;
    };
    if let Some(&index) = self.visible.get(target) {
      if self.preview.is_some() {
        if self.monitor_position().is_some() {
          let rate = self.transport_rate();
          let entry = |row| {
            self
              .monitor_view()
              .clip_entry(self.tape.timing(), row, rate < 0.)
          };
          let prediction = target
            .checked_add_signed(direction)
            .filter(|&next| rate == 0. && next < self.visible.len())
            .map(entry);
          self.seek_with_prediction(entry(target), rate, prediction, cx);
          return;
        }
        let clip = self.playback_clip(index);
        let rate = self.transport_rate();
        let at = if rate < 0. {
          clip.end_ms
        } else {
          clip.start_ms
        };
        self.seek_row(target, at, rate, cx);
        return;
      }
      self.select(index, cx);
      self.scroll.scroll_to_item(target, ScrollStrategy::Nearest);
    }
  }

  fn set_point(&mut self, index: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
    self.tape.cancel();
    self.tape.take_landing();
    self.focus.focus(window, cx);
    self.point_index = index;
    if let Some(index) = index {
      // The clip summary and Markers header precede the marker rows.
      self.inspector_scroll.scroll_to_item(index + 2);
    }
    self.status = None;
    let source_ms = self.current().map(|clip| self.selected_time(clip));
    if let (Some(_), Some(row), Some(ms)) = (self.monitor_position(), self.current_row(), source_ms)
    {
      self.seek_row(row, ms, 0., cx);
      self.point_index = index;
      return;
    }
    if let (Ok(player), Some(source_ms)) = (&mut self.player, source_ms)
      && matches!(self.media, MediaState::Loaded { .. })
    {
      self.scrub = None;
      player.pause();
      player.seek(source_ms);
      self.refresh_player(cx);
    }
    cx.notify();
  }

  fn selected_time(&self, clip: &Clip) -> u64 {
    self
      .point(clip)
      .map_or(clip.start_ms, |point| point.time_ms)
  }

  fn load_media(&mut self, cx: &mut Context<Self>) {
    self.load_media_from(None, cx);
  }

  fn load_media_from(&mut self, origin: Option<usize>, cx: &mut Context<Self>) {
    let prepared = self.selected.and_then(|index| {
      if !self.tape.neighbor_ready()
        || self.restore.is_some()
        || self.point_index.is_some()
        || self.files.active()
      {
        return None;
      }
      let clip = self.playback_clip(index);
      let path = clip.media_path(self.source_dir.as_ref()?).ok()?;
      self
        .tape
        .take_prepared(index, &path, Some(clip.start_ms..clip.end_ms))
    });
    self.reset_monitor(cx);
    self.music.pause();
    self.comparison.clear(cx);
    self.clear_skim(cx);
    self.tape.reset_clip();
    self.inspector_scroll = gpui::ScrollHandle::new();
    self.marks = marks::Marks::default();
    self.status = None;
    self.media_generation += 1;
    let generation = self.media_generation;
    self.snapshot = Snapshot::default();
    self.scrub = None;
    self.media = MediaState::Empty;
    let Ok(player) = &mut self.player else {
      cx.notify();
      return;
    };
    if let Some(mut warm) = prepared {
      let aspect_ratio = warm.asset().aspect_ratio;
      if player.swap(&mut warm, 0., None) {
        self.keep_return_player(origin, warm);
        self.tape.used_neighbor = true;
        self.media = MediaState::Loaded { aspect_ratio };
        self.refresh_player(cx);
        cx.notify();
        return;
      }
    }
    player.unload();
    let Some((path, index)) = self.source_dir.clone().zip(self.selected) else {
      cx.notify();
      return;
    };
    let clip = self.playback_clip(index);
    self.media = MediaState::Loading;
    cx.notify();
    let root = self.clips_dir.clone();
    let task = cx.background_spawn(async move { media::preview(&root, &path, Some(&clip)) });
    cx.spawn(async move |view, cx| {
      let result = task.await;
      let _ = view.update(cx, |view, cx| {
        if view.media_generation != generation {
          return;
        }
        let restore = view.restore.take();
        let landing = view.tape.take_landing();
        let Some(clip) = view.current() else {
          return;
        };
        let at_ms = restore
          .filter(|(id, _)| *id == clip.segment_id && view.point_index.is_none())
          .map_or_else(
            || view.selected_time(clip),
            |(_, ms)| ms.clamp(clip.start_ms, clip.end_ms),
          );
        let at_ms = landing.as_ref().map_or(at_ms, |target| target.source_ms);
        let Ok(player) = &mut view.player else { return };
        view.media = result
          .and_then(|asset| {
            let aspect_ratio = asset.aspect_ratio;
            player.load(asset, at_ms)?;
            if let Some(target) = landing {
              target.apply(player);
            }
            Ok(MediaState::Loaded { aspect_ratio })
          })
          .unwrap_or_else(MediaState::Failed);
        if matches!(view.media, MediaState::Failed(_)) {
          // Keep the requested frame for a later media check.
          view.snapshot.source_ms = at_ms;
        }
        view.refresh_player(cx);
        cx.notify();
      });
    })
    .detach();
  }

  fn refresh_player(&mut self, cx: &mut Context<Self>) {
    if self.poll_monitor(cx) {
      self.resolve_pick(cx);
      return;
    }
    if self.use_monitor()
      && !self.comparison.active()
      && matches!(self.media, MediaState::Loaded { .. })
      && self.selected.is_some()
      && let Ok(player) = &mut self.player
    {
      self.snapshot = player.snapshot();
      let t = self.tape_position();
      self.open_monitor(t, self.snapshot.rate, cx);
      return;
    }
    if matches!(self.media, MediaState::Loaded { .. })
      && let Ok(player) = &mut self.player
    {
      let snapshot = player.snapshot();
      let boundary = player.take_boundary_rate();
      if self.snapshot != snapshot {
        self.snapshot = snapshot;
        cx.notify();
      }
      if self.comparison.playing() {
        self.advance_trial(boundary, cx);
      } else if self.preview_finished(boundary) {
        self.end_pick_preview(cx);
      } else {
        self.follow_tape(boundary, cx);
      }
    }
    self.sync_music(cx);
  }

  fn toggle_playback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.clear_skim(cx);
    if self.comparison.playing() {
      self.stop_trial(cx);
      return;
    }
    if self.comparison.active() {
      self.play_cut(tape::CutCommand::Current, window, cx);
      return;
    }
    if self.monitor_transport(transport::Transport::Toggle, cx) {
      self.focus_player(window, cx);
      return;
    }
    if self.stop_handoff(cx) || !self.snapshot.ready || self.scrub.is_some() || self.tape.dragging()
    {
      return;
    }
    self.focus_player(window, cx);
    if !self.snapshot.playing {
      self.tape.resume_follow();
      if self.start_at_cut(1., cx) {
        return;
      }
    }
    if let Ok(player) = &mut self.player {
      if self.snapshot.playing {
        player.pause();
      } else {
        player.play();
      }
      self.refresh_player(cx);
    }
  }

  fn toggle_mute(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.snapshot.ready || self.assets.open() {
      self.focus.focus(window, cx);
      self.muted = !self.muted;
      self.assets.set_muted(self.muted);
      self.sync_music(cx);
      cx.notify();
    }
  }

  fn start_scrub(
    &mut self,
    span: timeline::Span,
    bounds: Bounds<Pixels>,
    x: Pixels,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if !self.snapshot.ready || self.scrub.is_some() {
      return;
    }
    let Some(source_ms) = span.scrub_time(bounds, x) else {
      return;
    };
    self.begin_scrub(
      Scrub {
        span,
        source_ms,
        mark: None,
        resume_rate: if self.snapshot.audition.is_some() {
          0.
        } else {
          self.snapshot.rate
        },
      },
      window,
      cx,
    );
  }

  fn begin_scrub(&mut self, scrub: Scrub, window: &mut Window, cx: &mut Context<Self>) {
    self.clear_skim(cx);
    self.tape.cancel();
    self.focus.focus(window, cx);
    let source_ms = scrub.source_ms;
    self.scrub = Some(scrub);
    self.point_index = None;
    self.status = None;
    if let (Some(_), Some(row)) = (self.monitor_position(), self.current_row()) {
      self.seek_row(row, source_ms, 0., cx);
      return;
    }
    let Ok(player) = &mut self.player else { return };
    player.pause();
    player.seek(source_ms);
    self.refresh_player(cx);
    cx.notify();
  }

  fn drag_scrub(&mut self, bounds: Bounds<Pixels>, x: Pixels, cx: &mut Context<Self>) {
    if let Some(scrub) = &self.scrub
      && scrub.mark.is_none()
      && let Some(source_ms) = scrub.span.scrub_time(bounds, x)
    {
      self.scrub_to(source_ms, cx);
    }
  }

  fn scrub_to(&mut self, source_ms: u64, cx: &mut Context<Self>) {
    if let Some(scrub) = &mut self.scrub
      && scrub.source_ms != source_ms
    {
      scrub.source_ms = source_ms;
      if self.monitor_position().is_some()
        && let Some(row) = self.current_row()
      {
        self.seek_row(row, source_ms, 0., cx)
      } else if let Ok(player) = &mut self.player {
        player.seek(source_ms)
      }
      cx.notify();
    }
  }

  fn end_scrub(&mut self, bounds: Bounds<Pixels>, x: Pixels, cx: &mut Context<Self>) {
    if self.dragged_mark().is_some() {
      return;
    }
    self.drag_scrub(bounds, x, cx);
    let Some(scrub) = self.scrub.take() else {
      return;
    };
    if let Some(t) = self.monitor_position() {
      if scrub.resume_rate != 0. {
        self.open_monitor(t, scrub.resume_rate, cx)
      }
      return;
    }
    if ((scrub.resume_rate > 0. && scrub.source_ms < self.snapshot.end_ms)
      || (scrub.resume_rate < 0. && scrub.source_ms > self.snapshot.start_ms))
      && let Ok(player) = &mut self.player
    {
      player.shuttle(scrub.resume_rate);
    }
    self.refresh_player(cx);
    cx.notify();
  }

  fn copy_reference(&mut self, cx: &mut Context<Self>) {
    let selection = self.selection();
    let reference = if let Some((file, range)) = self.file_reference() {
      format!(
        "{} {}–{}",
        file,
        format_time(range.start),
        format_time(range.end)
      )
    } else {
      let Some(clip) = self.current() else { return };
      let interval = selection.clone().unwrap_or(clip.start_ms..clip.end_ms);
      let mut reference = format!(
        "{} {}–{} [clip: {}]",
        clip.source_file,
        format_time(interval.start),
        format_time(interval.end),
        clip.segment_id
      );
      if let Some(point) = self
        .point(clip)
        .filter(|point| interval.contains(&point.time_ms))
      {
        reference.push_str(&format!(
          "\nAt {}: {}",
          format_time(point.time_ms),
          point.description
        ));
      }
      reference
    };
    cx.write_to_clipboard(ClipboardItem::new_string(reference));
    self.status = Some(
      if selection.is_some() {
        "Range copied."
      } else {
        "Reference copied."
      }
      .into(),
    );
    cx.notify();
  }

  fn clip_errors(&self) -> Div {
    div()
      .flex()
      .flex_none()
      .flex_col()
      .gap_1()
      .text_xs()
      .text_color(rgb(0xf2ba8d))
      .child("Unreadable clip files")
      .children(
        self
          .library
          .errors
          .iter()
          .map(|error| format!("{}: {}", error.file, error.message)),
      )
  }

  fn empty_detail(&self, pool_visible: bool, cx: &mut Context<Self>) -> Div {
    let other_matches = self.flag_counts.count(flags::Filter::Any);
    let message = if self.loading {
      "Loading clips…".into()
    } else if let Some(error) = &self.load_error {
      error.clone()
    } else if self.library.clips.is_empty() {
      "No clip JSON files loaded.".into()
    } else {
      "No clips match these filters.".into()
    };
    div()
      .flex()
      .flex_col()
      .gap_3()
      .p_6()
      .items_start()
      .text_color(rgb(MUTED))
      .child(message)
      .when(
        !self.loading && !self.library.clips.is_empty() && self.filters_active(cx),
        |this| {
          this
            .when(
              self.flag_filter != flags::Filter::Any && other_matches > 0,
              |this| {
                let flag = self.flag_filter.label();
                let matches = if other_matches == 1 {
                  "1 clip matches".into()
                } else {
                  format!("{other_matches} clips match")
                };
                this.child(
                  div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                      icon_button(
                        "show-all-flags",
                        Icon::Reset,
                        false,
                        format!("Clear only the {flag} filter"),
                      )
                      .on_click(
                        cx.listener(|v, _, w, cx| v.set_flag_filter(flags::Filter::Any, w, cx)),
                      ),
                    )
                    .child(format!("{matches} without the {flag} filter.")),
                )
              },
            )
            .when(!pool_visible, |this| {
              this.child(self.clear_filters_button("reset-empty-filters", cx))
            })
        },
      )
      .when(!self.loading && self.library.clips.is_empty(), |this| {
        this.child(
          button("open-empty", "Choose clip folder", false)
            .on_click(cx.listener(|view, _, _, cx| view.choose_dir(Directory::Clips, cx))),
        )
      })
      .when(!self.library.errors.is_empty(), |this| {
        this.child(self.clip_errors())
      })
  }
}

fn folder_name(path: &std::path::Path) -> String {
  path
    .file_name()
    .unwrap_or(path.as_os_str())
    .to_string_lossy()
    .into_owned()
}

fn search_text(clip: &Clip) -> String {
  let mut search = format!(
    "{} {} {} {} {}",
    clip.source_file,
    clip.segment_id,
    clip.source_collection,
    clip.description,
    clip.reviewed_quality().map_or("", |q| &q.reason)
  );
  // A relink can change the displayed filename. Searches from either
  // the original metadata or the current recording should still match.
  if clip.recording_name() != clip.source_file {
    search.push(' ');
    search.push_str(clip.recording_name());
  }
  if let Some(note) = &clip.editorial_note {
    search.push(' ');
    search.push_str(note);
  }
  for point in &clip.time_points {
    search.push(' ');
    search.push_str(&point.description);
  }
  search.to_lowercase()
}

fn still_image(image: std::sync::Arc<gpui::RenderImage>) -> Div {
  div()
    .absolute()
    .inset_0()
    .bg(rgb(0x050607))
    .overflow_hidden()
    .child(fitted_frame(image))
}

// Let the parent tile set the layout. A GPUI image's intrinsic aspect
// ratio can otherwise make a portrait frame taller than its clipped cell
// before object-fit runs. This also matches the paused viewer exactly.
fn fitted_frame(image: std::sync::Arc<gpui::RenderImage>) -> impl IntoElement {
  canvas(
    |_, _, _| {},
    move |bounds, (), window, _| {
      let fit = gpui::ObjectFit::Contain.get_bounds(bounds, image.size(0));
      let _ = window.paint_image(bounds, fit, Default::default(), image, 0, false);
    },
  )
  .size_full()
}

fn player_message(text: impl Into<SharedString>) -> Div {
  div()
    .size_full()
    .p_5()
    .flex()
    .items_center()
    .justify_center()
    .text_sm()
    .text_color(rgb(MUTED))
    .child(text.into())
}

fn button(
  id: impl Into<gpui::ElementId>,
  label: impl Into<SharedString>,
  active: bool,
) -> Stateful<Div> {
  button_base(id, label)
    .bg(rgb(if active { SELECTED } else { RAISED }))
    .hover(|style| style.bg(rgb(if active { 0x2d5053 } else { 0x353b43 })))
    .text_color(rgb(if active { ACCENT } else { TEXT }))
}

fn tab_button(
  id: impl Into<gpui::ElementId>,
  label: impl Into<SharedString>,
  active: bool,
) -> Stateful<Div> {
  button_base(id, label)
    .rounded_none()
    .border_b_2()
    .border_color(if active {
      rgb(ACCENT).into()
    } else {
      gpui::transparent_black()
    })
    .text_color(rgb(if active { TEXT } else { MUTED }))
    .when(active, |item| item.bg(rgb(RAISED)))
    .hover(|item| item.bg(rgb(BORDER)).text_color(rgb(TEXT)))
}

fn button_base(id: impl Into<gpui::ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
  div()
    .id(id)
    .cursor_pointer()
    .flex()
    .items_center()
    .justify_center()
    .h(px(27.))
    .px_2()
    .rounded(px(3.))
    .min_w(px(0.))
    .text_size(px(12.))
    .child(div().min_w(px(0.)).truncate().child(label.into()))
}

fn hint(
  text: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static {
  let text = text.into();
  move |_, cx| cx.new(|_| Tip(text.clone())).into()
}

struct Tip(SharedString);

impl Render for Tip {
  fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
    div()
      .max_w(px(340.))
      .overflow_hidden()
      .px_2()
      .py_1()
      .bg(rgb(RAISED))
      .border_1()
      .border_color(rgb(BORDER))
      .rounded(px(3.))
      .text_xs()
      .text_color(rgb(TEXT))
      .child(self.0.clone())
  }
}

fn section_header(label: &'static str) -> Div {
  section_header_row().child(
    div()
      .flex_none()
      .font_weight(gpui::FontWeight::SEMIBOLD)
      .child(label),
  )
}

fn section_header_row() -> Div {
  div()
    .h(px(36.))
    .flex_none()
    .flex()
    .items_center()
    .justify_between()
    .gap_3()
    .bg(rgb(RAISED))
    .border_b_1()
    .border_color(rgb(BASE))
    .px_3()
}

// Cameras often put the take number just before the file extension.
// Keep the suffix legible when neighboring clips share a long prefix.
fn recording_stem(file: &str) -> &str {
  std::path::Path::new(file)
    .file_stem()
    .and_then(|s| s.to_str())
    .unwrap_or(file)
}

impl Review {
  fn source_proxy(&self) -> bool {
    self.preview.is_none() && self.player.as_ref().is_ok_and(|p| p.using_proxy())
  }
}

fn proxy_label() -> Div {
  div()
    .flex_none()
    .px_1()
    .text_size(px(10.))
    .text_color(rgb(GOLD))
    .child("Proxy")
}

fn source_label(file: &str) -> Div {
  div()
    .min_w(px(0.))
    .truncate()
    .text_ellipsis_start()
    .child(file.to_owned())
}

fn timecode(value: String) -> Div {
  div()
    .font_family("Menlo")
    .text_size(px(12.))
    .flex_none()
    .child(value)
}
