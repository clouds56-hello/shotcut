//! The sequence pool can browse whole recordings without borrowing the
//! Files page's filter, marks, selection, or player.
use super::*;

impl Review {
  pub(in crate::review) fn filter_pool_recording(
    &mut self,
    recording: Option<String>,
    cx: &mut Context<Self>,
  ) {
    self.clear_skim(cx);
    self.studio.lookup = None;
    if recording.is_some() {
      self.studio.set_pool_scope(Scope::All);
      if self.studio.pool_mode == PoolMode::Index {
        self.studio.pool_mode = PoolMode::Grid;
      }
      self.pool_search.update(cx, |field, cx| field.clear(cx));
    }
    self.studio.pool_recording = recording;
    self.studio.pool_focus.set(None);
    cx.notify();
  }

  pub(super) fn recording_filter(&self, cx: &Context<Self>) -> Option<Div> {
    let name = self.studio.pool_recording.as_ref()?;
    let clear = icon_button(
      "clear-pool-recording",
      Icon::Close,
      false,
      "Remove recording filter",
    )
    .size(px(21.))
    .on_click(cx.listener(|v, _, w, cx| {
      v.filter_pool_recording(None, cx);
      v.focus_player(w, cx);
    }));
    #[cfg(feature = "visual-tests")]
    let clear = clear.child(self.measure_monitor("clear-pool-recording"));
    Some(
      div()
        .flex_none()
        .flex()
        .items_center()
        .mx_1()
        .mb_1()
        .pl_1()
        .gap_1()
        .rounded(px(3.))
        .bg(rgb(SELECTED))
        .text_color(rgb(ACCENT))
        .text_size(px(11.))
        .child(Icon::MatchFile.glyph(ACCENT).size(px(14.)))
        .child(
          source_label(name)
            .id("pool-filter-label")
            .flex_1()
            .tooltip(hint(name.clone())),
        )
        .child(clear),
    )
  }

  pub(super) fn recording_matches(&self, row: usize, terms: &[&str]) -> bool {
    let Some(file) = self.files.recording(row) else {
      return false;
    };
    let name = file.name.to_lowercase();
    // A file with no clips is searchable by name. For a description match,
    // all terms must occur in the name or in the same saved clip.
    let matches = |text: &str| {
      terms
        .iter()
        .all(|term| name.contains(term) || text.contains(term))
    };
    matches("")
      || file
        .clips
        .iter()
        .any(|&index| matches(&self.search_index[index]))
  }

