//! A private source preview for photos and sound. Preparing media never
//! edits a sequence, seeks its viewer or starts audio output.
mod commands;
mod view;
use super::*;
use crate::library::inputs::{self, Asset, Kind};
pub(super) use commands::ACTIONS;
use serde_json::{Value, json};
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
}

#[derive(Default)]
pub(super) struct Pool {
  pub(super) open: bool,
  items: Vec<Asset>,
  index_id: String,
  imported: Vec<String>,
  selected: Option<usize>,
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
      items,
      duration_ms: 3000,
      ..Self::default()
    }
  }

  pub(super) fn pending(&self) -> bool {
    self.pending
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

  fn stop(&mut self) {
    let duration = self.audio().map_or(0, |a| a.duration_ms);
    self.audition.pause(duration);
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
  }

  pub(super) fn state(&self) -> Value {
    let duration = self.audio().map(|a| a.duration_ms);
    json!({
      "open": self.open, "total": self.items.len(), "index_id": self.index_id,
      "pending": self.pending, "error": self.error, "ready": self.prepared.is_some(),
      "selected": self.selected(), "imported_ids": self.imported,
      "playing": self.audition.started.is_some(),
      "position_ms": duration.map(|d| self.audition.time(d)),
      "duration_ms": duration, "image_duration_ms": self.duration_ms
    })
  }
}

impl Review {
  pub(super) fn poll_assets(&mut self, cx: &mut Context<Self>) {
    if self.assets.audition.started.is_none() {
      return;
    }
    let duration = self.assets.audio().map_or(0, |a| a.duration_ms);
    if !self.assets.open
      || self.assets.audition.time(duration) >= duration
      || self.transport_rate() != 0.
    {
      self.assets.stop();
    }
    cx.notify();
  }

  fn show_assets(
    &mut self,
    open: bool,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if open {
      if self.notes.composing()
        || self.scrub.is_some()
        || self.comparison.active()
        || self.tape.dragging()
        || self.clock.editing(window)
      {
        return Err("Finish the current review action before browsing media.".into());
      }
      self.clear_skim(cx);
      self.project_tabs.close();
      self.tape.stop_autoplay();
      self.pause_monitor(cx);
      if let Ok(player) = &mut self.player {
        player.pause();
      }
      self.refresh_player(cx);
      self.music.pause();
    } else {
      self.assets.stop();
    }
    self.assets.open = open;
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
      if !self.assets.open || self.transport_rate() != 0. {
        return Err("Open Images & Audio and pause the main viewer first.".into());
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
        match result {
          Err(error) => pool.error = Some(error),
          Ok(ResultData::Index(items, ids)) => {
            pool.clear_preview(cx);
            pool.index_id = control::fingerprint(&items);
            pool.items = items;
            pool.imported = ids;
            pool.scroll = UniformListScrollHandle::new();
            if let Some(id) = pool.imported.first()
              && let Some(index) = pool.items.iter().position(|i| i.asset_id == *id)
            {
              pool
                .scroll
                .scroll_to_item_strict(index, ScrollStrategy::Center);
            }
          }
          Ok(ResultData::Selection(prepared)) => pool.prepared = Some(prepared),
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
    self.assets.stop();
    self.assets.imported.clear();
    let source = self.source_dir.clone();
    self.asset_work(
      move |root| {
        let added = inputs::import(root, paths).map_err(|e| e.to_string())?;
        let items = inputs::scan(root, source.as_deref());
        let ids = added
          .iter()
          .filter_map(|a| {
            items
              .iter()
              .find(|i| i.asset_id == a.asset_id)
              .or_else(|| {
                items
                  .iter()
                  .find(|i| !i.imported && i.file_name == a.file_name)
              })
              .map(|i| i.asset_id.clone())
          })
          .collect();
        Ok(ResultData::Index(items, ids))
      },
      cx,
    );
  }

  fn prepare_input(&mut self, id: &str, cx: &mut Context<Self>) -> Result<(), String> {
    if self.assets.pending {
      return Err("Wait for the media operation to finish.".into());
    }
    let index = self
      .assets
      .items
      .iter()
      .position(|a| a.asset_id == id)
      .ok_or("Unknown media ID. Refresh Images & Audio.")?;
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
    let item = self.assets.items[index].clone();
    self.asset_work(
      move |root| Prepared::read(&item, root).map(ResultData::Selection),
      cx,
    );
    Ok(())
  }
}
