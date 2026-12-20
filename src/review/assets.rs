//! A private source preview for photos and sound. Preparing media never
//! edits a sequence, seeks its viewer or starts audio output.
mod commands;
mod images;
mod resume;
pub(super) use resume::SavedAssets;
mod view;
use super::*;
use crate::library::inputs::{self, Asset, Kind};
pub(super) use commands::ACTIONS;
use serde_json::{Value, json};
use source_viewer::Pane;
use std::{
  path::Path,
  sync::{Arc, atomic::AtomicBool},
  time::Instant,
};

enum Preview {
  Image(Box<Clip>, Arc<gpui::RenderImage>),
  Audio(music::Analysis),
}

struct Prepared {
  input: Asset,
  preview: Preview,
}

impl Prepared {
  fn read(item: &Asset, root: &Path) -> Result<Self, String> {
    let input = item.pin(root).map_err(|e| e.to_string())?;
    let preview = match input.kind {
      Kind::Image => {
        let clip = input.image_clip(root).map_err(|e| e.to_string())?;
        let media = media::prepare_media(root, &clip)?;
        let frame = media.skim_frame(0).ok_or("Could not read the image.")?;
        Preview::Image(Box::new(clip), Arc::new(gpui::RenderImage::new([frame])))
      }
      Kind::Audio => Preview::Audio(music::Analysis::read(&input.path, &AtomicBool::new(false))?),
    };
    Ok(Self { input, preview })
  }
}

// A hidden window uses the same transport without opening an output device.
#[derive(Default)]
struct Audition {
  player: Option<media::MusicPlayer>,
  started: Option<Instant>,
  position: u64,
  scrubbing: bool,
}

impl Audition {
  fn time(&self, duration: u64) -> u64 {
    let Some(start) = self.started else {
      return self.position;
    };
    self.player.as_ref().map_or_else(
      || {
        self
          .position
          .saturating_add(start.elapsed().as_millis() as u64)
          .min(duration)
      },
      |p| {
        if p.playing() {
          p.position_ms().min(duration)
        } else {
          duration
        }
      },
    )
  }

  fn pause(&mut self, duration: u64) {
    self.position = self.time(duration);
    if let Some(p) = &self.player {
      p.pause();
    }
    self.started = None;
  }

  fn seek(&mut self, ms: u64) {
    self.position = ms;
    if let Some(p) = &self.player {
      p.seek(ms);
    }
    if self.started.is_some() {
      self.started = Some(Instant::now());
    }
  }
}

