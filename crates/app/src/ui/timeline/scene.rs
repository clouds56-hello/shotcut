//! Keep the lane names, preview switches and footage in one scroll area.
//! All visual positions are in sequence time, including the scene's keys.
use super::*;
use crate::timeline::{SceneLane, SceneLanes};
use review_core::{LayerInterval, LayerKeySource};

const ROLE: u32 = 0xd4acff;

/// Display only cues within this portion of the interval. At low zoom,
/// collapse repeated channels at a single position by type. Retiming is
/// a separate clock so it always has its own tick.
pub(super) fn marks(
  cell: Stateful<Div>,
  part: &LayerInterval,
  layout: Layout,
  total: f64,
  x: f32,
  width: f32,
  height: f32,
) -> Stateful<Div> {
  if width < 6. || height < 10. || (part.keys.is_empty() && part.bindings.is_empty()) {
    return cell;
  }
  let pos = |at: Time| layout.x((at.as_seconds() / total) as f32) - x - 1.;
  let inner = width - 2.;
  let mut rails = vec![];
  for cue in &part.bindings {
    let left = pos(cue.span.start).max(0.);
    let Ok(end) = cue.span.end() else {
      continue;
    };
    let right = pos(end).min(inner);
    if left < right {
      rails.push((left, right));
    }
  }
  let mut keys = vec![];
  let begin = part.keys.partition_point(|key| pos(key.at) < -2.);
  let mut last = [-10.; 3];
  for key in &part.keys[begin..] {
    let p = pos(key.at);
    if p > inner + 2. {
      break;
    }
    let kind = match key.source {
      LayerKeySource::Motion { .. } => 0,
      LayerKeySource::Control { .. }
      | LayerKeySource::Role { .. }
      | LayerKeySource::Morph { .. } => 1,
      LayerKeySource::Retime => 2,
    };
    if p - last[kind] < 4. && !key.terminal {
      continue;
    }
    if key.terminal && p == last[kind] {
      continue;
    }
    last[kind] = p;
    keys.push((p.clamp(0., inner), kind, key.terminal));
  }
  if keys.is_empty() && rails.is_empty() {
    return cell;
  }
  let strip = canvas(
    |_, _, _| (),
    move |bounds, _, w, _| {
      let pos = |x, y| bounds.origin + point(px(x), px(y));
      for (left, right) in rails {
        w.paint_quad(fill(
          Bounds::new(pos(left, 3.), size(px(right - left), px(1.5))),
          rgba(0xcc9fffb0),
        ));
      }
      for (x, kind, end) in keys {
        let (tint, mid) = match kind {
          0 => (MINT, 3.),
          1 => (ROLE, 4.),
          _ => (AMBER, 4.),
        };
        if end || kind == 2 {
          let left = if end { (x - 2.).max(0.) } else { x };
          w.paint_quad(fill(
            Bounds::new(
              pos(left, if end { 0. } else { 3. }),
              size(px(2.), px(if end { 7. } else { 4. })),
            ),
            rgb(tint),
          ));
        } else {
          let mut path = PathBuilder::fill();
          path.move_to(pos(x - 3., mid));
          path.line_to(pos(x, mid - 3.));
          path.line_to(pos(x + 3., mid));
          path.line_to(pos(x, mid + 3.));
          path.close();
          if let Ok(p) = path.build() {
            w.paint_path(p, rgb(tint));
          }
        }
      }
    },
  )
  .size_full();
  cell.child(
    div()
      .absolute()
      .bottom_0()
      .left_0()
      .w_full()
      .h(px(7.))
      .bg(rgba(0x0c1019ab))
      .child(strip),
  )
}

impl Review {
  pub(super) fn scene_lane_dimensions(&self) -> (f32, usize) {
    let sizes = self.layout.heights(&self.model);
    (sizes.scene, sizes.layers)
  }
}

