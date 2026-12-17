//! Temporarily locate a shot's source without parking the sequence. Keep the
//! previous list and its scroll handle separate from the search results.
use super::*;
use serde_json::{Value, json};

#[derive(Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum Destination {
  #[default]
  Clips,
  Files,
}

pub(in crate::review::studio) struct Lookup {
  clip: usize,
  file: Option<usize>,
  previous: PoolPage,
}

struct PoolPage {
  scope: Scope,
  mode: PoolMode,
  recording: Option<String>,
  query: String,
  scroll: UniformListScrollHandle,
  focus: Option<PoolFocus>,
  index_filter: IndexFilter,
  index_focus: Option<(IndexFilter, Option<usize>)>,
  pool_shown: bool,
  prefer_inspector: bool,
  cinema: bool,
}

impl Review {
  pub(super) fn found_clip_in_file(&self, file: usize) -> Option<usize> {
    self
      .studio
      .lookup
      .as_ref()
      .filter(|s| s.file == Some(file))
      .map(|s| s.clip)
  }

  pub(super) fn pool_selection(&self, scope: Scope) -> Option<usize> {
    let found = self.studio.lookup.as_ref();
    match scope {
      Scope::InCut => self.current_row(),
      Scope::Layers => {
        let selected = self.scene_target()?;
        self
          .tape
          .recipe
          .scene
          .as_deref()?
          .entries()
          .position(|p| p.id == selected)
      }
      Scope::All => found
        .map(|s| s.clip)
        .or_else(|| self.selected.map(|k| self.tape.placements.source(k))),
      Scope::Files => found
        .and_then(|s| s.file)
        .or_else(|| self.files.find(self.current()?.recording_name())),
    }
  }

  pub(in crate::review) fn pool_lookup_state(&self, cx: &App) -> Value {
    let Some(found) = self
      .studio
      .lookup
      .as_ref()
      .filter(|_| self.preview.is_some())
    else {
      return Value::Null;
    };
    let Some(clip) = self.library.clips.get(found.clip) else {
      return Value::Null;
    };
    let row = self
      .pool_selection(self.studio.scope)
      .and_then(|i| self.pool_rows(cx).position(i));
    json!({
      "clip_id":clip.segment_id, "source_file":clip.recording_name(),
      "row":row.map(|i| i+1),
    })
  }

  pub(in crate::review) fn reveal_source(
    &mut self,
    shot: Option<&str>,
    destination: Destination,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_sequence_seek()?;
    let row = match shot {
      Some(id) => self.agent_row(None, Some(id))?,
      None => self.monitor_point().ok_or("Select a shot first.")?.1.row,
    };
    let index = self.tape.placements.source(self.visible[row]);
    self.reveal_pool_clip(index, destination, cx)
  }

  pub(in crate::review) fn find_source(
    &mut self,
    shot: Option<&str>,
    destination: Destination,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let result = self.reveal_source(shot, destination, cx);
    self.finish_navigation(result, window, cx);
  }

