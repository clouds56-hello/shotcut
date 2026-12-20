//! The normal list shares space with the selected layer. Expand it to
//! examine many simultaneous inputs without hiding the timeline.
use super::*;
use crate::review::scene::view::{info, layer_color, line};

const LAYER_ROW: f32 = 26.;
const HEADER: f32 = 34.;

enum Space {
  Rows(usize),
  Full(Pixels),
}

fn compact_layer_rows(room: Pixels) -> usize {
  // Retain the two headers, source controls and several property rows.
  let available = f32::from(room);
  let budget = (available - 205.).min(available * 0.48);
  ((budget / LAYER_ROW) as usize).clamp(1, 10)
}

// Keep full rows on screen wherever possible. Keep a useful hit area in
// short inspectors, and cap roomy lists so adjacent items stay close.
fn expanded_rows(room: Pixels, count: usize) -> (usize, usize) {
  let space = (f32::from(room) - HEADER).max(0.) as usize;
  let height = (space / count.max(1)).clamp(24, 48);
  ((space / height).max(1).min(count), height)
}

impl Review {
  pub(in crate::review) fn layer_inspector(&self, height: Pixels, cx: &Context<Self>) -> Div {
    let compact = self.timeline_collapsed();
    let budget = self.tape.layers.panel_room.clone();
    let target = move |room| {
      if compact {
        return compact_layer_rows(room);
      }
      let limit = if height < px(610.) {
        2
      } else if height < px(790.) {
        3
      } else {
        5
      };
      // Reserve the stack title, source heading and one complete property.
      let usable = f32::from(room) - HEADER - 2. * 28.;
      ((usable / LAYER_ROW) as usize).clamp(1, limit)
    };
    // A timeline toggle can expose hundreds of pixels in one frame. Never
    // inherit a row budget from the other layout while waiting for prepaint.
    let room = budget
      .get()
      .filter(|(mode, _)| *mode == compact)
      .map(|(_, room)| room)
      .unwrap_or(height - px(110.));
    let lines = target(room);
    let content = if self.tape.layers.stack_expanded {
      let empty = Stage::default();
      let stage = self.tape.recipe.scene.as_deref().unwrap_or(&empty);
      self
        .stack_view(
          stage,
          self.scene_target().unwrap_or(""),
          Space::Full(room),
          cx,
        )
        .text_size(px(12.))
        .text_color(rgb(TEXT))
    } else if let Some(selected) = self.scene_target() {
      self.scene_panel(selected, lines, cx)
    } else {
      self.scene_gap_panel(lines, cx)
    };
    // Notes, history, and the export bar can all change the available space
    // without a window resize. Measure the outer panel so the number of rows
    // cannot affect its own budget.
    div()
      .relative()
      .flex_1()
      .min_h(px(0.))
      .flex()
      .flex_col()
      .overflow_hidden()
      .child(content)
      .child(
        canvas(
          |_, _, _| (),
          move |bounds, (), window, _| {
            let next = (compact, bounds.size.height.floor());
            if budget.replace(Some(next)) != Some(next) {
              window.on_next_frame(|window, _| window.refresh());
            }
          },
        )
        .absolute()
        .inset_0()
        .size_full(),
      )
  }

  pub(in crate::review::scene) fn scene_stack(
    &self,
    stage: &Stage,
    selected: &str,
    max_lines: usize,
    cx: &Context<Self>,
  ) -> Div {
    self.stack_view(stage, selected, Space::Rows(max_lines), cx)
  }

