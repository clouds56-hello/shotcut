use super::*;

impl Review {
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
    if self.assets.rows.len() == 0 {
      return div()
        .flex_1()
        .min_h(px(0.))
        .flex()
        .items_center()
        .justify_center()
        .text_color(rgb(MUTED))
        .child(if self.assets.items.is_empty() {
          "No images or audio"
        } else {
          "No matching files"
        });
    }
    let rows = uniform_list(
      "media-inputs",
      self.assets.rows.len(),
      move |range, window, cx| {
        let review = view.read(cx);
        let pool = &review.assets;
        range
          .filter_map(|row| {
            let index = pool.rows.get(row)?;
            #[cfg(feature = "visual-tests")]
            let first = row == 0;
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
              .px_2()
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
                      .truncate()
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
                  v.focus_player(w, cx);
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
            let row = row.when(first, |r| {
              r.child(view.read(cx).measure_monitor("asset-first"))
            });
            Some(row)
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

  pub(super) fn close_assets_button(&self, docked: bool, cx: &Context<Self>) -> Stateful<Div> {
    action(
      self,
      "assets-close",
      if docked { Icon::Close } else { Icon::Back },
      if docked {
        "Return to the Media Pool    Esc"
      } else {
        "Back to the viewer    Esc"
      },
      false,
    )
    .when(docked, |b| b.w(px(24.)).h(px(22.)))
    .on_click(cx.listener(|v, _, w, cx| v.run_input(Request::Close {}, w, cx)))
  }

  pub(super) fn input_layout_button(&self, layout: Layout, cx: &Context<Self>) -> Stateful<Div> {
    let expand = layout == Layout::Browser;
    action(
      self,
      "assets-layout",
      if expand {
        Icon::Cinema
      } else {
        Icon::DualViewer
      },
      if expand {
        "Enlarge the media preview"
      } else {
        "Show beside the timeline"
      },
      false,
    )
    .when(expand, |b| b.w(px(24.)).h(px(22.)))
    .on_click(cx.listener(move |v, _, w, cx| {
      v.run_input(
        Request::Open {
          layout: Some(layout),
        },
        w,
        cx,
      )
    }))
  }

  fn input_actions(&self, cx: &Context<Self>) -> Div {
    let pending = self.assets.pending;
    div()
      .flex()
      .gap_1()
      .items_center()
      .flex_none()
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
      )
  }

  fn input_list(&self, cx: &Context<Self>) -> Div {
    let count = self.assets.rows.len();
    let searching = !self.asset_search.read(cx).text().is_empty();
    div()
      .flex_1()
      .min_h(px(0.))
      .flex()
      .flex_col()
      .bg(rgb(PANEL))
      .child(
        div()
          .h(px(39.))
          .flex_none()
          .flex()
          .items_center()
          .gap_1()
          .px_2()
          .child(
            div()
              .flex_1()
              .min_w(px(0.))
              .child(self.asset_search.clone()),
          )
          .when(searching, |row| {
            row.child(
              action(
                self,
                "assets-clear",
                Icon::Close,
                "Clear media search    Esc",
                false,
              )
              .w(px(22.))
              .on_click(cx.listener(|v, _, w, cx| v.clear_asset_search(w, cx))),
            )
          })
          .child(
            div()
              .text_size(px(11.))
              .text_color(rgb(MUTED))
              .child(count.to_string()),
          ),
      )
      .child(self.input_rows(cx))
  }

  pub(in crate::review) fn asset_pool(&self, width: u16, cx: &Context<Self>) -> Div {
    div()
      .flex_none()
      .w(px(f32::from(width)))
      .flex()
      .flex_col()
      .border_r_1()
      .border_color(rgb(BASE))
      .capture_any_mouse_down(cx.listener(|v, _, _, cx| v.select_pane(Pane::Source, cx)))
      .child(
        section_header("Images & Audio")
          .px_2()
          .gap_1()
          .child(self.input_actions(cx)),
      )
      .child(self.input_list(cx))
  }

  pub(in crate::review) fn asset_browser(&self, cx: &Context<Self>) -> Stateful<Div> {
    let name = self
      .assets
      .selected()
      .map_or("Preview", |a| &a.file_name)
      .to_owned();
    div()
      .id("asset-browser")
      .track_focus(&self.focus)
      .key_context("MediaInputs")
      .on_action(cx.listener(|v, _: &FocusSearch, w, cx| v.focus_search(w, cx)))
      .on_key_down(cx.listener(|v, e: &gpui::KeyDownEvent, w, cx| {
        v.asset_key(e, w, cx);
      }))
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
          .child(self.close_assets_button(false, cx))
          .child("Images & Audio")
          .child(div().flex_1())
          .when(self.can_dock_assets(), |bar| {
            bar.child(self.input_layout_button(Layout::Dock, cx))
          })
          .child(self.input_actions(cx)),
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
              .flex()
              .flex_col()
              .child(self.input_list(cx)),
          )
          .child(
            div()
              .flex_1()
              .min_w(px(0.))
              .flex()
              .flex_col()
              .bg(rgb(BASE))
              .capture_any_mouse_down(cx.listener(|v, _, w, cx| v.focus_player(w, cx)))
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
              .child(self.input_preview(px(480.), cx))
              .child(self.input_footer(px(480.), cx)),
          ),
      )
  }
}
