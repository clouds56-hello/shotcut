use super::layers::measured;
use super::view::{layer_color, source_label};
use super::*;

const ROW: f32 = 20.;

fn capacity(height: Pixels) -> usize {
  if height < px(680.) {
    3
  } else if height < px(790.) {
    4
  } else {
    6
  }
}

// Anchor the view on a deliberate selection or on the smallest band that
// shows the active tracks. Keep the track order and leave manual scrolling
// alone between changes in that band.
fn band(stage: &Stage, at: u64, selected: Option<&str>, max: usize) -> (usize, usize, usize) {
  let mut first = usize::MAX;
  let mut last = 0;
  let mut focus = None;
  for (i, t) in stage.tracks.iter().rev().enumerate() {
    if selected == Some(&t.id) {
      focus = Some(i)
    }
    if let Some(p) = t.at(at)
      && !t.hidden
      && !p.surface.hidden
      && p.surface.pose_at(at - p.start_ms).opacity > 0.
    {
      first = first.min(i);
      last = last.max(i);
    }
  }
  if first == usize::MAX {
    first = focus.unwrap_or(0);
    last = first
  }
  let anchor = focus.unwrap_or(first);
  let centered = anchor.saturating_sub(max / 2);
  let start = if (first..=last).contains(&anchor) {
    // Keep useful neighbors in the window when the selected picture is
    // at the edge of the active stack and another row would be empty.
    centered.clamp(first, first.max(last.saturating_sub(max - 1)))
  } else {
    centered
  };
  (
    start.min(stage.tracks.len().saturating_sub(max)),
    first,
    last,
  )
}

impl Review {
  pub(in crate::review) fn layer_height(&self, height: Pixels) -> f32 {
    if self.preview.is_none() || self.comparing_versions() {
      return 0.;
    }
    self
      .tape
      .recipe
      .scene
      .as_ref()
      .map_or(0., |s| s.tracks.len().min(capacity(height)) as f32 * ROW)
  }

