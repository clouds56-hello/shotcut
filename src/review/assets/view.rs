use super::{commands::Request, *};
use gpui::Focusable;

mod browser;
mod sound;

const PURPLE: u32 = 0xd4baff;

fn action(
  _view: &Review,
  id: &'static str,
  icon: Icon,
  tip: impl Into<SharedString>,
  active: bool,
) -> Stateful<Div> {
  let button = icon_button(id, icon, active, tip).relative();
  #[cfg(feature = "visual-tests")]
  let button = button.child(_view.measure_monitor(id));
  button
}

impl Review {
  pub(in crate::review) fn assets_button(&self, cx: &Context<Self>) -> Stateful<Div> {
    action(
      self,
      "assets-open",
      Icon::Assets,
      if self.assets.docked() {
        "Return to the Media Pool    Esc"
      } else {
        "Browse images and audio"
      },
      self.assets.open(),
    )
    .when(self.assets.pending, |b| {
      b.child(
        div()
          .absolute()
          .right_0()
          .top_0()
          .size(px(5.))
          .rounded_full()
          .bg(rgb(ACCENT)),
      )
    })
    .on_click(cx.listener(|v, _, w, cx| {
      let request = if v.assets.open() {
        Request::Close {}
      } else {
        Request::Open { layout: None }
      };
      v.run_input(request, w, cx)
    }))
  }

  fn run_input(&mut self, request: Request, window: &mut Window, cx: &mut Context<Self>) {
    let commit = matches!(
      request,
      Request::InsertImage { .. } | Request::SetMusic { .. }
    );
    if self.assets.pending && matches!(request, Request::Prepare { .. }) {
      return;
    }
    match self.asset_request(None, request, window, cx) {
      Err(error) if self.assets.open() => self.assets.error = Some(error),
      Err(error) => self.status = Some(error),
      Ok(_) if commit => {
        self.assets.error = None;
        self.flush_history(cx);
        if self.assets.docked() {
          self.select_timeline(cx);
          self.focus_player(window, cx);
        } else {
          let _ = self.show_assets(None, window, cx);
        }
      }
      Ok(_) => {}
    }
    cx.notify();
  }

  pub(in crate::review) fn asset_key(
    &mut self,
    event: &gpui::KeyDownEvent,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) -> bool {
    let key = &event.keystroke;
    let search = self.asset_search.read(cx);
    if search.focus_handle(cx).is_focused(w) {
      if !search.is_composing() && !event.is_held {
        match key.key.as_str() {
          "escape" => self.clear_asset_search(w, cx),
          "enter" => self.focus_player(w, cx),
          _ => {}
        }
      }
      return true;
    }
    let m = key.modifiers;
    if m.platform || m.control {
      return false;
    }
    if key.key == "escape" {
      if !event.is_held {
        self.run_input(Request::Close {}, w, cx);
      }
      return true;
    }
    if key.key == "q" && !m.alt && !m.shift && self.assets.docked() {
      if !event.is_held {
        self.select_pane(
          if self.assets.source_focused() {
            Pane::Timeline
          } else {
            Pane::Source
          },
          cx,
        );
      }
      return true;
    }
    if !self.assets.source_focused() {
      return false;
    }
    // Keep source actions on the left. A missing selection must never let
    // a delete, mark or seek fall through to the working cut.
    match key.key.as_str() {
      "up" | "down" if !self.assets.pending && self.assets.rows.len() > 0 => {
        let pool = &self.assets;
        let step = if key.key == "up" { -1 } else { 1 };
        let row = pool
          .selected
          .and_then(|i| pool.rows.position(i))
          .map_or(0, |row| {
            row.saturating_add_signed(step).min(pool.rows.len() - 1)
          });
        let asset_id = pool.items[pool.rows.get(row).unwrap()].asset_id.clone();
        self.run_input(Request::Prepare { asset_id }, w, cx);
      }
      "left" | "right" | "home" | "end" if !m.alt => {
        if let Some(track) = self.assets.audio() {
          let last = track.duration_ms - 1;
          let now = self.assets.audition.time(track.duration_ms);
          let step = if m.shift { 10 } else { 100 };
          let position_ms = match key.key.as_str() {
            "home" => 0,
            "end" => last,
            "left" => now.saturating_sub(step),
            _ => (now + step).min(last),
          };
          self.run_input(Request::Seek { position_ms }, w, cx);
        }
      }
      "space" if !event.is_held => self.toggle_input_audio(w, cx),
      "k" if self.assets.audition.started.is_some() => self.run_input(Request::Pause {}, w, cx),
      "l" if self.assets.audio().is_some() => self.run_input(Request::Play {}, w, cx),
      _ => {}
    }
    true
  }

