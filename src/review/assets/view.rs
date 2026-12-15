use super::{commands::Request, *};
use std::{cell::Cell, rc::Rc};

const PURPLE: u32 = 0xd4baff;

fn action(
  _view: &Review,
  id: &'static str,
  icon: Icon,
  tip: &'static str,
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
      "Browse images and audio",
      self.assets.open,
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
    .on_click(cx.listener(|v, _, w, cx| v.run_input(Request::Open {}, w, cx)))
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
      Err(error) if self.assets.open => self.assets.error = Some(error),
      Err(error) => self.status = Some(error),
      Ok(_) if commit => {
        self.assets.error = None;
        self.flush_history(cx);
        let _ = self.show_assets(false, window, cx);
      }
      Ok(_) => {}
    }
    cx.notify();
  }

  fn pick_inputs(&mut self, cx: &mut Context<Self>) {
    if self.offscreen || self.assets.pending {
      return;
    }
    let generation = self.load_generation;
    let pick = cx.prompt_for_paths(PathPromptOptions {
      files: true,
      directories: false,
      multiple: true,
      prompt: Some("Import".into()),
    });
    cx.spawn(async move |view, cx| {
      let result = pick.await;
      let _ = view.update(cx, |v, cx| {
        if generation != v.load_generation {
          return;
        }
        match result {
          Ok(Ok(Some(paths))) if paths.len() > 100 => {
            v.assets.error = Some("Choose up to 100 files.".into())
          }
          Ok(Ok(Some(paths))) if !paths.is_empty() && !v.assets.pending => v.scan_inputs(paths, cx),
          Ok(Err(_)) => v.assets.error = Some("Could not open the file picker.".into()),
          _ => {}
        }
        cx.notify();
      });
    })
    .detach();
  }

  fn input_rows(&self, cx: &Context<Self>) -> Div {
    let view = cx.entity();
    let rows = uniform_list(
      "media-inputs",
      self.assets.items.len(),
      move |range, window, cx| {
        let review = view.read(cx);
        let pool = &review.assets;
        range
          .map(|index| {
            let asset = &pool.items[index];
            let selected = pool.selected == Some(index);
            let (icon, tint) = match asset.kind {
              Kind::Image => (Icon::Image, ACCENT),
              Kind::Audio => (Icon::Music, PURPLE),
            };
            let label = asset.file_name.clone();
            let thumbnail = if asset.kind == Kind::Image {
              review.thumbnails.image_poster(asset, window, cx)
            } else {
              None
            };
            let id = asset.asset_id.clone();
            let state = view.clone();
            let row = div()
              .id(("input", index))
              .relative()
              .w_full()
              .h(px(52.))
              .flex()
              .gap_2()
              .px_3()
              .items_center()
              .border_l_2()
              .border_color(rgb(if selected { tint } else { PANEL }))
              .bg(rgb(if selected { SELECTED } else { PANEL }))
              .when(!selected, |r| r.hover(|s| s.bg(rgb(RAISED))))
              .child(
                div()
                  .flex_none()
                  .flex()
                  .items_center()
                  .justify_center()
                  .w(px(58.))
                  .h(px(33.))
                  .rounded_sm()
                  .overflow_hidden()
                  .bg(rgb(if asset.kind == Kind::Image {
                    BASE
                  } else {
                    0x292238
                  }))
                  .when_some(thumbnail.clone(), |tile, image| {
                    tile.child(fitted_frame(image))
                  })
                  .when(thumbnail.is_none(), |tile| tile.child(icon.glyph(tint))),
              )
              .child(
                div()
                  .flex_1()
                  .min_w(px(0.))
                  .flex()
                  .flex_col()
                  .gap_1()
                  .child(div().truncate().child(label.clone()))
                  .child(
                    div()
                      .text_color(rgb(MUTED))
                      .text_size(px(10.))
                      .child(format!(
                        "{}   ·   {}",
                        if asset.imported { "Imported" } else { "Source" },
                        files::byte_label(asset.bytes)
                      )),
                  ),
              )
              .when(pool.imported.contains(&id), |r| {
                r.child(Icon::Check.glyph(tint))
              })
              .role(gpui::Role::Button)
              .aria_label(label.clone())
              .tooltip(hint(label))
              .cursor_pointer()
              .on_click(move |_, w, cx| {
                state.update(cx, |v, cx| {
                  v.run_input(
                    Request::Prepare {
                      asset_id: id.clone(),
                    },
                    w,
                    cx,
                  )
                })
              });
            #[cfg(feature = "visual-tests")]
            let row = row.when(index == 0, |r| {
              r.child(view.read(cx).measure_monitor("asset-first"))
            });
            row
          })
          .collect::<Vec<_>>()
      },
    )
    .track_scroll(&self.assets.scroll);
    div()
      .relative()
      .flex_1()
      .min_h(px(0.))
      .overflow_hidden()
      .child(rows.size_full())
      .child(workspace::scroll_indicator(
        &self.assets.scroll.0.borrow().base_handle,
      ))
  }

  fn sound_preview(&self, track: &music::Analysis, cx: &Context<Self>) -> Div {
    let duration = track.duration_ms;
    let playing = self.assets.audition.started.is_some();
    let time = self.assets.audition.time(duration);
    let fraction = time as f32 / duration as f32;
    let bounds = Rc::new(Cell::new(None));
    let paint = bounds.clone();
    div()
      .size_full()
      .flex()
      .flex_col()
      .justify_center()
      .px_5()
      .gap_3()
      .child(
        waveforms::music_wave(track.peaks.clone(), 0..duration)
          .id("asset-wave")
          .cursor_pointer()
          .w_full()
          .h(px(116.))
          .rounded_md()
          .child(
            canvas(move |b, _, _| paint.set(Some(b)), |_, (), _, _| {})
              .absolute()
              .size_full(),
          )
          .child(
            div()
              .absolute()
              .left(relative(fraction))
              .w(px(2.))
              .h_full()
              .bg(rgb(PLAYHEAD)),
          )
          .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |v, e: &gpui::MouseDownEvent, w, cx| {
              if let Some(b) = bounds.get() {
                let x = ((e.position.x - b.left()) / b.size.width).clamp(0., 1.);
                v.run_input(
                  Request::Seek {
                    position_ms: ((duration as f32 * x) as u64).min(duration - 1),
                  },
                  w,
                  cx,
                );
              }
            }),
          ),
      )
      .child(
        div()
          .flex()
          .gap_2()
          .items_center()
          .child(
            action(
              self,
              "asset-play",
              if playing { Icon::Pause } else { Icon::Play },
              if playing {
                "Pause audio    Space"
              } else {
                "Play audio    Space"
              },
              playing,
            )
            .on_click(cx.listener(|v, _, w, cx| v.toggle_input_audio(w, cx))),
          )
          .child(timecode(format!(
            "{}  /  {}",
            format_time(time),
            format_time(duration)
          )))
          .child(div().flex_1())
          .child(
            action(
              self,
              "asset-mute",
              if self.muted {
                Icon::Muted
              } else {
                Icon::Volume
              },
              "Toggle master mute",
              self.muted,
            )
            .on_click(cx.listener(|v, _, _, cx| {
              v.muted = !v.muted;
              if let Some(p) = &v.assets.audition.player {
                p.set_volume(if v.muted { 0. } else { 0.5 });
              }
              v.sync_music(cx);
              cx.notify();
            })),
          ),
      )
  }

  fn toggle_input_audio(&mut self, w: &mut Window, cx: &mut Context<Self>) {
    if self.assets.audio().is_some() {
      self.run_input(
        if self.assets.audition.started.is_some() {
          Request::Pause {}
        } else {
          Request::Play {}
        },
        w,
        cx,
      );
    }
  }

  fn input_footer(&self, cx: &Context<Self>) -> Div {
    let row = div()
      .flex()
      .items_center()
      .px_3()
      .gap_2()
      .h(px(48.))
      .flex_none()
      .bg(rgb(PANEL));
    let Some(asset) = self
      .assets
      .selected()
      .filter(|_| self.assets.prepared.is_some() && !self.assets.pending)
    else {
      return row;
    };
    if !self.can_trim() || self.source_dir.is_none() || self.comparison.active() {
      return row
        .text_color(rgb(MUTED))
        .child("Open an editable sequence to use this file.");
    }
    let asset_id = asset.asset_id.clone();
    let seq = self.tape.sequence_id.as_deref().unwrap_or("Preview");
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
              .truncate()
              .text_color(rgb(MUTED))
              .child(format!(
                "{seq}   ·   Shot {:02}",
                self.current_row().unwrap_or(0) + 1
              )),
          )
          .child(insert(true))
          .child(insert(false))
      }
      Kind::Audio => {
        let replace = self.music.settings().is_ok_and(|m| m.is_some());
        row
          .child(
            div()
              .text_color(rgb(PURPLE))
              .child(format!("{seq}   ·   A2")),
          )
          .child(div().flex_1().truncate().child(if replace {
            "Replace music"
          } else {
            "Add music"
          }))
          .child(timecode("0:00   ·   25%".into()))
          .child(
            action(
              self,
              "asset-music",
              Icon::AddMusic,
              "Use as timeline music",
              true,
            )
            .on_click(cx.listener(move |v, _, w, cx| {
              v.run_input(
                Request::SetMusic {
                  asset_id: asset_id.clone(),
                  start_ms: None,
                  level: None,
                },
                w,
                cx,
              )
            })),
          )
      }
    }
  }

  pub(in crate::review) fn asset_browser(&self, cx: &Context<Self>) -> Stateful<Div> {
    let pool = &self.assets;
    let pending = pool.pending;
    let name = pool
      .selected()
      .map_or("Preview", |a| a.file_name.as_str())
      .to_owned();
    let content = if pending {
      player_message("Preparing media…")
    } else if let Some(error) = &pool.error {
      player_message(error.clone()).text_color(rgb(TRANSITION))
    } else {
      match pool.prepared.as_ref().map(|p| &p.preview) {
        Some(Preview::Image(_, image)) => still_image(image.clone()),
        Some(Preview::Audio(track)) => self.sound_preview(track, cx),
        None if pool.items.is_empty() => {
          player_message("Import a picture or audio file to get started.")
        }
        None => player_message("Select a file to preview it."),
      }
    };
    div()
      .id("asset-browser")
      .track_focus(&self.focus)
      .key_context("MediaInputs")
      .on_key_down(cx.listener(
        |v, e: &gpui::KeyDownEvent, w, cx| match e.keystroke.key.as_str() {
          "escape" => v.run_input(Request::Close {}, w, cx),
          "space" => v.toggle_input_audio(w, cx),
          "up" | "down" if !v.assets.items.is_empty() && !v.assets.pending => {
            let step = if e.keystroke.key == "up" { -1 } else { 1 };
            let index = v.assets.selected.map_or(0, |i| {
              i.saturating_add_signed(step).min(v.assets.items.len() - 1)
            });
            let id = v.assets.items[index].asset_id.clone();
            v.assets
              .scroll
              .scroll_to_item(index, ScrollStrategy::Nearest);
            v.run_input(Request::Prepare { asset_id: id }, w, cx);
          }
          _ => {}
        },
      ))
      .size_full()
      .flex()
      .flex_col()
      .bg(rgb(BASE))
      .text_color(rgb(TEXT))
      .text_size(px(12.))
      .child(
        div()
          .h(px(44.))
          .flex_none()
          .px_3()
          .flex()
          .items_center()
          .gap_2()
          .border_b_1()
          .border_color(rgb(BORDER))
          .child(
            action(
              self,
              "assets-close",
              Icon::Back,
              "Back to the viewer    Esc",
              false,
            )
            .on_click(cx.listener(|v, _, w, cx| v.run_input(Request::Close {}, w, cx))),
          )
          .child("Images & Audio")
          .child(
            div()
              .text_color(rgb(MUTED))
              .child(pool.items.len().to_string()),
          )
          .child(div().flex_1())
          .child(
            action(
              self,
              "assets-refresh",
              Icon::Refresh,
              "Rescan images and audio",
              false,
            )
            .when(!pending, |b| {
              b.on_click(cx.listener(|v, _, w, cx| v.run_input(Request::Refresh {}, w, cx)))
            })
            .when(pending, |b| b.opacity(0.4)),
          )
          .child(
            action(
              self,
              "assets-import",
              Icon::Import,
              "Import images and audio from disk",
              true,
            )
            .on_click(cx.listener(|v, _, _, cx| v.pick_inputs(cx)))
            .when(pending, |b| b.opacity(0.4)),
          ),
      )
      .child(
        div()
          .flex()
          .flex_1()
          .min_h(px(0.))
          .gap(px(1.))
          .bg(rgb(BORDER))
          .child(
            div()
              .w(relative(0.29))
              .min_w(px(194.))
              .max_w(px(368.))
              .bg(rgb(PANEL))
              .flex()
              .flex_col()
              .child(self.input_rows(cx)),
          )
          .child(
            div()
              .flex_1()
              .min_w(px(0.))
              .flex()
              .flex_col()
              .bg(rgb(BASE))
              .child(
                div()
                  .h(px(36.))
                  .flex_none()
                  .flex()
                  .items_center()
                  .px_3()
                  .bg(rgb(PANEL))
                  .child(div().truncate().child(name)),
              )
              .child(
                div()
                  .flex_1()
                  .min_h(px(0.))
                  .relative()
                  .bg(rgb(0x08090a))
                  .child(content),
              )
              .child(self.input_footer(cx)),
          ),
      )
  }
}