  pub(in crate::review) fn scene_lanes(
    &self,
    gutter: f32,
    width: f32,
    screen: Pixels,
    cx: &Context<Self>,
  ) -> Option<Div> {
    let stage = self.tape.recipe.scene.as_deref()?;
    let height = self.layer_height(screen);
    if height == 0. {
      return None;
    }
    let viewport = self.projected_viewport();
    let pos = self.scene_time();
    let pixel = |ms| (viewport.fraction(ms) as f32 * width).round();
    let cue = self.revision_layer();
    let selected = self.scene_target().or_else(|| cue.and_then(|(_, p)| p));
    let state = &self.tape.layers;
    let selected_track = self
      .inspected_track()
      .map(|t| t.id.as_str())
      .or_else(|| cue.map(|(t, _)| t));
    let band = band(stage, pos, selected_track, capacity(screen));
    if state.band.replace(Some(band)) != Some(band) {
      state.lanes.scroll_to_top_of_item(band.0);
    }
    let mut lanes = div()
      .id("scene-tracks")
      .flex_none()
      .h(px(height))
      .overflow_y_scroll()
      .track_scroll(&state.lanes)
      .text_size(px(11.));
    for (i, t) in stage.tracks.iter().enumerate().rev() {
      let mut row = div()
        .id(("scene-row", i))
        .h(px(ROW))
        .flex_none()
        .flex()
        .items_center()
        .border_b_1()
        .border_color(rgb(BASE));
      let track = t.id.clone();
      let hidden = t.hidden;
      let toggle = icon_button(
        ("scene-visible", i),
        if hidden { Icon::Hidden } else { Icon::Original },
        false,
        if hidden { "Show track" } else { "Hide track" },
      )
      .w(px(22.))
      .h(px(20.))
      .when(!self.can_trim() || self.comparison.active(), |b| {
        b.opacity(0.45).cursor_default()
      })
      .when(self.can_trim() && !self.comparison.active(), |b| {
        b.on_click(cx.listener(move |v, _, _, cx| {
          v.scene_change(
            Change::Track {
              id: track.clone(),
              name: None,
              hidden: Some(!hidden),
            },
            cx,
          )
        }))
      });
      let active = t
        .at(self.scene_time())
        .filter(|p| !t.hidden && !p.surface.hidden);
      let toggle = if i == 0 {
        measured(self, "scene-track-eye", toggle)
      } else {
        toggle
      };
      let label = if t.name.is_empty() {
        t.id.clone()
      } else {
        t.name.clone()
      };
      let header = self.track_destination(t, i, &label, cx);
      row = row.child(
        div()
          .when(selected_track == Some(&t.id), |b| b.bg(rgb(SELECTED)))
          .h_full()
          .flex()
          .items_center()
          .flex_none()
          .gap_1()
          .w(px(gutter))
          .pr_1()
          .text_color(rgb(active.map_or(MUTED, layer_color)))
          .child(toggle)
          .child(header),
      );
      let mut bars = div()
        .relative()
        .flex_1()
        .h_full()
        .overflow_hidden()
        .bg(rgb(0x111519));
      for (j, p) in t.placements.iter().enumerate() {
        if p.start_ms >= viewport.end() || p.end_ms <= viewport.start() {
          continue;
        }
        let left = pixel(p.start_ms.max(viewport.start()));
        let right = pixel(p.end_ms.min(viewport.end()));
        let selected = selected == Some(&p.id);
        let live = p.local(pos).is_some();
        let muted = t.hidden || p.surface.hidden;
        let asleep = live && p.surface.pose_at(pos - p.start_ms).opacity == 0.;
        let label = source_label(&p.source);
        let id = p.id.clone();
        let seek = (!live).then_some(p.start_ms);
        let caption = match &p.source {
          Source::Sequence { snapshot } => format!(
            "{}  ·  r{}",
            if t.name.is_empty() {
              &snapshot.sequence_id
            } else {
              &t.name
            },
            snapshot.revision
          ),
          Source::Animation { animation }
            if !t.name.is_empty() && t.placements.len() == 1 && t.name != animation.label =>
          {
            format!("{}  ·  {}", t.name, animation.label)
          }
          _ => label.clone(),
        };
        let tip = format!(
          "{} · {} – {}",
          label,
          format_time(p.start_ms),
          format_time(p.end_ms)
        );
        let bar = div()
          .id(("scene-span", i * 2048 + j))
          .role(gpui::Role::Button)
          .aria_label(tip.clone())
          .absolute()
          .left(px(left))
          .top(px(1.))
          .h(px(ROW - 2.))
          .w(px((right - left - 1.).max(2.)))
          .rounded(px(3.))
          .bg(rgb(layer_color(p)))
          .text_color(rgb(BASE))
          .overflow_hidden()
          .opacity(if muted || asleep {
            0.32
          } else if selected || live {
            1.
          } else {
            0.57
          })
          .when(selected, |b| b.border_1().border_color(rgb(TEXT)))
          .when(right - left > 34., |b| {
            b.child(div().px_1().truncate().child(caption))
          })
          .children(p.surface.keys.iter().filter_map(|k| {
            let ms = p.start_ms + k.time_ms;
            (viewport.contains(ms) && ms < p.end_ms).then(|| {
              div()
                .absolute()
                .left(px((pixel(ms) - left - 2.).max(0.)))
                .bottom(px(0.))
                .w(px(4.))
                .h(px(3.))
                .bg(rgb(BASE))
            })
          }))
          .tooltip(hint(tip))
          .when(!self.comparison.active(), |b| {
            b.cursor_pointer()
              .hover(|b| b.opacity(1.))
              .on_click(cx.listener(move |v, _, w, cx| {
                if let Some(at) = seek {
                  v.seek_tape(at, 0., cx)
                }
                v.select_layer(id.clone(), w, cx)
              }))
          });
        #[cfg(feature = "visual-tests")]
        let bar = match (i, live) {
          (0, true) => bar.child(self.measure_monitor("scene-track-first")),
          (1, true) => bar.child(self.measure_monitor("scene-track-second")),
          (_, true) if matches!(p.source, Source::Frames { .. }) => {
            bar.child(self.measure_monitor("scene-frames"))
          }
          _ => bar,
        };
        bars = bars.child(bar)
      }
      if viewport.contains(pos) {
        bars = bars.child(
          div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(pixel(pos)))
            .w(px(1.))
            .bg(rgb(PLAYHEAD)),
        )
      }
      lanes = lanes.child(row.child(bars));
    }
    Some(
      div()
        .relative()
        .flex_none()
        .h(px(height))
        .child(lanes)
        .child(workspace::scroll_indicator(&state.lanes)),
    )
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn a_small_view_keeps_active_neighbors_around_the_selected_row() {
    let mut stage = Stage::default();
    for i in 0..10 {
      let id = format!("picture-{i}");
      let p:Placement=serde_json::from_value(json!({"id":id,"start_ms":if i>=6{0}else{500},"end_ms":1000,"source":{"kind":"solid","color":[1,1,1,1]}})).unwrap();
      stage.tracks.push(Track {
        id: format!("track-{i}"),
        name: String::new(),
        hidden: false,
        placements: vec![p],
      })
    }
    assert_eq!(band(&stage, 100, Some("track-6"), 3), (1, 0, 3));
    assert_eq!(band(&stage, 100, Some("track-9"), 3), (0, 0, 3));
    assert_eq!(band(&stage, 600, Some("track-1"), 3), (7, 0, 9));
    // Keep the chosen track visible while its comparison crosses a gap.
    assert_eq!(band(&stage, 100, Some("track-1"), 3), (7, 0, 3));
  }
}