impl Review {
  /// A shot can appear on both sides of a dissolve. Match the actual
  /// placement behind this row before revealing its layer.
  fn lane_target(
    &self,
    lanes: &SceneLanes,
    row: &SceneLane,
    route: Option<&review_core::Occurrence>,
    active: bool,
    at: Option<Time>,
  ) -> Action {
    let m = &self.model;
    let scene = &lanes.tracks.scene;
    let track = &lanes.tracks.layers[row.layer];
    let layer = Some(track.layer.clone());
    let inspected = m.inspected_cut();
    if m.inspected_scene() == Some(scene)
      && route.is_none_or(|r| inspected.is_some_and(|c| r.placement == c.placement))
    {
      return Action::LayerDetails {
        scene: scene.clone(),
        layer,
        placement: None,
      };
    }
    if let (Some(path), Some(time)) = (route, at)
      && path
        .shot
        .as_ref()
        .and_then(|id| m.project.shot(id).ok())
        .is_some_and(|s| s.source == *scene)
    {
      if active && m.overlap().is_some() {
        return Action::LayerDetails {
          scene: scene.clone(),
          layer,
          placement: Some(path.placement.clone()),
        };
      }
      return Action::Visit {
        scene_lanes: None,
        scene_branch: None,
        sequence: path.sequence.clone(),
        at: time,
        placement: Some(path.placement.clone()),
        layer,
        grade: None,
      };
    }
    let local = route
      .zip(at)
      .and_then(|(r, t)| r.input_timing(t).ok().flatten())
      .map(|t| t.input);
    Action::SelectSource {
      id: Some(scene.clone()),
      at: local,
      layer,
    }
  }

