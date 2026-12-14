//! The sequence list is indexed by placement. The library list is indexed
//! by source, so a clip can appear in several shots without being duplicated.
use super::*;
use gpui::{ObjectFit, img};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum Scope {
  #[default]
  InCut,
  All,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum PoolMode {
  #[default]
  Grid,
  List,
}

impl PoolMode {
  fn columns(self) -> usize {
    match self {
      Self::Grid => 2,
      Self::List => 1,
    }
  }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::review) struct PoolFocus {
  mode: PoolMode,
  scope: Scope,
  row: Option<usize>,
}

// Source metadata stays fixed for a library generation. Reuse the result
// during playback, even when the visible placement changes every frame.
pub(super) struct SourceMatches {
  generation: u64,
  query: String,
  rows: Rc<Vec<usize>>,
}

// Keep placement indices intact when searching. Unless a query is active,
// even a large library can be addressed directly by the virtual list.
pub(in crate::review) struct PoolRows {
  count: usize,
  hits: Option<Rc<Vec<usize>>>,
}

impl PoolRows {
  pub(in crate::review) fn len(&self) -> usize {
    self.hits.as_deref().map_or(self.count, Vec::len)
  }

  pub(in crate::review) fn get(&self, index: usize) -> Option<usize> {
    match &self.hits {
      Some(rows) => rows.get(index).copied(),
      None => (index < self.count).then_some(index),
    }
  }

  fn position(&self, row: usize) -> Option<usize> {
    match &self.hits {
      Some(rows) => rows.binary_search(&row).ok(),
      None => self.get(row),
    }
  }
}

fn mode_icon(grid: bool, active: bool) -> Div {
  let color = if active { ACCENT } else { MUTED };
  let block = |width, height| {
    div()
      .w(px(width))
      .h(px(height))
      .bg(rgb(color))
      .rounded(px(0.7))
  };
  div()
    .flex()
    .flex_col()
    .gap(px(2.))
    .children((0..if grid { 2 } else { 3 }).map(|_| {
      div().flex().gap(px(2.)).when_else(
        grid,
        |row| row.child(block(6., 5.)).child(block(6., 5.)),
        |row| row.child(block(2., 2.)).child(block(10., 2.)),
      )
    }))
}

impl Review {
  pub(in crate::review) fn panel_buttons(
    &self,
    pool: bool,
    inspector: bool,
    compact: bool,
    cx: &Context<Self>,
  ) -> Div {
    let toggle = |id: &'static str, label: &'static str, left: bool, active: bool| {
      let color = if active { ACCENT } else { MUTED };
      let icon = div()
        .flex_none()
        .flex()
        .items_center()
        .p(px(2.))
        .w(px(17.))
        .h(px(13.))
        .rounded(px(2.))
        .border_1()
        .border_color(rgb(color))
        .when(!left, |d| d.justify_end())
        .child(div().h_full().w(px(4.)).bg(rgb(color)));
      div()
        .id(id)
        .flex()
        .flex_none()
        .h(px(26.))
        .px(px(7.))
        .gap(px(6.))
        .items_center()
        .rounded(px(3.))
        .cursor_pointer()
        .text_color(rgb(if active { TEXT } else { MUTED }))
        .when(active, |d| d.bg(rgb(RAISED)))
        .hover(|s| s.bg(rgb(BORDER)))
        .child(icon)
        .when(!compact, |d| d.child(label))
        .tooltip(hint(format!(
          "{} {label}",
          if active { "Hide" } else { "Show" }
        )))
        .on_click(cx.listener(move |v, _, w, cx| {
          v.set_panels(left.then_some(!active), (!left).then_some(!active));
          v.focus_player(w, cx);
          cx.notify();
        }))
    };
    div()
      .flex()
      .gap_1()
      .flex_none()
      .child(toggle("sequence-sources", "Media Pool", true, pool))
      .child(toggle("sequence-inspector", "Inspector", false, inspector))
  }

  pub(in crate::review) fn clear_pool_search(
    &mut self,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    self.pool_search.update(cx, |input, cx| input.clear(cx));
    self.studio.pool_focus.set(None);
    self.focus_player(window, cx);
    cx.notify();
  }

  pub(in crate::review) fn pool_rows(&self, cx: &App) -> PoolRows {
    let query = self.pool_search.read(cx).query().trim().to_lowercase();
    let used = self.studio.scope == Scope::InCut;
    let count = if used {
      self.visible.len()
    } else {
      self.library.clips.len()
    };
    let hits = (!query.is_empty()).then(|| {
      if !used
        && let Some(cached) = self.studio.source_matches.borrow().as_ref()
        && cached.generation == self.load_generation
        && cached.query == query
      {
        return cached.rows.clone();
      }
      let terms: Vec<_> = query.split_whitespace().collect();
      let rows = Rc::new(
        (0..count)
          .filter(|&row| {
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
          })
          .collect::<Vec<_>>(),
      );
      if !used {
        self.studio.source_matches.replace(Some(SourceMatches {
          generation: self.load_generation,
          query,
          rows: rows.clone(),
        }));
      }
      rows
    });
    PoolRows { count, hits }
  }

  pub(in crate::review) fn sequence_library(&self, cx: &Context<Self>) -> Div {
    let mode = self.studio.pool_mode;
    let scope = self.studio.scope;
    let rows = self.pool_rows(cx);
    let columns = mode.columns();
    let selected = match scope {
      Scope::InCut => self.current_row(),
      Scope::All => self.selected.map(|key| self.tape.placements.source(key)),
    };
    let focus = PoolFocus {
      mode,
      scope,
      row: selected.and_then(|row| rows.position(row)),
    };
    // Track changes of selection, never snap back while scrolling at a fixed time.
    if self.studio.pool_focus.replace(Some(focus)) != Some(focus) {
      self
        .studio
        .pool_scroll
        .scroll_to_item_strict(focus.row.unwrap_or(0) / columns, ScrollStrategy::Center);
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
                state.pool_item(row, scope, mode, window, cx, &entity)
              }))
          })
          .collect()
      },
    )
    .track_scroll(&self.studio.pool_scroll)
    .flex_1()
    .min_h(px(0.));
    let searching = !self.pool_search.read(cx).text().is_empty();
    let tab = |id: &'static str, label: &'static str, value, total: usize| {
      let number = if searching && value == scope {
        format!("{count}/{total}")
      } else {
        total.to_string()
      };
      tab_button(id, format!("{label}   {number}"), value == scope)
        .flex_1()
        .h(px(29.))
        .text_size(px(11.))
        .on_click(cx.listener(move |v, _, w, cx| {
          v.studio.scope = value;
          v.focus_player(w, cx);
          cx.notify();
        }))
    };
    let switch = |id: &'static str, title: &'static str, value| {
      let active = mode == value;
      div()
        .id(id)
        .flex_none()
        .w(px(28.))
        .h(px(24.))
        .flex()
        .justify_center()
        .items_center()
        .rounded(px(3.))
        .when(active, |b| b.bg(rgb(BASE)))
        .child(mode_icon(value == PoolMode::Grid, active))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(BORDER)))
        .tooltip(hint(title))
        .on_click(cx.listener(move |v, _, w, cx| {
          v.studio.pool_mode = value;
          v.focus_player(w, cx);
          cx.notify();
        }))
    };
    div()
      .flex_none()
      .w(px(LIBRARY_WIDTH))
      .flex()
      .flex_col()
      .bg(rgb(PANEL))
      .border_r_1()
      .border_color(rgb(BASE))
      .child(
        section_header("Media Pool").child(
          div()
            .flex()
            .gap_1()
            .child(switch("pool-grid", "Thumbnail view", PoolMode::Grid))
            .child(switch("pool-list", "List view", PoolMode::List)),
        ),
      )
      .child(
        div()
          .flex()
          .flex_none()
          .px_1()
          .items_center()
          .child(tab("in-cut", "In cut", Scope::InCut, self.visible.len()))
          .child(tab(
            "all-sources",
            "All",
            Scope::All,
            self.library.clips.len(),
          )),
      )
      .child(
        div()
          .flex_none()
          .flex()
          .h(px(39.))
          .px_2()
          .gap_1()
          .items_center()
          .child(div().flex_1().min_w(px(0.)).child(self.pool_search.clone()))
          .when(searching, |bar| {
            bar.child(
              button("clear-pool-search", "×", false)
                .flex_none()
                .tooltip(hint("Clear search    Esc"))
                .on_click(cx.listener(|v, _, w, cx| v.clear_pool_search(w, cx))),
            )
          }),
      )
      .when_else(
        count == 0,
        |panel| {
          panel.child(
            div()
              .px_3()
              .py_2()
              .text_color(rgb(MUTED))
              .child(if scope == Scope::InCut {
                "No matching shots in this cut"
              } else {
                "No matching clips"
              }),
          )
        },
        |panel| panel.child(list),
      )
  }

  fn pool_item(
    &self,
    row: usize,
    scope: Scope,
    mode: PoolMode,
    window: &Window,
    cx: &App,
    entity: &Entity<Self>,
  ) -> Option<Stateful<Div>> {
    let (key, index) = match scope {
      Scope::InCut => {
        let key = *self.visible.get(row)?;
        (Some(key), self.tape.placements.source(key))
      }
      Scope::All => (None, row),
    };
    let clip = self.library.clips.get(index)?;
    let (title, range, duration, selected) = if let Some(key) = key {
      let timing = self.tape.timing();
      (
        self.shot_id(key).to_owned(),
        self.tape.shot_range(row)?,
        timing.end_ms(row) - timing.start_ms(row),
        self.selected == Some(key),
      )
    } else {
      (
        format!("#{:03}", index + 1),
        clip.start_ms..clip.end_ms,
        clip.end_ms - clip.start_ms,
        self
          .selected
          .is_some_and(|k| self.tape.placements.source(k) == index),
      )
    };
    let source_time = format_time(range.start);
    let picture = self
      .thumbnails
      .poster(self.source_dir.as_deref(), clip, range, window, cx);
    let duration = format!("{:.1}s", duration as f64 / 1000.);
    let action = if key.is_some() {
      "Seek to shot"
    } else {
      "Open in Library"
    };
    let grid = mode == PoolMode::Grid;
    let weak = entity.downgrade();
    let thumbnail = div()
      .relative()
      .flex_none()
      .w(px(if grid { 102. } else { 78. }))
      .h(px(if grid { 58. } else { 44. }))
      .overflow_hidden()
      .bg(rgb(BASE))
      .when_some(picture, |d, p| {
        d.child(img(p).size_full().object_fit(ObjectFit::Cover))
      })
      .when(grid, |d| {
        d.child(
          div()
            .absolute()
            .right(px(2.))
            .bottom(px(2.))
            .px_1()
            .bg(gpui::rgba(0x0b0c0ecd))
            .text_size(px(10.))
            .child(duration.clone()),
        )
        .when(selected, |d| {
          d.child(
            div()
              .absolute()
              .inset_0()
              .border_2()
              .border_color(rgb(ACCENT)),
          )
        })
      });
    let name = div()
      .flex_1()
      .min_w(px(0.))
      .truncate()
      .text_color(rgb(if selected { ACCENT } else { TEXT }))
      .child(title);
    let mut item = div()
      .id(("sequence-clip", row))
      .flex_none()
      .overflow_hidden()
      .flex()
      .items_center()
      .cursor_pointer()
      .text_size(px(11.))
      .bg(rgb(if selected && !grid { SELECTED } else { PANEL }))
      .hover(|s| s.bg(rgb(RAISED)))
      .tooltip(hint(format!(
        "{action}  ·  {source_time}\n{}",
        clip.source_file
      )));
    item = if grid {
      item
        .w(px((LIBRARY_WIDTH - 1.) / 2.))
        .h(px(86.))
        .pt(px(4.))
        .gap(px(2.))
        .flex_col()
        .child(thumbnail)
        .child(
          div()
            .w(px(102.))
            .flex()
            .items_center()
            .gap_1()
            .child(name)
            .when(key.is_none(), |d| {
              d.child(
                div()
                  .text_color(rgb(MUTED))
                  .text_size(px(10.))
                  .child(format!("{} / 5", clip.image_quality.score)),
              )
            }),
        )
    } else {
      item
        .w_full()
        .h(px(63.))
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
            .child(div().w_full().truncate().child(clip.description.clone()))
            .child(
              div()
                .truncate()
                .text_color(rgb(MUTED))
                .text_size(px(10.))
                .child(format!("{} / 5    {source_time}", clip.image_quality.score)),
            ),
        )
    };
    Some(item.on_click(move |_, w, cx| {
      let _ = weak.update(cx, |v, cx| {
        if v.preview.is_none() || v.tape.dragging() || v.scrub.is_some() || v.notes.composing() {
          return;
        }
        if key.is_some() {
          if v.visible.get(row).copied() != key {
            return;
          }
          v.seek_tape(v.tape.timing().join_ms(row), 0., cx);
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
  fn filtered_grid_keeps_shot_indices_and_handles_an_odd_final_row() {
    let rows = PoolRows {
      count: 27,
      hits: Some(Rc::new(vec![2, 10, 26])),
    };
    assert_eq!(rows.len().div_ceil(PoolMode::Grid.columns()), 2);
    assert_eq!(rows.position(26), Some(2));
    assert_eq!(rows.get(2), Some(26));
    assert_eq!(rows.get(3), None);
    assert_eq!(rows.position(0), None);
    let all = PoolRows {
      count: 27,
      hits: None,
    };
    assert_eq!(all.position(26), Some(26));
    assert_eq!(all.get(27), None);
  }
}