  fn clear_asset_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.run_input(
      Request::Search {
        query: String::new(),
      },
      window,
      cx,
    );
    self.focus_player(window, cx);
  }

  fn image_clip_button(&self, id: &str, cx: &Context<Self>) -> Stateful<Div> {
    let clip = self.assets.selected_clip_id.clone();
    let (icon, tip) = if clip.is_some() {
      (Icon::Locate, "Show this image in Clips")
    } else if self.assets.registering.as_deref() == Some(id) {
      (Icon::NewClip, "Adding image to Clips…")
    } else {
      (
        Icon::NewClip,
        "Add image to Clips without changing the timeline",
      )
    };
    action(
      self,
      if clip.is_some() {
        "asset-locate"
      } else {
        "asset-register"
      },
      icon,
      tip,
      clip.is_some(),
    )
    .when(self.assets.pending, |b| b.cursor_default().opacity(0.45))
    .when(!self.assets.pending, |b| {
      let id = id.to_owned();
      b.on_click(cx.listener(move |v, _, w, cx| {
        let request = match &clip {
          Some(id) => Request::RevealImage {
            clip_id: id.clone(),
          },
          None => Request::RegisterImage {
            asset_id: id.clone(),
          },
        };
        v.run_input(request, w, cx);
      }))
    })
  }

  fn input_footer(&self, width: Pixels, cx: &Context<Self>) -> Div {
    let compact = width < px(320.);
    let row = div()
      .flex()
      .items_center()
      .px(px(if compact { 4. } else { 8. }))
      .gap(px(if compact { 2. } else { 6. }))
      .h(px(if self.assets.docked() { 40. } else { 48. }))
      .flex_none()
      .bg(rgb(PANEL));
    let Some(asset) = self
      .assets
      .selected()
      .filter(|_| self.assets.prepared.is_some())
    else {
      return row;
    };
    if let Some(drag) = &self.tape.music_drag {
      return row
        .text_color(rgb(ACCENT))
        .child(div().truncate().child(drag.hint(compact)));
    }
    let row = row.when(asset.kind == Kind::Image, |row| {
      row.child(self.image_clip_button(&asset.asset_id, cx))
    });
    if self.assets.pending {
      return row.text_color(rgb(MUTED)).child(div().truncate().child(
        if self.assets.registering.is_some() {
          "Adding image to Clips…"
        } else {
          "Updating media…"
        },
      ));
    }
    if !self.can_trim() || self.source_dir.is_none() || self.comparison.active() {
      return row.text_color(rgb(MUTED)).child(div().truncate().child(
        if asset.kind == Kind::Image {
          if self.assets.selected_clip_id.is_some() {
            "Image in Clips"
          } else {
            "Add this image to Clips"
          }
        } else if self.preview.is_some() {
          "Finish the current action first."
        } else {
          "Open an editable sequence to use this file."
        },
      ));
    }
    let asset_id = asset.asset_id.clone();

    match asset.kind {
      Kind::Image => {
        let duration_ms = self.assets.duration_ms;
        let step = |up| {
          action(
            self,
            if up { "asset-longer" } else { "asset-shorter" },
            if up { Icon::Add } else { Icon::Minus },
            if up {
              "Hold 0.5 s longer"
            } else {
              "Hold 0.5 s less"
            },
            false,
          )
          .on_click(cx.listener(move |v, _, _, cx| {
            v.assets.duration_ms = duration_ms
              .saturating_add_signed(if up { 500 } else { -500 })
              .clamp(500, inputs::HOLD_MS);
            cx.notify();
          }))
        };
        let current = self.selected.map(|k| self.shot_id(k).to_owned());
        let insert = |before| {
          let id = asset_id.clone();
          let shot = current.clone();
          action(
            self,
            if before {
              "asset-before"
            } else {
              "asset-after"
            },
            if before {
              Icon::InsertBefore
            } else {
              Icon::InsertAfter
            },
            if before {
              "Insert image before selected shot"
            } else {
              "Insert image after selected shot"
            },
            !before,
          )
          .on_click(cx.listener(move |v, _, w, cx| {
            v.run_input(
              Request::InsertImage {
                asset_id: id.clone(),
                duration_ms,
                shot_id: None,
                after_shot_id: if before { None } else { shot.clone() },
                before_shot_id: if before { shot.clone() } else { None },
              },
              w,
              cx,
            )
          }))
        };
        row
          .child(step(false))
          .child(timecode(format!("{:.1} s", duration_ms as f64 / 1000.)))
          .child(step(true))
          .child(
            div()
              .flex_1()
              .min_w(px(0.))
              .text_color(rgb(MUTED))
              .truncate()
              .child({
                let number = self.current_row().unwrap_or(0) + 1;
                if compact {
                  format!("#{number:02}")
                } else {
                  format!("Shot {number:02}")
                }
              }),
          )
          .child(insert(true))
          .child(insert(false))
      }
      Kind::Audio => self.music_placement(row, asset_id, width, cx),
    }
  }

  fn input_preview(&self, width: Pixels, cx: &Context<Self>) -> Div {
    let pool = &self.assets;
    let content = if pool.pending && pool.prepared.is_none() {
      player_message("Preparing media…")
    } else if let Some(error) = pool.error.as_ref().filter(|_| pool.prepared.is_none()) {
      player_message(error.clone()).text_color(rgb(TRANSITION))
    } else {
      match pool.prepared.as_ref().map(|p| &p.preview) {
        Some(Preview::Image(_, image)) => still_image(image.clone()),
        Some(Preview::Audio(track)) => self.sound_preview(track, width, cx),
        None if pool.items.is_empty() => {
          player_message("Import a picture or audio file to get started.")
        }
        None => player_message("Select a file to preview it."),
      }
    };
    div()
      .flex_1()
      .min_h(px(0.))
      .relative()
      .overflow_hidden()
      .bg(rgb(0x08090a))
      .child(content)
      .when_some(
        pool.error.as_ref().filter(|_| pool.prepared.is_some()),
        |pane, error| {
          pane.child(
            div()
              .id("asset-error")
              .absolute()
              .top_0()
              .left_0()
              .right_0()
              .px_2()
              .py_1()
              .bg(rgb(PANEL))
              .text_color(rgb(TRANSITION))
              .truncate()
              .child(error.clone())
              .tooltip(hint(error.clone())),
          )
        },
      )
  }

  pub(in crate::review) fn asset_source_pane(&self, width: Pixels, cx: &Context<Self>) -> Div {
    let item = self.assets.selected();
    let label = match item.map(|a| a.kind) {
      Some(Kind::Image) => "Image",
      Some(Kind::Audio) => "Audio",
      None => "Source",
    };
    let name = item.map_or("", |a| a.file_name.as_str());
    let header = self
      .monitor_header(Pane::Source, label, name, 0., width, cx)
      .child(self.input_layout_button(Layout::Browser, cx))
      .child(self.close_assets_button(true, cx));
    div()
      .flex_1()
      .min_w(px(0.))
      .flex()
      .flex_col()
      .overflow_hidden()
      .bg(rgb(PANEL))
      .capture_any_mouse_down(cx.listener(|v, _, w, cx| {
        v.select_pane(Pane::Source, cx);
        v.focus_player(w, cx);
      }))
      .child(header)
      .child(self.input_preview(width, cx))
      .child(self.input_footer(width, cx))
  }
}
