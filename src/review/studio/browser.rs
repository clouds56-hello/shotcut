//! Keep placements, saved clips and whole recordings in separate row spaces.
//! A repeated shot never duplicates a clip or a file in its own tab.
mod agent;
mod find;
mod index;
mod layers;
mod menu;
mod program;
mod recordings;
mod skimming;
use super::*;
pub(in crate::review) use agent::PoolRequest;
pub(super) use find::Lookup;
pub(in crate::review) use find::{Destination, SavedBoard};
pub(in crate::review) use index::IndexFilter;
pub(super) use layers::LayerSources;
pub(super) use menu::SourceMenu;
pub(in crate::review) use program::Filter as ShotFilter;
pub(super) use program::{Board, Outline};
pub(in crate::review) use skimming::PoolItem;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum Scope {
  #[default]
  InCut,
  Program,
  Layers,
  All,
  Files,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum PoolMode {
  #[default]
  Grid,
  List,
  Index,
}

impl PoolMode {
  pub(in crate::review) fn columns(self, width: u16, preferred: grid::Columns) -> usize {
    match self {
      Self::Grid => preferred.resolved(grid::Pool::Library, width),
      Self::List | Self::Index => 1,
    }
  }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PoolGrid {
  board: bool,
  is_grid: bool,
  width: u16,
  columns: usize,
}

impl PoolGrid {
  fn tile_width(self) -> f32 {
    f32::from(self.width - 1) / self.columns as f32
  }

  fn picture_width(self) -> f32 {
    if !self.is_grid {
      78.
    } else {
      self.tile_width() - 11.
    }
  }

  fn picture_height(self) -> f32 {
    (self.picture_width() * 9. / 16.).ceil()
  }

  fn thumbnail(self, content: Div, duration: Option<&str>, selected: bool) -> Div {
    content
      .relative()
      .flex_none()
      .w(px(self.picture_width()))
      .h(px(self.picture_height()))
      .overflow_hidden()
      .bg(rgb(BASE))
      .when(self.is_grid, |d| {
        d.when_some(duration, |d, label| {
          d.child(
            div()
              .absolute()
              .right(px(2.))
              .bottom(px(2.))
              .px_1()
              .bg(gpui::rgba(0x0b0c0ecd))
              .text_size(px(10.))
              .child(label.to_owned()),
          )
        })
        .when(selected, |d| {
          d.child(
            div()
              .absolute()
              .inset_0()
              .border_2()
              .border_color(rgb(ACCENT)),
          )
        })
      })
  }

  fn row_height(self) -> f32 {
    if self.board {
      self.picture_height() + 45.
    } else if !self.is_grid {
      63.
    } else {
      self.picture_height() + 28.
    }
  }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::review) struct PoolFocus {
  grid: PoolGrid,
  count: usize,
  scope: Scope,
  row: Option<usize>,
}

// Library rows stay stable until reload. Invalidate a cached search when
// a newly authored clip is appended during playback.
pub(super) struct SourceMatches {
  scope: Scope,
  recording: Option<String>,
  clip_count: usize,
  generation: u64,
  count: usize,
  query: String,
  filtered_board: bool,
  picture: Option<std::sync::Arc<()>>,
  rows: Rc<Vec<usize>>,
  program: std::collections::BTreeMap<usize, program::Match>,
}

impl Studio {
  pub(in crate::review) fn pool_offset(&self) -> Pixels {
    self.pool_scroll.0.borrow().base_handle.offset().y
  }

  pub(in crate::review) fn invalidate_pool_sources(&mut self) {
    self.source_matches.take();
    self.outline.take();
    self.layer_sources.take();
    self.lookup = None;
    self.source_menu = None;
    self.pool_recording = None;
    self.pool_focus.set(None);
  }

  pub(in crate::review) fn set_pool_scope(&mut self, scope: Scope) {
    if self.lookup.is_some() {
      self.pool_focus.set(None);
    }
    self.lookup = None;
    if scope != Scope::All {
      self.pool_recording = None;
    }
    self.scope = scope;
  }

  pub(in crate::review) fn set_pool_mode(&mut self, mode: PoolMode) {
    if mode == PoolMode::Index {
      self.lookup = None;
    }
    self.pool_mode = mode;
  }
}

impl Review {
  pub(in crate::review) fn clear_pool_search(
    &mut self,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    self.clear_skim(cx);
    self.pool_search.update(cx, |input, cx| input.clear(cx));
    self.studio.pool_focus.set(None);
    self.focus_player(window, cx);
    cx.notify();
  }

  pub(in crate::review) fn pool_rows(&self, cx: &App) -> PoolRows {
    let query = self.pool_search.read(cx).query().trim().to_lowercase();
    let scope = self.studio.scope;
    let used = scope == Scope::InCut;
    let clip_count = self.library.clips.len();
    let count = match scope {
      Scope::InCut | Scope::Program => self.visible.len(),
      Scope::Layers => return self.layer_pool_rows(&query),
      Scope::All => clip_count,
      Scope::Files => self.files.count(),
    };
    let recording = &self.studio.pool_recording;
    let hits = (recording.is_some() || !query.is_empty() || self.shots_filtered()).then(|| {
      if !used
        && let Some(cached) = self.studio.source_matches.borrow().as_ref()
        && cached.scope == scope
        && cached.recording == *recording
        && cached.clip_count == clip_count
        && cached.generation == self.load_generation
        && cached.count == count
        && cached.query == query
        && cached.filtered_board == self.shots_filtered()
        && cached
          .picture
          .as_ref()
          .is_none_or(|token| std::sync::Arc::ptr_eq(token, self.tape.picture_token()))
      {
        return cached.rows.clone();
      }
      let terms: Vec<_> = query.split_whitespace().collect();
      let mut program = std::collections::BTreeMap::new();
      let matches = |&row: &usize| {
        if terms.is_empty() {
          return true;
        }

        if scope == Scope::Files {
          return self.recording_matches(row, &terms);
        }
        let (index, label) = if used {
          let key = self.visible[row];
          (
            self.tape.placements.source(key),
            self.shot_id(key).to_lowercase(),
          )
        } else {
          (row, format!("#{:03}", row + 1))
        };
        terms
          .iter()
          .all(|term| label.contains(term) || self.search_index[index].contains(term))
      };
      let rows = Rc::new(if scope == Scope::Program {
        self.program_rows(&query, &mut program)
      } else if let Some(name) = recording {
        self
          .files
          .find(name)
          .and_then(|i| self.files.recording(i))
          .into_iter()
          .flat_map(|file| file.clips.iter().copied())
          .filter(matches)
          .collect::<Vec<_>>()
      } else {
        (0..count).filter(matches).collect()
      });
      if !used {
        self.studio.source_matches.replace(Some(SourceMatches {
          scope,
          recording: recording.clone(),
          clip_count,
          generation: self.load_generation,
          count,
          query,
          filtered_board: self.shots_filtered(),
          picture: (scope == Scope::Program).then(|| self.tape.picture_token().clone()),
          rows: rows.clone(),
          program,
        }));
      }
      rows
    });
    PoolRows {
      count,
      source_order: recording.is_some(),
      hits,
    }
  }

  pub(in crate::review) fn drawn_library_rows(&self, width: u16) -> Option<grid::Visible> {
    let pool = &self.studio;
    let focus = pool.pool_focus.get()?;
    let grid = focus.grid;
    if self.preview.is_none()
      || width == 0
      || width != grid.width
      || focus.scope != pool.scope
      || pool.pool_mode == PoolMode::Index
      || grid.is_grid != (pool.pool_mode == PoolMode::Grid)
      || grid.board != self.showing_storyboard()
      || grid.columns != self.shot_pool_columns(width)
    {
      return None;
    }
    grid::Visible::read(
      &pool.pool_scroll,
      grid.columns,
      grid.row_height(),
      focus.count,
    )
  }

  pub(in crate::review) fn sequence_library(&self, width: u16, cx: &mut Context<Self>) -> Div {
    let mode = self.studio.pool_mode;
    let placeholder = match (mode, self.studio.index_filter) {
      (PoolMode::Index, IndexFilter::Reused) => "Find reused footage    ⌘F",
      (PoolMode::Index, IndexFilter::Markers) => "Find markers    ⌘F",
      (PoolMode::Index, IndexFilter::Transitions) => "Find transitions    ⌘F",
      (PoolMode::Index, _) => "Find edits    ⌘F",
      _ if self.studio.scope == Scope::Layers => "Find layers    ⌘F",
      _ if self.studio.scope == Scope::Program => "Find shots or layers    ⌘F",
      _ => "Search Media Pool    ⌘F",
    };
    self
      .pool_search
      .update(cx, |input, cx| input.set_placeholder(placeholder, cx));
    if mode == PoolMode::Index {
      self.studio.pool_focus.set(None);
      return self.index_panel(width, cx);
    }
    self.studio.index_focus.set(None);
    let scope = self.studio.scope;
    let columns = mode.columns(width, self.studio.grid_columns);
    let grid = PoolGrid {
      board: false,
      is_grid: mode == PoolMode::Grid,
      width,
      columns,
    };
    let (count, list) = self.picture_rows(grid, cx);
    let searching = !self.pool_search.read(cx).text().is_empty();
    let layer_count = self
      .tape
      .recipe
      .scene
      .as_deref()
      .map_or(0, |s| s.entries().count());
    let composed = layer_count > 0 || scope == Scope::Layers;
    let tab = |id: &'static str, label: &'static str, value, total: usize| {
      let filtered = (searching || self.studio.pool_recording.is_some() || self.browsing_layers())
        && value == scope;
      let number = if filtered {
        format!("{count}/{total}")
      } else {
        total.to_string()
      };
      let title = format!("{label}  {number}");
      let tip = match value {
        Scope::InCut => format!("{number} shots on V1"),
        Scope::Program => format!("{number} Program shots"),
        Scope::Layers => format!("{number} layer placements above V1, including hidden inputs"),
        Scope::All => format!("{number} saved clips"),
        Scope::Files => format!("{number} complete recordings, including files without clips"),
      };
      // Keep the number of results even when the full fraction would
      // crowd a narrow tab. The tooltip always includes the total.
      let short = format!("{label} {}", if filtered { count } else { total });
      let capacity = usize::from(width.saturating_sub(50)) / if composed { 23 } else { 20 };
      // Four tabs share the header in a composition. "Layers" is
      // wider than the other labels, especially with a result count.
      let capacity = capacity.saturating_sub(usize::from(value == Scope::Layers));
      let caption = if title.len() <= capacity {
        title.clone()
      } else if short.len() <= capacity + usize::from(!composed) {
        short
      } else {
        label.to_owned()
      };
      let button = tab_button(id, caption, value == scope)
        .text_ellipsis()
        .min_w(px(0.))
        .role(gpui::Role::Button)
        .aria_label(title)
        .tooltip(hint(tip))
        .px(px(2.))
        .flex_1()
        .h(px(29.))
        .text_size(px(11.))
        .on_click(cx.listener(move |v, _, w, cx| {
          v.clear_skim(cx);
          v.studio.set_pool_scope(value);
          v.focus_player(w, cx);
          cx.notify();
        }));
      #[cfg(feature = "visual-tests")]
      let button = button.child(self.measure_monitor(id));
      button
    };
    let program = self.program_tab(count, searching, cx);
    let tabs = div()
      .flex()
      .flex_none()
      .px_1()
      .items_center()
      .child(program)
      .child(tab(
        "in-cut",
        if composed { "V1" } else { "In cut" },
        Scope::InCut,
        self.visible.len(),
      ))
      .when(composed, |d| {
        d.child(tab("pool-layers", "Layers", Scope::Layers, layer_count))
      })
      .child(tab(
        "all-sources",
        "Clips",
        Scope::All,
        self.library.clips.len(),
      ))
      .child(tab("pool-files", "Files", Scope::Files, self.files.count()));
    self
      .pool_panel(width, tabs, cx)
      .children(
        self
          .found_source_bar(count, cx)
          .or_else(|| self.recording_filter(cx)),
      )
      .when_else(
        count == 0,
        |panel| {
          panel.child(
            div()
              .px_3()
              .py_2()
              .text_color(rgb(MUTED))
              .child(match scope {
                Scope::InCut => "No matching shots in this cut",
                Scope::Program => "No matching Program shots",
                Scope::Layers if layer_count == 0 => "This cut only has V1 shots",
                Scope::Layers => "No matching layer placements",
                Scope::All => "No matching clips",
                Scope::Files => "No matching recordings",
              }),
          )
        },
        |panel| panel.child(list),
      )
  }

  fn picture_rows(&self, grid: PoolGrid, cx: &Context<Self>) -> (usize, Div) {
    let scope = self.studio.scope;
    let columns = grid.columns;
    let rows = self.pool_rows(cx);
    let selected = self.pool_selection(scope);
    let focus = PoolFocus {
      grid,
      count: rows.len(),
      scope,
      row: selected.and_then(|row| rows.position(row)),
    };
    let previous = self.studio.pool_focus.replace(Some(focus));
    let scroll = &self.studio.pool_scroll;
    if let Some(old) = previous
      && old.row == focus.row
      && old.scope == scope
    {
      if (old.grid.columns != columns || old.grid.row_height() != grid.row_height())
        && let Some(visible) =
          grid::Visible::read(scroll, old.grid.columns, old.grid.row_height(), rows.len())
      {
        // Keep the current result in view when changing between list
        // and grid too. A manual scroll away still anchors the first row.
        if grid.board && !old.grid.board {
          scroll.scroll_to_item_strict(focus.row.unwrap_or(0) / columns, ScrollStrategy::Top);
        } else {
          visible.restore(scroll, columns, focus.row);
        }
      }
    } else {
      let strategy = if grid.board {
        ScrollStrategy::Top
      } else {
        ScrollStrategy::Center
      };
      scroll.scroll_to_item_strict(focus.row.unwrap_or(0) / columns, strategy);
    }
    let entity = cx.entity();
    let count = rows.len();
    let list = uniform_list(
      ("pool-rows", columns),
      count.div_ceil(columns),
      move |range, window, cx| {
        let state = entity.read(cx);
        range
          .map(|line| {
            let start = line * columns;
            div()
              .flex()
              .w_full()
              .children((start..start + columns).filter_map(|index| {
                let row = rows.get(index)?;
                state.pool_item(row, scope, grid, window, cx, &entity)
              }))
          })
          .collect()
      },
    )
    .track_scroll(&self.studio.pool_scroll)
    .flex_1()
    .min_h(px(0.));
    (
      count,
      div().flex().flex_col().flex_1().min_h(px(0.)).child(list),
    )
  }

  fn pool_panel(&self, width: u16, tabs: Div, cx: &Context<Self>) -> Div {
    let mode = self.studio.pool_mode;
    let searching = !self.pool_search.read(cx).text().is_empty();
    let title = if mode == PoolMode::Index {
      "Edit Index"
    } else if self.studio.scope == Scope::Program {
      "Program"
    } else {
      "Media Pool"
    };
    let inline = mode == PoolMode::Grid && grid::Pool::Library.fits_header(width);
    let badge = self.media_pool_origin().and_then(|origin| {
      let label = origin.badge()?;
      let tip = origin.tip();
      Some(
        div()
          .id("pool-origin")
          .aria_label(tip.clone())
          .tooltip(hint(tip))
          .text_size(px(11.))
          .text_color(rgb(origin.color))
          .flex_none()
          .child(label),
      )
    });
    let available = width.saturating_sub(if inline { 134 } else { 0 });
    let compact = badge.is_some() && available < 242;
    let title = match (title, compact) {
      ("Media Pool", true) => "Pool",
      ("Edit Index", true) => "Index",
      _ => title,
    };
    let count = self
      .studio
      .pool_focus
      .get()
      .filter(|f| {
        mode != PoolMode::Index
          && f.scope == Scope::Program
          && available >= if badge.is_some() { 260 } else { 210 }
      })
      .map(|f| {
        if badge.is_some() {
          format!("· {}", f.count)
        } else {
          f.count.to_string()
        }
      });
    let switch = |id: &'static str, title: &'static str, value| {
      let active = mode == value;
      let button = icon_button(
        id,
        match value {
          PoolMode::Grid => Icon::Grid,
          PoolMode::List => Icon::List,
          PoolMode::Index => Icon::EditIndex,
        },
        active,
        title,
      )
      .when(compact, |b| b.w(px(26.)));
      #[cfg(feature = "visual-tests")]
      let button = button.child(self.measure_monitor(id));
      button.on_click(cx.listener(move |v, _, w, cx| {
        v.clear_skim(cx);
        v.studio.set_pool_mode(value);
        v.focus_player(w, cx);
        cx.notify();
      }))
    };
    div()
      .flex_none()
      .w(px(f32::from(width)))
      .flex()
      .flex_col()
      .bg(rgb(PANEL))
      .border_r_1()
      .border_color(rgb(BASE))
      .child(
        section_header_row()
          .px_2()
          .gap_1()
          .child(
            div()
              .flex()
              .flex_1()
              .min_w(px(0.))
              .items_center()
              .gap_1()
              .child(
                div()
                  .min_w(px(0.))
                  .truncate()
                  .when(compact, |d| d.text_size(px(11.)))
                  .font_weight(gpui::FontWeight::SEMIBOLD)
                  .child(title),
              )
              .children(badge)
              .when_some(count, |d, n| {
                d.child(
                  div()
                    .min_w(px(0.))
                    .truncate()
                    .text_size(px(11.))
                    .text_color(rgb(MUTED))
                    .child(n),
                )
              }),
          )
          .child(
            div()
              .flex()
              .gap_1()
              .when(inline, |d| {
                d.child(self.grid_control(grid::Pool::Library, width, cx))
              })
              .child(switch("pool-grid", "Thumbnail view", PoolMode::Grid))
              .child(switch("pool-list", "List view", PoolMode::List))
              .child(switch("pool-index", "Edit Index", PoolMode::Index)),
          ),
      )
      .child(tabs)
      .child(
        div()
          .flex_none()
          .flex()
          .h(px(39.))
          .px_2()
          .gap_1()
          .items_center()
          .child(div().flex_1().min_w(px(0.)).child(self.pool_search.clone()))
          .when(
            mode != PoolMode::Index && !matches!(self.studio.scope, Scope::Layers | Scope::Program),
            |bar| {
              let skim = icon_button(
                "pool-skim",
                Icon::Skim,
                !self.skim.disabled,
                "Preview sources across thumbnails    S",
              )
              .on_click(cx.listener(|v, _, w, cx| v.toggle_skim(w, cx)));
              #[cfg(feature = "visual-tests")]
              let skim = skim.child(self.measure_monitor("pool-skim"));
              bar.child(skim)
            },
          )
          .when(searching, |bar| {
            bar.child(
              icon_button(
                "clear-pool-search",
                Icon::Close,
                false,
                "Clear search    Esc",
              )
              .on_click(cx.listener(|v, _, w, cx| v.clear_pool_search(w, cx))),
            )
          }),
      )
      .when(
        mode == PoolMode::Grid && !grid::Pool::Library.fits_header(width),
        |d| d.child(self.grid_control(grid::Pool::Library, width, cx)),
      )
  }

  fn pool_item(
    &self,
    row: usize,
    scope: Scope,
    layout: PoolGrid,
    window: &Window,
    cx: &App,
    entity: &Entity<Self>,
  ) -> Option<Stateful<Div>> {
    let (key, index) = match scope {
      Scope::InCut => {
        let key = *self.visible.get(row)?;
        (Some(key), self.tape.placements.source(key))
      }
      Scope::Program => return self.program_pool_item(row, layout, cx, entity),
      Scope::Layers => return self.layer_pool_item(row, layout, window, cx, entity),
      Scope::All => (None, row),
      Scope::Files => return self.recording_item(row, layout, window, cx, entity),
    };
    let clip = self.library.clips.get(index)?;
    let image = clip.image_sha256.is_some();
    let still_source = key.is_none() && image;
    let quality = clip.reviewed_quality();
    let (title, range, duration, selected) = if let Some(key) = key {
      let timing = self.tape.timing();
      (
        self.shot_id(key).to_owned(),
        self.tape.shot_range(row)?,
        timing.body_duration(row),
        self.selected == Some(key),
      )
    } else {
      (
        if image {
          clip.source_file.clone()
        } else {
          format!("#{:03}", index + 1)
        },
        clip.start_ms..clip.end_ms,
        clip.end_ms - clip.start_ms,
        if self.source_viewer_visible() && self.studio.lookup.is_none() {
          self.source_viewer_selected(PoolItem::Clip(index))
        } else {
          self.pool_selection(Scope::All) == Some(index)
        },
      )
    };
    let usage = (scope == Scope::All).then(|| self.library_uses.label(clip));
    let source_time = format_time(range.start);
    let item = if key.is_some() {
      PoolItem::Shot { row, index }
    } else {
      PoolItem::Clip(index)
    };
    let picture = self
      .skim
      .pool_preview(item)
      .map(|p| p.image.clone())
      .or_else(|| {
        self.thumbnails.grid_poster(
          self.source_dir.as_deref(),
          clip,
          range,
          layout.picture_width(),
          window,
          cx,
        )
      });
    let duration = if still_source {
      "Still".to_string()
    } else {
      format!("{:.1}s", duration as f64 / 1000.)
    };
    let action = if key.is_some() {
      "Seek to shot"
    } else if self.source_viewer_visible() {
      "Load in Source"
    } else {
      "Open in Clips"
    };
    let grid = layout.is_grid;
    let weak = entity.downgrade();
    let content = div()
      .when_some(picture, |d, p| d.child(fitted_frame(p)))
      .when(scope == Scope::All, |d| {
        d.children(
          self
            .library_uses
            .thumbnail(clip, layout.picture_width(), true),
        )
      });
    let thumbnail = self.pool_thumbnail(
      item,
      layout.thumbnail(content, Some(&duration), selected),
      entity,
    );
    let name = div()
      .flex_1()
      .min_w(px(0.))
      .truncate()
      .text_ellipsis_middle()
      .text_color(rgb(if selected { ACCENT } else { TEXT }))
      .child(title.clone());
    let mut item = div()
      .id(("sequence-clip", row))
      .role(gpui::Role::Button)
      .aria_label(format!("{action}  ·  {title}"))
      .flex_none()
      .overflow_hidden()
      .flex()
      .items_center()
      .cursor_pointer()
      .text_size(px(11.))
      .bg(rgb(if selected && !grid { SELECTED } else { PANEL }))
      .hover(|s| s.bg(rgb(RAISED)))
      .when(!self.skim_on(item), |d| {
        d.tooltip(hint(format!(
          "{action}  ·  {title}  ·  {source_time}\n{}{}\nOption-click to load in Source",
          clip.recording_tip(),
          usage
            .map(|label| format!("  ·  {label}"))
            .unwrap_or_default()
        )))
      });
    item =
      if grid {
        item
          .w(px(layout.tile_width()))
          .h(px(layout.row_height()))
          .pt(px(4.))
          .gap(px(2.))
          .flex_col()
          .child(thumbnail)
          .child(
            div()
              .w(px(layout.picture_width()))
              .flex()
              .items_center()
              .gap_1()
              .child(name)
              .when_some(quality.filter(|_| key.is_none()), |d, q| {
                d.child(
                  div()
                    .text_color(rgb(MUTED))
                    .text_size(px(10.))
                    .child(format!("{} / 5", q.score)),
                )
              }),
          )
      } else {
        item
          .w_full()
          .h(px(layout.row_height()))
          .px_2()
          .gap_2()
          .border_l_2()
          .border_color(rgb(if selected { ACCENT } else { PANEL }))
          .child(thumbnail)
          .child(
            div()
              .flex_1()
              .min_w(px(0.))
              .flex()
              .flex_col()
              .child(
                div()
                  .flex()
                  .items_center()
                  .gap_1()
                  .child(name)
                  .child(div().flex_none().text_color(rgb(MUTED)).child(duration)),
              )
              .child(div().w_full().truncate().child(
                if still_source && clip.description == title {
                  format!("#{:03}   ·   Still image", index + 1)
                } else {
                  clip.description.clone()
                },
              ))
              .child(
                div()
                  .flex()
                  .gap_2()
                  .text_color(rgb(MUTED))
                  .text_size(px(10.))
                  .child(div().flex_none().child(
                    quality.map_or_else(|| "Unrated".to_owned(), |q| format!("{} / 5", q.score)),
                  ))
                  .when(!image, |d| d.child(source_time))
                  .when(layout.width >= 315 && !image, |d| {
                    d.child(source_label(clip.recording_name()).flex_1())
                  }),
              ),
          )
      };
    Some(item.on_click(move |event, w, cx| {
      let _ = weak.update(cx, |v, cx| {
        if v.preview.is_none() || v.tape.dragging() || v.scrub.is_some() || v.notes.composing() {
          return;
        }
        if key.is_some() && v.visible.get(row).copied() != key {
          return;
        }
        if event.modifiers().alt
          || key.is_none() && v.source_viewer_visible() && !event.modifiers().shift
        {
          let at = key
            .and_then(|_| v.tape.shot_range(row))
            .map(|range| range.start);
          let result = v.load_source_viewer(PoolItem::Clip(index), at, w, cx);
          v.finish_navigation(result, w, cx);
          return;
        }
        if key.is_some() {
          v.select_timeline(cx);
          let time = v.tape.timing().join_ms(row);
          v.follow_shot_side(row, time);
          v.seek_tape(time, 0., cx);
        } else if let Err(e) = v.open_library_clip(index, v.library.clips[index].start_ms, cx) {
          v.studio.error = Some(e);
          cx.notify();
        }
        v.focus_player(w, cx);
      });
    }))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_recording_keeps_source_order_when_clip_ids_arrive_out_of_order() {
    let rows = PoolRows {
      count: 17,
      source_order: true,
      hits: Some(Rc::new(vec![15, 12, 2, 9])),
    };
    for (position, clip) in [15, 12, 2, 9].into_iter().enumerate() {
      assert_eq!(rows.get(position), Some(clip));
      assert_eq!(rows.position(clip), Some(position));
    }
    assert_eq!(rows.position(1), None);
  }

  #[test]
  fn thumbnails_reflow_with_the_available_width() {
    for (width, expected) in [(200, 2), (227, 2), (345, 3), (445, 4), (640, 6)] {
      let columns = PoolMode::Grid.columns(width, grid::Columns::default());
      assert_eq!(columns, expected);
      assert_eq!(PoolMode::List.columns(width, grid::Columns::default()), 1);
      let grid = PoolGrid {
        board: false,
        is_grid: true,
        width,
        columns,
      };
      assert!(grid.picture_width() >= 80.);
      assert_eq!(
        grid.picture_height(),
        (grid.picture_width() * 9. / 16.).ceil()
      );
    }
  }

  #[test]
  fn filtered_grid_keeps_shot_indices_and_handles_an_odd_final_row() {
    let rows = PoolRows {
      count: 27,
      source_order: false,
      hits: Some(Rc::new(vec![2, 10, 26])),
    };
    assert_eq!(
      rows
        .len()
        .div_ceil(PoolMode::Grid.columns(227, grid::Columns::default())),
      2
    );
    assert_eq!(rows.position(26), Some(2));
    assert_eq!(rows.get(2), Some(26));
    assert_eq!(rows.get(3), None);
    assert_eq!(rows.position(0), None);
    let all = PoolRows {
      count: 27,
      source_order: false,
      hits: None,
    };
    assert_eq!(all.position(26), Some(26));
    assert_eq!(all.get(27), None);
  }
}