  pub(super) fn recording_item(
    &self,
    row: usize,
    layout: PoolGrid,
    window: &Window,
    cx: &App,
    entity: &Entity<Self>,
  ) -> Option<Stateful<Div>> {
    let file = self.files.recording(row)?;
    let path = file.path.as_deref();
    let info = path.and_then(|path| self.thumbnails.file_info(path));
    let duration = info.map(files::duration_label);
    let count = files::count_label(file.clips.len());
    let size = files::size_label(file);
    let selected = if self.source_viewer_visible() {
      self.source_viewer_selected(PoolItem::File(row))
    } else {
      self.pool_selection(Scope::Files) == Some(row)
    };
    let action = if self.source_viewer_visible() {
      "Load recording in Source"
    } else if self
      .current()
      .is_some_and(|clip| clip.recording_name() == file.name)
    {
      "Match frame in Files"
    } else {
      "Open recording in Files"
    };
    let tip = format!(
      "{action}    {}\n{count}   ·   {size}\nOption-click to load in Source",
      file.name
    );
    let item = PoolItem::File(row);
    let image = self
      .skim
      .pool_preview(item)
      .map(|f| f.image.clone())
      .or_else(|| {
        path.and_then(|p| {
          self
            .thumbnails
            .file_poster(p, None, layout.picture_width(), window, cx)
        })
      });
    let weak = entity.downgrade();
    let source = file.name.clone();
    let clip_count = |grid: bool| {
      let action = format!("Show {count} from {source} in the Media Pool");
      let badge = div()
        .id(("pool-clips", row))
        .flex_none()
        .text_size(px(10.))
        .text_color(rgb(if file.clips.is_empty() { MUTED } else { ACCENT }))
        .child(count.clone())
        .when(grid, |d| {
          d.absolute()
            .left(px(2.))
            .top(px(2.))
            .px_1()
            .py(px(1.))
            .bg(gpui::rgba(0x0b0c0ecd))
        });
      if file.clips.is_empty() {
        return badge;
      }
      #[cfg(feature = "visual-tests")]
      let badge = badge.child(self.measure_file_button(control::FileButton::PoolClips, row));
      let weak = weak.clone();
      let source = source.clone();
      let hover = weak.clone();
      badge
        .role(gpui::Role::Button)
        .aria_label(action.clone())
        .tooltip(hint(action))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(SELECTED)).text_color(rgb(TEXT)))
        .on_mouse_move(move |_, _, cx| {
          cx.stop_propagation();
          let _ = hover.update(cx, |v, cx| {
            if v.skim_on(item) && !v.skim.pinned() {
              v.clear_skim(cx);
            }
          });
        })
        .on_click(move |_, w, cx| {
          cx.stop_propagation();
          let _ = weak.update(cx, |v, cx| {
            if v.preview.is_some()
              && v.studio.scope == Scope::Files
              && v.files.find(&source) == Some(row)
            {
              if let Some(clip) = v.found_clip_in_file(row) {
                let result = v.reveal_pool_clip(clip, Destination::Clips, cx);
                v.finish_navigation(result, w, cx);
                return;
              }
              v.filter_pool_recording(Some(source.clone()), cx);
              v.focus_player(w, cx);
            }
          });
        })
    };
    let content = div()
      .when_some(image, |d, frame| d.child(fitted_frame(frame)))
      .when(path.is_none(), |d| {
        d.flex()
          .items_center()
          .justify_center()
          .text_color(rgb(MUTED))
          .child("Offline")
      })
      .when(layout.is_grid, |d| d.child(clip_count(true)));
    let picture = self.pool_thumbnail(
      item,
      layout.thumbnail(content, duration.as_deref(), selected),
      entity,
    );
    // In list view the row center can fall on the clip count. Exercise
    // the picture and count independently at every panel width.
    #[cfg(feature = "visual-tests")]
    let picture = picture.child(self.measure_file_button(control::FileButton::PoolRecording, row));
    let label = source_label(&file.name).text_color(rgb(if selected { ACCENT } else { TEXT }));
    let item = div()
      .id(("pool-recording", row))
      .role(gpui::Role::Button)
      .aria_label(tip.clone())
      .when(!self.skim_on(item), |d| d.tooltip(hint(tip)))
      .flex_none()
      .flex()
      .overflow_hidden()
      .cursor_pointer()
      .h(px(layout.row_height()))
      .text_size(px(11.))
      .bg(rgb(if selected && !layout.is_grid {
        SELECTED
      } else {
        PANEL
      }))
      .hover(|s| s.bg(rgb(RAISED)));
    let item = if layout.is_grid {
      item
        .flex_col()
        .items_center()
        .w(px(layout.tile_width()))
        .pt(px(4.))
        .gap(px(2.))
        .child(picture)
        .child(label.w(px(layout.picture_width())))
    } else {
      item
        .w_full()
        .items_center()
        .px_2()
        .gap_2()
        .border_l_2()
        .border_color(rgb(if selected { ACCENT } else { PANEL }))
        .child(picture)
        .child(
          div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .child(label.w_full())
            .child(
              div()
                .flex()
                .items_center()
                .justify_between()
                .gap_1()
                .child(clip_count(false))
                .children(duration),
            )
            .child(div().text_color(rgb(MUTED)).text_size(px(10.)).child(size)),
        )
    };
    Some(item.on_click(move |event, w, cx| {
      let _ = weak.update(cx, |view, cx| {
        if view.preview.is_none()
          || view.studio.scope != Scope::Files
          || view.files.find(&source) != Some(row)
        {
          return;
        }
        let result =
          if event.modifiers().alt || view.source_viewer_visible() && !event.modifiers().shift {
            view.load_source_viewer(PoolItem::File(row), None, w, cx)
          } else if view
            .current()
            .is_some_and(|clip| clip.recording_name() == source)
          {
            view.match_file(cx)
          } else {
            view.open_files(Some((row, None)), cx)
          };
        view.finish_navigation(result, w, cx);
      });
    }))
  }
}