  fn scene_lane(&self, index: usize, lane_h: f32, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let Some(lanes) = m.scene_lanes.as_ref() else {
      return div();
    };
    let Some(line) = lanes.rows.get(index) else {
      return div();
    };
    let scene = &lanes.tracks.scene;
    let item = &lanes.tracks.layers[line.layer];
    let layout = self.layout;
    let next = line.intervals.partition_point(|s| s.end <= m.at);
    let chosen = line.intervals.get(next).or_else(|| line.intervals.last());
    let active = chosen.is_some_and(|s| s.start <= m.at && m.at < s.end);
    let at = chosen.map(|s| if active { m.at } else { s.start });
    let route = chosen
      .and_then(|s| s.interval)
      .map(|(_, i)| &lanes.tracks.routes[item.intervals[i].route]);
    let selected = m
      .selected_part()
      .is_some_and(|(s, id)| s == scene && id == &item.layer)
      && (!line.repeated
        || route.is_some_and(|r| {
          m.inspected_cut()
            .is_some_and(|c| r.placement == c.placement)
        }));
    let visible = m.visibility.mask(&m.project, scene).visible(&item.layer);
    let accent = if !item.visible || !visible {
      DIM
    } else if selected {
      MINT
    } else if active {
      TEXT
    } else {
      SOFT
    };
    let eye = if item.visible {
      let toggle = button(
        cx,
        ("scene-lane-eye", index),
        if visible { Icon::Eye } else { Icon::Hidden },
        format!(
          "{} {} in every preview of this scene",
          if visible { "Hide" } else { "Show" },
          item.layer
        ),
        !visible,
        Action::PreviewLayer {
          scope: LayerScope::Layer,
          owner: scene.clone(),
          layer: item.layer.clone(),
          mode: if visible {
            LayerMode::Hidden
          } else {
            LayerMode::Shown
          },
        },
      )
      .size(px(22.));
      self.trace_control(format!("lane-eye-{index}"), div().flex_none().child(toggle))
    } else {
      div().child(
        div()
          .id(("scene-authored-hidden", index))
          .flex()
          .flex_none()
          .items_center()
          .justify_center()
          .size(px(22.))
          .child(Icon::Hidden.draw(DIM, 14.))
          .tooltip(|_, cx| {
            cx.new(|_| icons::Tip("Hidden in the project".into()))
              .into()
          }),
      )
    };
    let target = self.lane_target(lanes, line, route, active, at);
    let mut help = format!(
      "Inspect {}   ·   {}   ·   {}",
      item.layer,
      item.texture.as_ref().unwrap_or(&item.source),
      count_label(line.intervals.len(), "appearance")
    );
    let mut label_text = column().w_full().child(strong(
      crate::model::part_label(&m.project, &item.layer, &item.source, item.name.as_deref()),
      accent,
      10.5,
    ));
    if line.repeated
      && let Some(route) = route
    {
      let label = if let Ok(placement) = m.project.placement(&route.sequence, &route.placement) {
        let number = m
          .cuts
          .partition_point(|cut| cut.span.start <= placement.span.start);
        help.push_str(&format!(
          "   ·   Shot {number:02}   ·   {}",
          m.label(&placement.shot)
        ));
        format!("Shot {number:02}")
      } else {
        route.placement.to_string()
      };
      label_text = label_text.child(txt(label, if selected { MINT } else { SOFT }, 10.));
    }
    let name = clickable(("scene-lane-name", index), help)
      .h(px(lane_h - 4.))
      .w_full()
      .overflow_hidden()
      .rounded(px(4.))
      .hover(|s| s.bg(rgb(HOVER)))
      .child(label_text)
      .on_click(cx.listener(move |v, _, w, c| {
        if matches!(target, Action::Visit { .. }) {
          v.show_inspector = true;
          v.panel = crate::review::Panel::Picture;
        }
        v.apply(target.clone(), w, c)
      }));
    let label = row()
      .flex_none()
      .w(px(layout.label))
      .pr(px(5.))
      .h(px(lane_h - 2.))
      .gap(px(3.))
      .rounded(px(4.))
      .when(selected, |b| b.bg(rgb(SELECTED)))
      .child(eye)
      .child(self.trace_control(
        format!("lane-name-{index}"),
        div().min_w_0().flex_1().child(name),
      ));
    let x0 = layout.origin();
    let strip = div()
      .relative()
      .flex_none()
      .w(px(layout.width))
      .h(px(lane_h))
      .overflow_hidden()
      .cursor_pointer()
      .child(self.input_lane(index, lane_h, &line.intervals))
      .child(
        div()
          .absolute()
          .left(px(layout.x(fraction(m))))
          .top_0()
          .bottom_0()
          .w(px(1.5))
          .bg(rgb(RED)),
      )
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, e: &gpui::MouseDownEvent, w, c| {
          v.start_scrub(e.position.x, x0, layout.scaled(), w, c);
        }),
      );
    row().h(px(lane_h)).child(label).child(strip)
  }

  pub(super) fn scene_rows(&self, height: f32, lane_h: f32, cx: &mut Context<Self>) -> Div {
    let count = self.model.scene_lanes.as_ref().map_or(0, |l| l.rows.len());
    let list = gpui::uniform_list(
      "timeline-scene",
      count,
      cx.processor(move |v, range: std::ops::Range<usize>, _, c| {
        range
          .map(|lane| v.scene_lane(lane, lane_h, c))
          .collect::<Vec<_>>()
      }),
    )
    .track_scroll(&self.scene_scroll)
    .w_full()
    .h(px(height))
    .flex_none();
    self.trace_control("timeline-scene", div().w_full().h(px(height)).child(list))
  }
}

impl Review {
  pub(in crate::ui) fn scene_button(
    &self,
    key: &'static str,
    scene: &Id,
    inspector: bool,
    cx: &mut Context<Self>,
  ) -> Div {
    let pinned = self
      .model
      .scene_lanes
      .as_ref()
      .is_some_and(|l| l.tracks.scene == *scene);
    let name = self
      .model
      .project
      .get(scene)
      .map(|entry| entry.name.as_str())
      .unwrap_or_else(|_| scene.as_str());
    let tip = if pinned {
      format!("Close {name} tracks and return to overlays")
    } else {
      format!("Pin {name} layers in the sequence timeline")
    };
    let image = if pinned && !inspector {
      Icon::Close
    } else {
      Icon::Layers
    };
    let toggle = button(
      cx,
      key,
      image,
      tip,
      pinned,
      Action::SceneLanes {
        scene: (!pinned).then(|| scene.clone()),
        branch: None,
      },
    )
    .size(px(if inspector { 22. } else { 24. }));
    self.trace_control(key, div().flex_none().child(toggle))
  }