enum ResultData {
  Index(Vec<Asset>, Vec<String>),
  Selection(Prepared),
  Image(Box<images::PinnedImage>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Layout {
  Dock,
  Browser,
}

#[derive(Default)]
pub(super) struct Pool {
  layout: Option<Layout>,
  pub(super) focus: Pane,
  items: Vec<Asset>,
  rows: PoolRows,
  query: String,
  index_id: String,
  imported: Vec<String>,
  selected: Option<usize>,
  selected_clip_id: Option<String>,
  registering: Option<String>,
  registered_image: Option<images::RegisteredImage>,
  prepared: Option<Prepared>,
  audition: Audition,
  pending: bool,
  error: Option<String>,
  scroll: UniformListScrollHandle,
  duration_ms: u64,
}

impl Pool {
  pub(super) fn new(items: Vec<Asset>) -> Self {
    Self {
      index_id: control::fingerprint(&items),
      rows: PoolRows {
        count: items.len(),
        ..Default::default()
      },
      items,
      duration_ms: 3000,
      ..Self::default()
    }
  }

  pub(super) fn pending(&self) -> bool {
    self.pending
  }

  pub(super) fn open(&self) -> bool {
    self.layout.is_some()
  }

  pub(super) fn docked(&self) -> bool {
    self.layout == Some(Layout::Dock)
  }

  pub(super) fn close_dock(&mut self) {
    if self.docked() {
      self.stop();
      self.layout = None;
    }
  }

  pub(super) fn source_focused(&self) -> bool {
    self.open() && self.focus == Pane::Source
  }

  pub(super) fn filter(&mut self, query: &str) {
    self.query = query.to_owned();
    self.rows = PoolRows::search(self.items.len(), query, |i| {
      let item = &self.items[i];
      [
        item.file_name.as_str(),
        match item.kind {
          Kind::Image => "image",
          Kind::Audio => "audio",
        },
        if item.imported { "imported" } else { "source" },
      ]
    });
    self.scroll = UniformListScrollHandle::new();
    self.reveal_selection();
  }

  fn reveal_selection(&self) {
    if let Some(row) = self.selected.and_then(|i| self.rows.position(i)) {
      self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
    }
  }

  fn lookup(&self, id: &str) -> Result<usize, String> {
    self
      .items
      .iter()
      .position(|item| item.asset_id == id)
      .ok_or_else(|| "Unknown media ID. Refresh Images & Audio.".into())
  }

  fn selected(&self) -> Option<&Asset> {
    self.items.get(self.selected?)
  }

  fn audio(&self) -> Option<&music::Analysis> {
    match &self.prepared.as_ref()?.preview {
      Preview::Audio(analysis) => Some(analysis),
      _ => None,
    }
  }

  pub(super) fn stop(&mut self) {
    let duration = self.audio().map_or(0, |a| a.duration_ms);
    self.audition.pause(duration);
    self.audition.scrubbing = false;
  }

  pub(super) fn set_muted(&self, muted: bool) {
    if let Some(player) = &self.audition.player {
      player.set_volume(if muted { 0. } else { 0.5 });
    }
  }

  pub(super) fn clear_preview(&mut self, cx: &mut App) {
    self.audition = Audition::default();
    if let Some(Prepared {
      preview: Preview::Image(_, image),
      ..
    }) = self.prepared.take()
    {
      cx.drop_image(image, None);
    }
    self.selected = None;
    self.selected_clip_id = None;
  }

  fn state(&self) -> Value {
    let duration = self.audio().map(|a| a.duration_ms);
    json!({
      "open": self.open(), "layout": self.layout, "focus": self.open().then_some(self.focus),
      "total": self.items.len(), "index_id": self.index_id,
      "query": self.query, "matches": self.rows.len(),
      "pending": self.pending, "error": self.error, "ready": self.prepared.is_some(),
      "selected": self.selected(), "imported_ids": self.imported,
      "selected_clip_id":self.selected_clip_id, "registering":self.registering,
      "registered_image":self.registered_image,
      "playing": self.audition.started.is_some(),
      "position_ms": duration.map(|d| self.audition.time(d)),
      "duration_ms": duration, "image_duration_ms": self.duration_ms
    })
  }
}

impl Review {
  fn selected_music_use(&self) -> Option<music::SourceUse> {
    let prepared = self.assets.prepared.as_ref()?;
    if !matches!(prepared.preview, Preview::Audio(_)) {
      return None;
    }
    self.music_source_use(&prepared.input.path)
  }

  pub(super) fn asset_state(&self) -> Value {
    let mut state = self.assets.state();
    let usage = self.selected_music_use();
    let alignment = if self.assets.audio().is_some() && self.can_trim() && !self.comparison.active()
    {
      self.aligned_music_start(None, usage.is_some()).ok()
    } else {
      None
    };
    state["aligned_start_ms"] = json!(alignment);
    state["a2"] = json!(usage);
    state
  }

  pub(super) fn can_dock_assets(&self) -> bool {
    self.preview.is_some()
      && self.current().is_some()
      && !self.files.active()
      && !self.comparison.active()
      && !self.comparing_versions()
      && self.layer_comparison().is_none()
      && self.output_comparison().is_none()
      && !self.active_panels().cinema
  }

  pub(super) fn poll_assets(&mut self, cx: &mut Context<Self>) {
    if self.assets.docked() && !self.can_dock_assets() {
      self.assets.close_dock();
      cx.notify();
    }
    if self.assets.audition.started.is_none() {
      return;
    }
    let duration = self.assets.audio().map_or(0, |a| a.duration_ms);
    if !self.assets.open()
      || self.assets.audition.time(duration) >= duration
      || self.transport_rate() != 0.
    {
      self.assets.stop();
    }
    cx.notify();
  }

  fn show_assets(
    &mut self,
    layout: Option<Layout>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if let Some(layout) = layout {
      if layout == Layout::Dock && !self.can_dock_assets() {
        return Err(
          "Open a timeline outside cinema or comparison to dock images and audio.".into(),
        );
      }
      if self.notes.composing()
        || self.scrub.is_some()
        || self.source_viewer_dragging()
        || self.viewer.dragging()
        || self.jog.is_some()
        || self.preview_drag.is_some()
        || self.panel_drag.is_some()
        || self.comparison.active()
        || self.tape.dragging()
        || self.clock.editing(window)
      {
        return Err("Finish the current review action before browsing media.".into());
      }
      self.clear_skim(cx);
      self.close_source_menu(cx);
      self.project_tabs.close();
      self.pause_for_input(cx);
      self.assets.focus = Pane::Source;
      self.assets.reveal_selection();
    } else {
      self.assets.stop();
    }
    self.assets.layout = layout;
    self.poll_source_viewer(cx);
    self.focus_player(window, cx);
    cx.notify();
    Ok(())
  }

  fn audition_asset(&mut self, playing: bool, cx: &mut Context<Self>) -> Result<(), String> {
    let duration = self
      .assets
      .audio()
      .ok_or("Prepare an audio file first.")?
      .duration_ms;
    if playing {
      if !self.assets.open() {
        return Err("Open Images & Audio first.".into());
      }
      if self.transport_rate() != 0. {
        self.pause_for_input(cx);
      }
      let input = &self.assets.prepared.as_ref().unwrap().input;
      let audio = &mut self.assets.audition;
      if audio.started.is_some() {
        return Ok(());
      }
      if audio.position >= duration {
        audio.position = 0;
      }
      if audio.player.is_none() {
        audio.player = media::MusicPlayer::open(&input.path, self.offscreen)?.1;
      }
      if let Some(p) = &audio.player {
        p.seek(audio.position);
        p.set_volume(if self.muted { 0. } else { 0.5 });
        if !p.play() {
          return Err("Cannot play this file.".into());
        }
      }
      audio.started = Some(Instant::now());
    } else {
      self.assets.stop();
    }
    cx.notify();
    Ok(())
  }

  fn asset_work(
    &mut self,
    work: impl FnOnce(&Path) -> Result<ResultData, String> + Send + 'static,
    cx: &mut Context<Self>,
  ) {
    let root = self.clips_dir.clone();
    let generation = self.load_generation;
    self.assets.error = None;
    self.assets.pending = true;
    let task = cx.background_spawn(async move { work(&root) });
    cx.spawn(async move |view, cx| {
      let result = task.await;
      let _ = view.update(cx, |view, cx| {
        if view.load_generation != generation {
          return;
        }
        let pool = &mut view.assets;
        pool.pending = false;
        pool.registering = None;
        match result {
          Err(error) => pool.error = Some(error),
          Ok(ResultData::Image(image)) => {
            if let Err(error) = view.publish_image(*image, cx) {
              view.assets.error = Some(error);
            }
          }
          Ok(ResultData::Index(items, ids)) => {
            // A scan can move rows, and a filename may now denote other bytes.
            let selected = pool
              .selected()
              .filter(|old| {
                old.current() && pool.prepared.as_ref().is_some_and(|p| p.input.current())
              })
              .and_then(|old| items.iter().position(|new| new.asset_id == old.asset_id));
            if selected.is_none() {
              pool.clear_preview(cx);
            }
            pool.selected = selected;
            pool.index_id = control::fingerprint(&items);
            pool.items = items;
            pool.imported = ids;
            pool.filter(view.asset_search.read(cx).query());
            if pool.selected.is_none()
              && let Some(id) = pool.imported.first()
              && let Some(index) = pool.items.iter().position(|i| i.asset_id == *id)
              && let Some(row) = pool.rows.position(index)
            {
              pool
                .scroll
                .scroll_to_item_strict(row, ScrollStrategy::Center);
            }
          }
          Ok(ResultData::Selection(prepared)) => {
            pool.audition.position = match &prepared.preview {
              Preview::Image(..) => 0,
              Preview::Audio(audio) => pool.audition.position.min(audio.duration_ms),
            };
            pool.prepared = Some(prepared);
            view.assets.selected_clip_id = view.selected_image_clip();
          }
        }
        cx.notify();
      });
    })
    .detach();
    cx.notify();
  }

  pub(super) fn refresh_assets(&mut self, cx: &mut Context<Self>) {
    if !self.assets.pending {
      self.scan_inputs(Vec::new(), cx);
    }
  }

  fn scan_inputs(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
    self.assets.imported.clear();
    let source = self.source_dir.clone();
    self.asset_work(
      move |root| {
        let added = inputs::import(root, paths).map_err(|e| e.to_string())?;
        let items = inputs::scan(root, source.as_deref());
        let ids = added
          .iter()
          .map(|a| {
            items
              .iter()
              .find(|i| i.asset_id == a.asset_id)
              .or_else(|| items.iter().find(|i| a.matches_source(root, i)))
              .map(|i| i.asset_id.clone())
              .ok_or("Media changed during import. Refresh Images & Audio.")
          })
          .collect::<Result<Vec<_>, _>>()?;
        Ok(ResultData::Index(items, ids))
      },
      cx,
    );
  }

  fn prepare_input(&mut self, id: &str, cx: &mut Context<Self>) -> Result<(), String> {
    if self.assets.pending {
      return Err("Wait for the media operation to finish.".into());
    }
    let index = self.assets.lookup(id)?;
    if self.assets.selected == Some(index)
      && self
        .assets
        .prepared
        .as_ref()
        .is_some_and(|p| p.input.current())
      && self.assets.items[index].current()
    {
      self.assets.error = None;
      cx.notify();
      return Ok(());
    }
    self.assets.clear_preview(cx);
    self.assets.selected = Some(index);
    self.assets.reveal_selection();
    let item = self.assets.items[index].clone();
    self.asset_work(
      move |root| Prepared::read(&item, root).map(ResultData::Selection),
      cx,
    );
    Ok(())
  }
}