  pub(in crate::review) fn reveal_pool_clip(
    &mut self,
    index: usize,
    destination: Destination,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let clip = self
      .library
      .clips
      .get(index)
      .ok_or("Unknown source clip.")?;
    let name = clip.recording_name().to_owned();
    // Photos have no entry in Files. Reveal their exact clip index even
    // when different imported originals share a filename.
    let file = if clip.image_sha256.is_some() {
      if destination == Destination::Files {
        return Err("Choose Clips to locate a still image.".into());
      }
      None
    } else {
      Some(self.files.find(&name).ok_or("Recording unavailable.")?)
    };
    self.assets.close_dock();
    self.clear_skim(cx);
    let pool = &mut self.studio;
    pool.source_menu = None;
    // Further finds replace the target. One Back always returns to the
    // list the reviewer was browsing before the first lookup.
    let previous = pool
      .lookup
      .take()
      .map(|l| l.previous)
      .unwrap_or_else(|| PoolPage {
        scope: pool.scope,
        mode: pool.pool_mode,
        recording: pool.pool_recording.take(),
        query: self.pool_search.read(cx).query().to_owned(),
        scroll: std::mem::take(&mut pool.pool_scroll),
        focus: pool.pool_focus.get(),
        index_filter: pool.index_filter,
        index_focus: pool.index_focus.get(),
        pool_shown: pool.panels.pool,
        prefer_inspector: pool.panels.prefer_inspector,
        cinema: pool.panels.cinema,
      });
    pool.lookup = Some(Lookup {
      clip: index,
      file,
      previous,
    });
    (pool.scope, pool.pool_recording) = match destination {
      Destination::Clips => (Scope::All, file.map(|_| name)),
      Destination::Files => (Scope::Files, None),
    };
    if pool.pool_mode == PoolMode::Index {
      pool.pool_mode = PoolMode::Grid;
    }
    pool.pool_focus.set(None);
    self.pool_search.update(cx, |s, cx| s.clear(cx));
    self.set_panels(Some(true), None);
    cx.notify();
    Ok(())
  }

  pub(in crate::review) fn return_from_lookup(
    &mut self,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let Some(lookup) = self.studio.lookup.take() else {
      return Err("Find a source in the Media Pool first.".into());
    };
    self.clear_skim(cx);
    let old = lookup.previous;
    let pool = &mut self.studio;
    pool.scope = old.scope;
    pool.pool_recording = old.recording;
    pool.pool_mode = old.mode;
    pool.index_filter = old.index_filter;
    pool.pool_scroll = old.scroll;
    pool.pool_focus.set(old.focus);
    pool.index_focus.set(old.index_focus);
    pool.panels.pool = old.pool_shown;
    pool.panels.prefer_inspector = old.prefer_inspector;
    pool.panels.cinema = old.cinema;
    self
      .pool_search
      .update(cx, |s, cx| s.set_text(old.query, cx));
    self.focus_player(window, cx);
    cx.notify();
    Ok(())
  }

  pub(super) fn found_source_bar(&self, cx: &Context<Self>) -> Option<Div> {
    let found = self.studio.lookup.as_ref()?;
    let index = found.clip;
    let name = self.library.clips.get(index)?.recording_name();
    let (icon, tip, destination) = if self.studio.scope == Scope::Files {
      (
        Icon::Filmstrip,
        "Find the clip in this recording",
        Destination::Clips,
      )
    } else {
      (
        Icon::MatchFile,
        "Find the recording in Files",
        Destination::Files,
      )
    };
    let back = icon_button(
      "pool-back",
      Icon::Back,
      false,
      "Return to the previous Media Pool view    Esc",
    )
    .size(px(22.))
    .on_click(cx.listener(|v, _, w, cx| {
      let _ = v.return_from_lookup(w, cx);
    }));
    let change = icon_button("pool-destination", icon, false, tip)
      .size(px(22.))
      .on_click(cx.listener(move |v, _, w, cx| {
        if v.studio.lookup.as_ref().is_some_and(|l| l.clip == index) {
          let result = v.reveal_pool_clip(index, destination, cx);
          v.finish_navigation(result, w, cx);
        }
      }));
    #[cfg(feature = "visual-tests")]
    let (back, change) = (
      back.child(self.measure_monitor("pool-back")),
      change.child(self.measure_monitor("pool-destination")),
    );
    Some(
      div()
        .flex()
        .flex_none()
        .items_center()
        .mx_1()
        .mb_1()
        .gap_1()
        .rounded(px(3.))
        .bg(rgb(SELECTED))
        .text_size(px(11.))
        .text_color(rgb(ACCENT))
        .child(back)
        .child(
          source_label(name)
            .flex_1()
            .id("found-recording")
            .tooltip(hint(format!("#{:03}    {name}", index + 1))),
        )
        .when(found.file.is_some(), |d| d.child(change)),
    )
  }
}