  /// Restrict only the pinned timing rows. A view-only solo of the same
  /// subject belongs to the monitor and has its own exit.
  pub(in crate::ui) fn branch_button(
    &self,
    key: &'static str,
    scene: &Id,
    root: &Id,
    cx: &mut Context<Self>,
  ) -> Div {
    let m = &self.model;
    let active = m
      .scene_lanes
      .as_ref()
      .is_some_and(|l| l.tracks.scene == *scene && l.tracks.branch.as_ref() == Some(root));
    let name = crate::model::part_name(&m.project, scene, root);
    let label = if active {
      format!("Show all layers of {} on the timeline", m.label(scene))
    } else {
      format!("Show only the parts of {name} on the timeline    Keep the picture unchanged")
    };
    let control = button(
      cx,
      key,
      Icon::Filter,
      label,
      active,
      Action::SceneLanes {
        scene: Some(scene.clone()),
        branch: (!active).then(|| root.clone()),
      },
    )
    .size(px(23.));
    self.trace_control(key, div().flex_none().child(control))
  }

  pub(super) fn scene_header(&self, compact: bool, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let mut group = row().gap(px(4.)).flex_none();
    let pinned = m.scene_lanes.as_ref().map(|l| &l.tracks.scene);
    if let Some(lanes) = &m.scene_lanes {
      let scene = &lanes.tracks.scene;
      let title = m
        .project
        .get(scene)
        .map(|e| e.name.clone())
        .unwrap_or_else(|_| scene.to_string());
      if let Some(root) = &lanes.tracks.branch {
        let name = crate::model::part_name(&m.project, scene, root);
        let outside = lanes.selection_outside(m);
        let title = if compact {
          name
        } else {
          format!("{title} / {name}")
        };
        group = group
          .child(self.branch_button("scene-unfilter", scene, root, cx))
          .child(
            strong(title, if outside { AMBER } else { MINT }, 11.).max_w(px(if compact {
              95.
            } else {
              172.
            })),
          )
          .when(outside, |b| {
            b.child(
              txt(
                if compact {
                  "Outside"
                } else {
                  "Selection outside"
                },
                AMBER,
                10.5,
              )
              .id("outside-tracks")
              .tooltip(|_, cx| {
                cx.new(|_| icons::Tip("The selected layer is outside this group".into()))
                  .into()
              }),
            )
          });
      } else {
        group = group
          .child(Icon::Layers.draw(BLUE, 14.))
          .child(strong(title, BLUE, 11.).max_w(px(if compact { 88. } else { 155. })));
      }
      group = group.child(self.scene_button("scene-unpin", scene, false, cx));
      let count = lanes.rows.len();
      let (height, shown) = self.scene_lane_dimensions();
      if count > shown {
        let offset = f32::from(self.scene_scroll.0.borrow().base_handle.offset().y);
        let n = ((-offset / height).round() as usize).min(count - shown);
        group = group.child(mono(
          format!("{}–{} / {count}", n + 1, n + shown),
          SOFT,
          10.,
        ));
      }
    }
    if let Some(scene) = m.inspected_scene().filter(|&id| Some(id) != pinned)
      && m
        .project
        .get(scene)
        .ok()
        .and_then(|e| e.object.stage())
        .is_some_and(|s| !s.layers.is_empty())
    {
      group = group.child(self.scene_button("scene-pin", scene, false, cx));
    }
    group
  }
}
