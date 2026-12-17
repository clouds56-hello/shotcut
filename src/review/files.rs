//! Full recordings have a separate selection and search. They use the same
//! native viewer as clips and never enter the clip or sequence ID space.
mod agent;
mod create;
mod file_tape;
mod form;
mod inspector;
mod markers;
mod navigation;
mod origin;
mod pins;
use origin::Origin;
mod pool;
pub(super) use pool::duration_label;
mod resume;
mod review;
pub(super) use resume::FileWorkspace;
use review::ReviewScope;
mod columns;
pub(super) mod order;
mod shots;
pub(super) use inspector::Inspector;
mod strip;
mod usage;
mod view;
pub(super) use view::{byte_label, count_label, size_label};

use super::*;
use crate::library::{FileMarker, SourceFile, SourceFiles};
use std::{cell::Cell, collections::HashMap, ops::Range};

struct Selection {
  marks: marks::Marks,
  range: Range<u64>,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Mode {
  #[default]
  List,
  Grid,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Scope {
  #[default]
  All,
  Clipped,
  Unclipped,
  Marked,
}

#[derive(Default)]
struct SourceView {
  viewport: viewport::Viewport,
  zoom_memory: viewport::ZoomMemory,
  detached_at: Option<u64>,
  origin: Option<Origin>,
  selected_marker: Option<FileMarker>,
}

struct Bookmark {
  file: String,
  at: u64,
  view: SourceView,
}

#[derive(Default)]
pub(super) struct Browser {
  pub(super) mode: Mode,
  pub(super) grid_columns: grid::Columns,
  layout: Cell<Option<pool::Layout>>,
  scroll_request: Cell<Option<pool::ScrollRequest>>,
  rows_generation: u64,
  sources: SourceFiles,
  visible: Vec<usize>,
  row_by_file: HashMap<usize, usize>,
  pub(super) sort: order::Sort,
  pub(super) sort_open: bool,
  sort_button: std::rc::Rc<Cell<Option<Bounds<Pixels>>>>,
  headers: order::Headers,
  tape: file_tape::FileTape,
  pub(super) visible_clip_count: usize,
  review: Option<review::FileReview>,
  selected: Option<usize>,
  selections: HashMap<String, Selection>,
  creation: Option<create::Creation>,
  forms: HashMap<String, form::Form>,
  saved: Option<Box<preview::ReturnPoint>>,
  bookmark: Option<Bookmark>,
  pub(super) scope: Scope,
  pub(super) usage: Usage,
  pub(super) counts: usage::Counts,
  uses: usage::FileUses,
  show_layers: bool,
  layer_scroll: UniformListScrollHandle,
  pub(super) pool_usage_id: Option<String>,
  scroll: UniformListScrollHandle,
  segments: UniformListScrollHandle,
  pub(super) inspector: Inspector,
  pub(super) hide_markers: bool,
  usage_id: Option<String>,
  shot_scroll: UniformListScrollHandle,
  shot_focus: Cell<Option<usize>>,
  marker_scroll: UniformListScrollHandle,
  marker_focus: Cell<Option<usize>>,
  marker_rows: std::cell::OnceCell<PoolRows>,
  focus: Cell<Option<usize>>,
  dimensions: Option<[u32; 2]>,
  view: SourceView,
}

impl Browser {
  pub(super) fn active(&self) -> bool {
    self.saved.is_some()
  }
  pub(super) fn saved_review(&self) -> Option<&preview::ReturnPoint> {
    self.saved.as_deref()
  }
  pub(super) fn saved_review_mut(&mut self) -> Option<&mut preview::ReturnPoint> {
    self.saved.as_deref_mut()
  }
  pub(super) fn visible_count(&self) -> usize {
    self.visible.len()
  }
  pub(super) fn marked_count(&self) -> usize {
    self.selections.len()
  }

  fn marked_range(&self, file: &SourceFile) -> Option<&Range<u64>> {
    self.selections.get(&file.name).map(|s| &s.range)
  }

  // Only the Marked tab narrows the thumbnail to the retained action.
  // The player still loads the complete file, including both handles.
  fn preview_range(&self, file: &SourceFile) -> Option<&Range<u64>> {
    if self.scope == Scope::Marked {
      self.marked_range(file)
    } else {
      None
    }
  }

  fn clipped_count(&self) -> usize {
    self.count() - self.unclipped_count()
  }
  fn unclipped_count(&self) -> usize {
    self.sources.unclipped_count
  }
  pub(super) fn count(&self) -> usize {
    self.sources.items.len()
  }
  pub(super) fn selected_index(&self) -> Option<usize> {
    self.selected
  }
  pub(super) fn selected(&self) -> Option<&SourceFile> {
    self.selected.and_then(|i| self.sources.items.get(i))
  }
  pub(super) fn row(&self) -> Option<usize> {
    self.row_by_file.get(&self.selected?).copied()
  }
  pub(super) fn adjacent_visible_file(&self, previous: bool) -> Option<usize> {
    let row = self
      .row()?
      .checked_add_signed(if previous { -1 } else { 1 })?;
    self.visible.get(row).copied()
  }
  pub(super) fn recording(&self, index: usize) -> Option<&SourceFile> {
    self.sources.items.get(index)
  }

  pub(super) fn find(&self, name: &str) -> Option<usize> {
    self.sources.find(name)
  }
  pub(super) fn path(&self, i: usize) -> Option<&std::path::Path> {
    self.sources.items.get(i)?.path.as_deref()
  }

  pub(super) fn scroll_offset(&self) -> Pixels {
    self.scroll.0.borrow().base_handle.offset().y
  }

  pub(super) fn current_marks(&self) -> marks::Marks {
    self
      .selected()
      .and_then(|f| self.selections.get(&f.name))
      .map(|s| s.marks)
      .unwrap_or_default()
  }
  // Return whether membership of the Marked tab changed.
  pub(super) fn set_marks(&mut self, marks: marks::Marks, bounds: Range<u64>) -> bool {
    let Some(file) = self.selected() else {
      return false;
    };
    let name = file.name.clone();
    if let Some(range) = marks.range(bounds) {
      self
        .selections
        .insert(name, Selection { marks, range })
        .is_none()
    } else {
      self.selections.remove(&name).is_some()
    }
  }
}

impl Review {
  pub(super) fn replace_files(&mut self, sources: SourceFiles, cx: &mut Context<Self>) {
    let previous = &self.files.sources;
    let unchanged = |name: &str| {
      previous
        .find(name)
        .zip(sources.find(name))
        .is_some_and(|(a, b)| previous.items[a].unchanged(&sources.items[b]))
    };
    self.files.bookmark.take_if(|b| !unchanged(&b.file));
    // Reloading metadata can reorder clip indices or a clip's time points.
    if let Some(bookmark) = &mut self.files.bookmark {
      bookmark.view.selected_marker = None;
    }
    self.files.forms.retain(|name, _| unchanged(name));
    self
      .files
      .creation
      .take_if(|job| !unchanged(&job.source_file));
    self.files.selections.retain(|name, _| unchanged(name));
    self.waveforms.clear_files();
    self.files.clear_index();
    self.files.visible.clear();
    self.files.sources = sources;
    self.files.reset_marker_search();
    self.studio.invalidate_pool_sources();
    self
      .files
      .index_usage(&self.library.clips, &self.library_uses);
    self.files.selected = None;
    self.files.scroll = UniformListScrollHandle::new();
    self.files.layout.set(None);
    self.files.scroll_request.set(None);
    self.filter_files(cx);
  }

  // Refresh just the source folder. This must leave parked drafts, clip
  // decisions and the current decoder alone when the file is unchanged.
  pub(super) fn refresh_files(&mut self, cx: &mut Context<Self>) {
    if self.loading || self.files.saving() || !self.files.active() || self.scrub.is_some() {
      return;
    }
    let scan = self.files.sources.rescan(self.source_dir.clone());
    self.refresh_assets(cx);
    let generation = self.load_generation;
    self.loading = true;
    cx.notify();
    let work = cx.background_spawn(async move { scan() });
    cx.spawn(async move |view, cx| {
      let files = work.await;
      let _ = view.update(cx, |v, cx| {
        if v.load_generation != generation {
          return;
        }
        v.loading = false;
        let current = v.files.selected().and_then(|file| {
          let i = files.find(&file.name)?;
          Some((i, file.unchanged(&files.items[i])))
        });
        let t = v.file_time();
        v.thumbnails.clear(cx);
        v.replace_files(files, cx);
        if !v.files.active() {
          return;
        }
        if let Some((i, unchanged)) = current {
          if unchanged && v.snapshot.ready {
            v.files.selected = Some(i);
            v.files.sync_selected_uses();
            v.files.reveal();
          } else {
            v.load_file(Some((i, Some(t))), SourceView::default(), cx);
          }
        } else {
          let next = v.files.visible.first().map(|&i| (i, None));
          v.load_file(next, SourceView::default(), cx);
        }
      });
    })
    .detach();
  }

  pub(super) fn filter_files(&mut self, cx: &mut Context<Self>) {
    self.files.rows_generation += 1;
    if self.files.active() {
      self.clear_skim(cx)
    }
    let query = self.file_search.read(cx).query().trim().to_lowercase();
    let previous = std::mem::take(&mut self.files.visible);
    self.files.filter(&query, &self.thumbnails);
    if self.files.visible != previous || self.files.needs_file_index() {
      self.rebuild_file_index(cx);
    }
    self.files.reveal();
    cx.notify();
  }

  pub(super) fn reset_source_folder(&mut self, cx: &mut Context<Self>) {
    self.restore_before_file_review(cx);
    self.files = Browser::default();
    self.file_search.update(cx, |s, cx| s.clear(cx));
  }

  fn reset_file_filters(&mut self, cx: &mut Context<Self>) {
    self.files.scope = Scope::All;
    self.files.usage = Usage::All;
    self.clear_file_query(cx);
  }

  fn clear_file_query(&mut self, cx: &mut Context<Self>) {
    self.file_search.update(cx, |s, cx| s.clear(cx));
    self.filter_files(cx);
  }

  pub(super) fn file_time(&self) -> u64 {
    self
      .scrub
      .as_ref()
      .map_or(self.snapshot.source_ms, |s| s.source_ms)
  }

  pub(super) fn open_files(
    &mut self,
    target: Option<(usize, Option<u64>)>,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.open_files_at(target, SourceView::default(), cx)
  }

  fn open_files_at(
    &mut self,
    target: Option<(usize, Option<u64>)>,
    mut view: SourceView,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.can_navigate_project()?;
    self.project_tabs.close();
    if self.files.active() && target.is_none() {
      return Ok(());
    }
    if !self.files.active() {
      self.refresh_library_uses(cx);
    }
    // An explicit open starts a fresh view. Only the Files tab resumes
    // the previous camera file, playhead and magnified source ruler.
    let bookmark = self.files.bookmark.take();
    let choice = target
      .or_else(|| {
        let saved = bookmark?;
        let i = self.files.find(&saved.file)?;
        if !self.files.visible.contains(&i) {
          return None;
        }
        view = saved.view;
        view.check_clip(&self.files.sources.items[i], &self.library.clips);
        Some((i, Some(saved.at)))
      })
      .or_else(|| {
        let (i, origin) = self.matched_file().ok()?;
        self
          .files
          .visible
          .contains(&i)
          .then_some((i, Some(origin.source_ms)))
      })
      .or_else(|| self.files.visible.first().map(|&i| (i, None)));
    if !self.files.active() {
      let saved = self.take_review_for_file(cx);
      self.files.saved = Some(Box::new(saved));
      self.rebuild_file_index(cx);
      self.notes.open = false;
      self.panels.show_pool();
      self.restore = None;
      self.point_index = None;
      self.marks = Default::default();
    }
    if let Some((index, _)) = choice
      && !self.files.visible.contains(&index)
    {
      self.reset_file_filters(cx);
    }
    self.load_file(choice, view, cx);
    Ok(())
  }

  pub(super) fn take_file_return(
    &mut self,
    cx: &mut Context<Self>,
  ) -> Option<preview::ReturnPoint> {
    let saved = self.files.saved.take()?;
    self.files.clear_index();
    self.files.sort_open = false;
    self.tape.reset_clip();
    self.clear_skim(cx);
    if let Some(file) = self.files.selected() {
      self.files.bookmark = Some(Bookmark {
        file: file.name.clone(),
        at: self
          .active_play_around()
          .map_or_else(|| self.file_time(), |p| p.anchor_ms),
        view: std::mem::take(&mut self.files.view),
      });
    }
    self.files.selected = None;
    self.files.usage_id = None;
    self.files.dimensions = None;
    self.status = None;
    self.media_generation += 1;
    if let Ok(player) = &mut self.player {
      player.unload()
    }
    self.snapshot = Default::default();
    self.media = MediaState::Empty;
    self.scrub = None;
    Some(*saved)
  }

  pub(super) fn close_files(&mut self, cx: &mut Context<Self>) {
    if let Some(saved) = self.take_file_return(cx) {
      self.restore_review(saved, cx);
    }
  }

  fn select_file(&mut self, index: Option<usize>, view: SourceView) {
    self.files.selected = index;
    self.files.shot_scroll = UniformListScrollHandle::new();
    self.files.layer_scroll = UniformListScrollHandle::new();
    self.files.shot_focus.set(None);
    self.files.reset_marker_search();
    self.files.marker_scroll = UniformListScrollHandle::new();
    self.files.view = view;
    self.files.sync_selected_uses();
    self.files.dimensions = None;
    self.files.segments = UniformListScrollHandle::new();
    self.files.focus.set(None);
    self.files.reveal();
    self.scrub = None;
    self.status = None;
  }

  fn load_file(
    &mut self,
    target: Option<(usize, Option<u64>)>,
    view: SourceView,
    cx: &mut Context<Self>,
  ) {
    let origin = self.files.selected;
    let prepared = target.and_then(|(index, _)| {
      self
        .tape
        .take_prepared(index, self.files.path(index)?, None)
    });
    self.clear_skim(cx);
    self.tape.reset_clip();
    self.reset_monitor(cx);
    self.media_generation += 1;
    let generation = self.media_generation;
    self.media = MediaState::Empty;
    self.snapshot = Snapshot::default();
    self.select_file(target.map(|(i, _)| i), view);
    cx.notify();
    let Ok(player) = &mut self.player else { return };
    let Some(file) = self.files.selected() else {
      player.unload();
      return;
    };
    let requested = target
      .and_then(|(_, t)| t)
      .or_else(|| self.files.preview_range(file).map(|range| range.start));
    let Some(path) = file.path.clone() else {
      player.unload();
      self.media = MediaState::Failed("Source file offline".into());
      return;
    };
    if let Some(mut warm) = prepared {
      let asset = warm.asset().clone();
      let at = requested
        .unwrap_or(asset.start_ms)
        .clamp(asset.start_ms, asset.end_ms);
      player.set_muted(self.offscreen || self.muted);
      if player.swap(&mut warm, 0., None) {
        self.tape.used_neighbor = true;
        self.files.dimensions = Some(asset.dimensions);
        self.thumbnails.remember_file(&path, &asset);
        self.files.view.prepare(asset.start_ms..asset.end_ms);
        self.media = MediaState::Loaded {
          aspect_ratio: asset.aspect_ratio,
        };
        if at != asset.start_ms {
          player.seek(at);
        }
        self.keep_return_player(origin, warm);
        self.refresh_player(cx);
        cx.notify();
        return;
      }
    }
    player.unload();
    self.media = MediaState::Loading;
    let root = self.clips_dir.clone();
    let task = cx.background_spawn(async move { media::preview(&root, &path, None) });
    cx.spawn(async move |view, cx| {
      let result = task.await;
      let _ = view.update(cx, |view, cx| {
        if view.media_generation != generation || !view.files.active() {
          return;
        }
        let landing = view.tape.take_landing();
        let Ok(player) = &mut view.player else { return };
        view.media = result
          .and_then(|asset| {
            let aspect_ratio = asset.aspect_ratio;
            view.files.dimensions = Some(asset.dimensions);
            if let Some(path) = view.files.selected().and_then(|f| f.path.as_deref()) {
              view.thumbnails.remember_file(path, &asset);
            }
            let at = requested
              .unwrap_or(asset.start_ms)
              .clamp(asset.start_ms, asset.end_ms);
            player.set_muted(view.offscreen || view.muted);
            view.files.view.prepare(asset.start_ms..asset.end_ms);
            player.load(asset, at)?;
            if let Some(landing) = landing {
              landing.apply(player);
            }
            Ok(MediaState::Loaded { aspect_ratio })
          })
          .unwrap_or_else(MediaState::Failed);
        view.refresh_player(cx);
        cx.notify();
      });
    })
    .detach();
  }

  pub(super) fn move_file(&mut self, delta: isize, cx: &mut Context<Self>) {
    if self.files.file_tape_enabled() {
      if let Some(index) = self.files.adjacent_file(delta < 0, true) {
        self.load_file(Some((index, None)), SourceView::default(), cx);
      }
      return;
    }
    let row = self
      .files
      .row()
      .map_or(Some(0), |i| i.checked_add_signed(delta));
    if let Some(&i) = row.and_then(|row| self.files.visible.get(row)) {
      self.load_file(Some((i, None)), SourceView::default(), cx)
    }
  }

  pub(super) fn seek_file(&mut self, ms: u64, cx: &mut Context<Self>) -> Result<(), String> {
    if !self.snapshot.ready || !(self.snapshot.start_ms..=self.snapshot.end_ms).contains(&ms) {
      return Err("Choose a position inside the loaded source file.".into());
    }
    self.clear_skim(cx);
    self.tape.cancel();
    let player = self.player.as_mut().map_err(|e| e.clone())?;
    self.status = None;
    self.files.view.detached_at = None;
    self.files.view.selected_marker = None;
    player.pause();
    player.seek(ms);
    self.refresh_player(cx);
    cx.notify();
    Ok(())
  }

  fn linked_clip(&self, index: usize) -> Result<&Clip, String> {
    if !self
      .files
      .selected()
      .is_some_and(|f| f.clips.contains(&index))
    {
      return Err("The selected file does not contain that clip.".into());
    }
    Ok(&self.library.clips[index])
  }

  fn clip_from_file(&mut self, index: usize, cx: &mut Context<Self>) -> Result<(), String> {
    let clip = self.linked_clip(index)?;
    let t = self.file_time();
    let at = if (clip.start_ms..clip.end_ms).contains(&t) {
      t
    } else {
      clip.start_ms
    };
    self.open_library_clip(index, at, cx)
  }

  pub(super) fn file_reference(&self) -> Option<(&str, Range<u64>)> {
    let file = self.files.selected()?;
    self.snapshot.ready.then(|| {
      (
        file.name.as_str(),
        self.selection().unwrap_or_else(|| self.file_range()),
      )
    })
  }

  fn file_range(&self) -> Range<u64> {
    self.snapshot.start_ms..self.snapshot.end_ms
  }
}