  fn stack_view(&self, stage: &Stage, selected: &str, space: Space, cx: &Context<Self>) -> Div {
    let state = &self.tape.layers;
    let all = state.show_all;
    let expanded = matches!(space, Space::Full(_));
    let at = self.scene_time();
    let filter = self.layer_filter();
    let rows = monitored_rows(stage, at, all, filter);
    let n = rows
      .iter()
      .filter(|r| r.active && !r.hidden && !r.behind)
      .count();
    let label = if all {
      format!("All · {}", rows.len())
    } else if n != rows.len() {
      format!("Layers · {n}/{}", rows.len())
    } else {
      format!("Layers · {n}")
    };
    let switch = icon_button(
      "scene-index",
      Icon::List,
      all,
      if all {
        "Show only layers at the playhead"
      } else {
        "Show all placements, including other times"
      },
    );
    let header = line()
      .h(px(HEADER))
      .child(
        measured(
          self,
          "scene-back",
          icon_button("scene-back", Icon::Back, false, "Return to V1 inspector"),
        )
        .on_click(cx.listener(|v, _, _, cx| v.exit_scene_panel(cx))),
      )
      .child(info(label).id("scene-stack-count").tooltip(hint(if all {
        "All placements in track order".to_string()
      } else {
        format!("{n} visible of {} layers at the playhead", rows.len())
      })))
      .child(
        measured(
          self,
          "scene-stack-size",
          icon_button(
            "scene-stack-size",
            if expanded {
              Icon::CollapseVertical
            } else {
              Icon::GripHorizontal
            },
            expanded,
            if expanded {
              "Show layer properties below the list"
            } else {
              "Expand the layer list to fill the Inspector"
            },
          ),
        )
        .on_click(cx.listener(|v, _, w, cx| {
          let s = &mut v.tape.layers;
          s.stack_expanded = !s.stack_expanded;
          s.reveal.set(None);
          v.focus_player(w, cx);
          cx.notify()
        })),
      )
      .children(self.pick_button(cx))
      .child(
        measured(self, "scene-index", switch).on_click(cx.listener(|v, _, _, cx| {
          v.tape.layers.show_all = !v.tape.layers.show_all;
          v.tape.layers.reveal.set(None);
          cx.notify()
        })),
      )
      .child(
        measured(
          self,
          "scene-camera",
          icon_button(
            "scene-camera",
            Icon::Camera,
            selected == "camera",
            "Inspect scene camera",
          ),
        )
        .on_click(cx.listener(|v, _, w, cx| v.select_layer("camera".into(), w, cx))),
      );
    let (lines, row_height) = match space {
      Space::Rows(n) => (rows.len().min(n), LAYER_ROW as usize),
      Space::Full(room) => expanded_rows(room, rows.len()),
    };
    let height = row_height as f32;
    let target = rows
      .iter()
      .position(|r| r.id() == selected)
      .map(|i| (i, lines, row_height));
    if state.reveal.replace(target) != target
      && let Some((i, ..)) = target
    {
      state.list.scroll_to_item(i)
    }
    let mut stack = div()
      .id("layer-list")
      .flex_none()
      .when(expanded, |d| d.min_h(px(0.)).flex_1())
      .when(!expanded, |d| d.h(px(height * lines as f32)))
      .overflow_y_scroll()
      .track_scroll(&state.list)
      .bg(rgb(BASE));
    for (i, row) in rows.iter().enumerate() {
      let id = row.id().to_owned();
      let mut color = ACCENT;
      let mut hidden = filter.track_hidden("primary", stage.primary.hidden);
      let mut muted = false;
      let mut seek = None;
      let mut timing = String::new();
      let (label, tip) = if let Some((t, p)) = row.layer {
        color = layer_color(p);
        hidden = filter.placement_hidden(p);
        muted = filter.track_hidden(&t.id, t.hidden);
        if !row.active {
          seek = Some(p.start_ms)
        }
        if all {
          timing = format_time(p.start_ms)
        } else if let Source::Sequence { snapshot } = &p.source {
          timing = format!("r{}", snapshot.revision)
        } else if p.surface.world {
          timing = format!("Z {:+.2}", p.surface.pose_at(at - p.start_ms).z)
        }
        let title = self.layer_title(t, p);
        let tip = format!(
          "V{}  ·  {title}\n{} · {} – {}",
          row.number,
          self.layer_tip(p),
          format_time(p.start_ms),
          format_time(p.end_ms)
        );
        (title.to_string(), tip)
      } else {
        timing = "All shots".into();
        let scope = "Inspect V1 across the entire timeline";
        self.primary_clip().map_or_else(
          || ("Primary".to_owned(), scope.to_owned()),
          |clip| {
            (
              clip.recording_name().to_owned(),
              format!("{scope}\n{}", clip.input_tip()),
            )
          },
        )
      };
      let track_action = self.track_visibility_action(i, row, cx);
      if muted && track_action.is_none() {
        timing = "Track off".into()
      } else if row.hidden && !hidden && !muted {
        timing = "0%".into()
      }
      if row.behind && !row.hidden {
        timing = "Behind".into()
      }
      let reachable = seek.is_none_or(|ms| ms < self.tape.duration());
      if !reachable {
        timing = "Past end".into();
      }
      let tint = if row.hidden || row.behind || !row.active {
        MUTED
      } else {
        color
      };
      let miniature = (!all)
        .then(|| self.stack_input(row, height, &label, cx))
        .flatten();
      let visit = id.clone();
      let button = div()
        .id(("scene-item", i))
        .role(gpui::Role::Button)
        .aria_label(tip.clone())
        .tooltip(hint(tip))
        .flex()
        .flex_1()
        .min_w(px(0.))
        .gap_1()
        .items_center()
        .when(reachable, |b| b.cursor_pointer())
        .h_full()
        .child(
          div()
            .text_size(px(10.))
            .w(px(21.))
            .text_color(rgb(tint))
            .child(format!("V{}", row.number)),
        )
        .child(labels::input_caption(label).flex_1().text_color(rgb(
          if row.hidden || row.behind || !row.active {
            MUTED
          } else {
            TEXT
          },
        )))
        .child(
          div()
            .flex_none()
            .text_size(px(10.))
            .text_color(rgb(tint))
            .child(timing),
        )
        .when(reachable, |b| {
          b.on_click(cx.listener(move |v, _, w, cx| {
            if let Some(at) = seek {
              v.seek_tape(at, 0., cx)
            }
            v.select_layer(visit.clone(), w, cx)
          }))
        });
      let button = if i == 0 {
        measured(self, "scene-first", button)
      } else {
        button
      };
      let button = if row.number == 1 {
        measured(self, "scene-v1", button)
      } else {
        button
      };
      stack = stack.child(
        line()
          .h(px(height))
          .pl(px(3.))
          .gap(px(3.))
          .border_l_2()
          .border_color(rgb(if row.active && !row.hidden && !row.behind {
            color
          } else {
            BASE
          }))
          .hover(|d| d.bg(rgb(RAISED)))
          .when(id == selected, |r| r.bg(rgb(SELECTED)))
          .child(self.scene_eye(i, row, stage, cx))
          .children(miniature)
          .child(button)
          .children(track_action),
      );
    }
    div()
      .relative()
      .flex_none()
      .when(expanded, |d| d.flex().flex_col().flex_1().min_h(px(0.)))
      .child(header)
      .child(stack)
      .child(workspace::scroll_indicator(&state.list))
  }
}

impl Review {
  // A miniature compares just this input, leaving the stack open so
  // adjacent pictures can be compared without chasing a moving list.
  fn stack_input(
    &self,
    row: &Row<'_>,
    height: f32,
    label: &str,
    cx: &Context<Self>,
  ) -> Option<Stateful<Div>> {
    let at = self.scene_time();
    let (source, track) = match row.layer {
      Some((track, p)) => (
        studio::PictureSource::Placement(row.number, p.id.clone()),
        track.id.clone(),
      ),
      None => (
        studio::PictureSource::Primary(self.monitor_point()?.1.row),
        "primary".to_owned(),
      ),
    };
    let active = self.layer_comparison() == Some(&track)
      && !self.tape.layers.contribution
      && self.tape.layers.pin_preview.is_none();
    let action = if active {
      "Close input comparison"
    } else {
      "Compare input with Program"
    };
    let description = format!("{action}  ·  V{}  ·  {label}", row.number);
    let h = height - 6.;
    let w = (h * 16. / 9.).round().min(60.);
    let id = row.id().to_owned();
    let token = self.tape.picture_token().clone();
    let mut preview = div()
      .id(("layer-preview", row.number))
      .role(gpui::Role::Button)
      .aria_label(description.clone())
      .cursor_pointer()
      .flex_none()
      .flex()
      .items_center()
      .justify_center()
      .bg(rgb(BASE))
      .w(px(w + 2.))
      .h(px(h + 2.))
      .border_1()
      .border_color(rgb(if active { ACCENT } else { BORDER }))
      .hover(|b| b.border_color(rgb(ACCENT)));
    preview = if self.transport_rate() == 0. && !self.tape.dragging() && self.scrub.is_none() {
      let guard = token.clone();
      let picture = studio::InputPicture::new(at, source, cx, move |v| {
        v.inspecting_layers()
          && v.scene_time() == at
          && !v.tape.layers.show_all
          && std::sync::Arc::ptr_eq(&guard, v.tape.picture_token())
      });
      preview
        .tooltip(picture.hint(format!(
          "{description}\nInput at {} · Before placement",
          format_time(at)
        )))
        .child(picture.tile(w, h))
    } else {
      preview
        .tooltip(hint(description))
        .child(Icon::Compare.glyph(if active { ACCENT } else { MUTED }))
    };
    #[cfg(feature = "visual-tests")]
    let preview = preview
      .relative()
      .child(self.measure_monitor(&format!("scene-picture-v{}", row.number)));
    Some(preview.on_click(cx.listener(move |v, _, w, cx| {
      if !std::sync::Arc::ptr_eq(&token, v.tape.picture_token()) || !v.inspecting_layers() {
        return;
      }
      if active {
        v.compare_layer(None, cx);
      } else {
        let state = &mut v.tape.layers;
        state.select(id.clone());
        state.contribution = false;
        v.compare_layer(Some(track.clone()), cx);
      }
      v.focus_player(w, cx);
      cx.notify();
    })))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn full_stack_keeps_all_ten_inputs_in_an_ordinary_panel() {
    assert_eq!(expanded_rows(px(300.), 10), (10, 26));
    assert_eq!(expanded_rows(px(274.), 10), (10, 24));
    assert_eq!(expanded_rows(px(700.), 10), (10, 48));
    assert_eq!(expanded_rows(px(100.), 300), (2, 24));
    assert_eq!(expanded_rows(px(42.), 1), (1, 24));
  }
}
