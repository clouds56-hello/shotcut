use super::*;
mod parameters;
mod picker;
pub(super) use picker::Picker;
mod updates;

const CURVES: [u32; 8] = [
  0x6bdcc6, 0xffbe75, 0xaea5ff, 0x8abcf9, 0xf693ae, 0xbecc78, 0xf0d280, 0xcb9ce1,
];

fn backdrop_control(value: Backdrop) -> (Icon, &'static str, Backdrop) {
  match value {
    Backdrop::Dark => (
      Icon::Dark,
      "Dark background · Switch to light    B",
      Backdrop::Light,
    ),
    Backdrop::Light => (
      Icon::Light,
      "Light background · Switch to checkerboard    B",
      Backdrop::Checkerboard,
    ),
    Backdrop::Checkerboard => (
      Icon::Checkerboard,
      "Checkerboard · Show alpha    B",
      Backdrop::Alpha,
    ),
    Backdrop::Alpha => (
      Icon::Alpha,
      "Alpha · Return to dark background    B",
      Backdrop::Dark,
    ),
  }
}

fn action_button(
  view: &Review,
  id: &'static str,
  icon: Icon,
  on: bool,
  tip: &'static str,
) -> Stateful<Div> {
  let b = icon_button(id, icon, on, tip).relative();
  #[cfg(feature = "visual-tests")]
  let b = b.child(view.measure_monitor(id));
  #[cfg(not(feature = "visual-tests"))]
  let _ = view;
  b
}

fn frame_panel(label: &'static str, surface: Div, accent: u32) -> Div {
  div()
    .relative()
    .flex_1()
    .min_h(px(0.))
    .min_w(px(0.))
    .overflow_hidden()
    .bg(rgb(0x080a0d))
    .child(surface)
    .child(
      div()
        .absolute()
        .top(px(7.))
        .left(px(8.))
        .px_2()
        .py_1()
        .rounded(px(3.))
        .bg(gpui::rgba(0x10141be0))
        .text_color(rgb(accent))
        .text_size(px(11.))
        .child(label),
    )
}

impl Review {
  pub(in crate::review) fn mesh_button(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
    self.mesh_path.as_ref()?;
    Some(
      action_button(
        self,
        "mesh-open",
        Icon::MotionLibrary,
        false,
        "Browse motion studies    ⇧Y",
      )
      .on_click(cx.listener(|v, _, w, cx| v.apply_mesh(Action::Open, w, cx))),
    )
  }

  pub(in crate::review) fn mesh_shortcut(&mut self, w: &mut Window, cx: &mut Context<Self>) {
    self.apply_mesh(Action::Open, w, cx)
  }

  fn mesh_key(&mut self, e: &gpui::KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
    let Some(p) = &self.mesh else { return };
    let k = &e.keystroke;
    if p.picker.is_some() {
      self.motion_picker_key(e, w, cx);
      return;
    }
    if self.viewer.dragging() {
      if k.key == "escape" {
        self.cancel_view_pan(cx);
      }
      cx.stop_propagation();
      return;
    }
    if k.modifiers.platform && k.key == "f" && p.can_browse() {
      self.open_motion_picker(w, cx);
      cx.stop_propagation();
      return;
    }
    if k.modifiers.platform && k.key == "0" {
      self.apply_mesh(Action::Fit, w, cx);
      cx.stop_propagation();
      return;
    }
    if k.modifiers.platform || k.modifiers.control || k.modifiers.alt {
      return;
    }
    let action = match k.key.as_str() {
      "escape" if p.parts.has_focus() => Action::PickMode { enabled: false },
      "escape" => Action::Close,
      "up" | "down" => {
        let current = p.inspector.selected;
        let target = if k.key == "up" {
          (0..current).rev().find(|i| p.part_parameter(*i))
        } else {
          (current + 1..p.shot().parameters.len()).find(|i| p.part_parameter(*i))
        };
        if let Some(index) = target {
          self.select_motion_parameter(index, cx);
        }
        cx.stop_propagation();
        return;
      }
      "[" | "]" if p.can_browse() => {
        self.adjacent_motion(if k.key == "[" { -1 } else { 1 }, w, cx);
        cx.stop_propagation();
        return;
      }
      "space" if !e.is_held => p.toggle(),
      "left" => p.step(-1),
      "right" => p.step(1),
      "k" if !p.shot().order_changes().is_empty() => Action::OrderChange {
        previous: k.modifiers.shift,
      },
      "home" => Action::Seek { frame: 0 },
      "end" => Action::Seek {
        frame: p.shot().frames - 1,
      },
      "l" if !e.is_held => Action::Loop {
        enabled: !p.looping,
      },
      "b" if !e.is_held => Action::Backdrop {
        value: backdrop_control(p.draw.backdrop).2,
      },
      "t" if !e.is_held && (p.parts.follow.is_some() || p.follow_bounds().is_some()) => {
        Action::FollowPart {
          enabled: p.parts.follow.is_none(),
        }
      }
      "f" if !e.is_held && k.modifiers.shift && p.selected_part_bounds().is_some() => {
        Action::FramePart
      }
      "f" if !e.is_held && !k.modifiers.shift && p.artwork_bounds().is_some() => {
        Action::FrameArtwork
      }
      "w" if !e.is_held && p.shot().has_grid() && p.draw.backdrop != Backdrop::Alpha => {
        Action::Wire {
          enabled: !p.draw.wire,
        }
      }
      "r" if !e.is_held => Action::Reset,
      "1" => Action::Mode {
        mode: Mode::Animated,
      },
      "2" if p.has_reference() => Action::Mode { mode: Mode::Source },
      "3" => Action::Mode { mode: Mode::Rigid },
      "4" if p.origin.is_some() => Action::Mode {
        mode: Mode::Timeline,
      },
      _ => return,
    };
    self.apply_mesh(action, w, cx);
    cx.stop_propagation();
  }

  fn mesh_header(&self, p: &Panel, cx: &Context<Self>) -> Div {
    div()
      .flex()
      .flex_none()
      .items_center()
      .h(px(43.))
      .gap_1()
      .px_2()
      .bg(rgb(BASE))
      .child(
        action_button(
          self,
          "mesh-back",
          Icon::Back,
          false,
          "Return to editor    Esc",
        )
        .on_click(cx.listener(|v, _, w, cx| v.apply_mesh(Action::Close, w, cx))),
      )
      .child(Icon::Mesh.glyph(ACCENT))
      .child(
        div()
          .text_color(rgb(ACCENT))
          .mr_2()
          .child(if p.origin.is_some() {
            "Placed animation"
          } else {
            "Animation source"
          }),
      )
      .child(self.motion_identity(p, cx))
      .when_some(p.origin.as_ref(), |b, origin| {
        let id = origin.id.clone();
        let current = self.current_motion(origin);
        let can_apply = current && self.can_trim() && p.controls_changed() && p.error.is_none();
        let name = origin.sequence.as_deref().unwrap_or("Sequence");
        let label = format!("{name}  ·  {}  ·  {}", origin.id, format_time(origin.at));
        let tip = if !current {
          "Review timeline changes before applying"
        } else if !p.controls_changed() {
          "No changes to apply"
        } else {
          "Apply animation changes and return    Includes visibility and solo · Option-click to go to this frame in the cut"
        };
        b.child(
          div()
            .max_w(px(295.))
            .truncate()
            .text_color(rgb(if current { ACCENT } else { 0xf5bd79 }))
            .child(label),
        )
        .child(
          action_button(self, "mesh-apply", Icon::Check, false, tip)
            .when(!can_apply, |b| b.opacity(0.4).cursor_default())
            .when(can_apply, |b| {
              b.on_click(cx.listener(move |v, e: &gpui::ClickEvent, w, cx| {
                v.apply_mesh(
                  Action::Apply {
                    placement_id: id.clone(),
                    locate: e.modifiers().alt,
                  },
                  w,
                  cx,
                )
              }))
            }),
        )
      })
      .when(self.preview.is_some() && p.origin.is_none(), |b| {
        let id = p.shot().id.clone();
        let target = self.tape.sequence_id.as_deref().unwrap_or("Sequence");
        let where_to = format!("{} · {}", target, format_time(self.tape_position()));
        let add = action_button(
          self,
          "mesh-place",
          Icon::Add,
          false,
          "Place animation with these settings at the playhead",
        );
        let active = self.can_trim()
          && !self.comparison.active()
          && self.tape_position() < self.tape.duration();
        b.child(
          div()
            .max_w(px(190.))
            .truncate()
            .text_color(rgb(ACCENT))
            .child(where_to),
        )
        .child(
          add
            .when(!active, |b| b.opacity(0.4).cursor_default())
            .when(active, |b| {
              b.on_click(
                cx.listener(move |v, _, w, cx| match v.place_motion(&id, cx) {
                  Ok(id) => {
                    v.apply_mesh(Action::Close, w, cx);
                    v.select_layer(id, w, cx)
                  }
                  Err(e) => {
                    v.status = Some(e);
                    cx.notify()
                  }
                }),
              )
            }),
        )
      })
      .child(
        div()
          .text_color(rgb(MUTED))
          .mr_1()
          .child(format!("{} fps", p.shot().rate)),
      )
  }

  fn mesh_inspector(&self, p: &Panel, side: f32, cx: &Context<Self>) -> Div {
    let s = p.shot();
    let frame = p.current_frame();
    let show_order =
      !s.order_changes().is_empty() || !s.draw_order(frame).iter().copied().eq(0..s.layers.len());
    let selected = p.inspector.selected;
    let linked = p.inspector.linked_only;
    let affected = s.layers.iter().filter(|l| l.driven_by(selected)).count();
    let has_parameter = p.part_parameter(selected);
    let rigged = s.layers.iter().filter(|l| l.grid().is_some()).count();
    let part = p.focused_part();
    let controls = part.map(|layer| {
      (0..s.parameters.len())
        .filter(|i| layer.driven_by(*i))
        .count()
    });
    let caption = match controls {
      None if s.focus_parameter().is_some() || s.layers.iter().any(|l| l.has_lights()) => {
        "Motion & light"
      }
      None => "Deformation",
      Some(0) => "Rigid part",
      Some(_) => "Part controls",
    };
    let count = match controls {
      None => format!("{}/{}", selected + 1, s.parameters.len()),
      Some(0) => String::new(),
      Some(n) => format!("{n} of {}", s.parameters.len()),
    };
    let alpha = p.draw.backdrop == Backdrop::Alpha;
    let can_wire = !alpha && rigged > 0;
    div()
      .flex()
      .flex_col()
      .flex_none()
      .relative()
      .w(px(side))
      .border_l_1()
      .border_color(rgb(BORDER))
      .bg(rgb(PANEL))
      .child(
        div()
          .flex()
          .items_center()
          .h(px(40.))
          .flex_none()
          .px_3()
          .gap_1()
          .child(div().flex_1().min_w(px(0.)).truncate().child(caption))
          .child(
            div()
              .text_color(rgb(CURVES[selected % CURVES.len()]))
              .text_size(px(11.))
              .child(count),
          )
          .child(
            action_button(
              self,
              "mesh-wire",
              Icon::Mesh,
              p.draw.wire && can_wire,
              if rigged == 0 {
                "This animation has no mesh edges"
              } else if alpha {
                "Switch out of alpha to show mesh edges    B"
              } else {
                "Show mesh edges    W"
              },
            )
            .when(!can_wire, |b| b.opacity(0.4).cursor_default())
            .when(can_wire, |b| {
              b.on_click(cx.listener(|v, _, w, cx| {
                let enabled = !v.mesh.as_ref().unwrap().draw.wire;
                v.apply_mesh(Action::Wire { enabled }, w, cx)
              }))
            }),
          )
          .child(
            action_button(
              self,
              "mesh-reset",
              Icon::Reset,
              false,
              "Reset this shot    R",
            )
            .on_click(cx.listener(|v, _, w, cx| v.apply_mesh(Action::Reset, w, cx))),
          ),
      )
      .when_some(part, |d, layer| {
        let can_frame = p.selected_part_bounds().is_some();
        let following = p.parts.follow.is_some();
        let holding = p.parts.follow.is_some_and(|f| !f.visible);
        let can_follow = following || p.follow_bounds().is_some();
        let pose = layer.pose(p.current_frame());
        let [w, h] = pose.size;
        let [x, y] = pose.position;
        let id = layer.id.clone();
        d.child(
          div()
            .id("mesh-picked-pose")
            .tooltip(hint(format!(
              "{} · {id}\nPNG size and layer pose before the camera and mesh offsets",
              layer.label
            )))
            .px_3()
            .pb_1()
            .flex_none()
            .text_size(px(11.))
            .text_color(rgb(MUTED))
            .child(
              div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                  div()
                    .flex_1()
                    .min_w(px(0.))
                    .text_color(rgb(TEXT))
                    .truncate()
                    .child(layer.label.clone()),
                )
                .child(
                  action_button(
                    self,
                    "mesh-follow-part",
                    Icon::Crosshair,
                    following,
                    if holding {
                      "Waiting for this part to reappear · Stop following    T"
                    } else if following {
                      "Stop following this part    T"
                    } else if can_follow {
                      "Follow this part in both pictures    T"
                    } else {
                      "Select a visible part to follow    T"
                    },
                  )
                  .size(px(22.))
                  .when(holding, |b| b.opacity(0.65))
                  .when(!can_follow, |b| b.opacity(0.4).cursor_default())
                  .when(can_follow, |b| {
                    b.on_click(cx.listener(move |v, _, w, cx| {
                      v.apply_mesh(
                        Action::FollowPart {
                          enabled: !following,
                        },
                        w,
                        cx,
                      )
                    }))
                  }),
                )
                .child(
                  action_button(
                    self,
                    "mesh-frame-part",
                    Icon::FrameArtwork,
                    false,
                    if can_frame {
                      "Frame this part    ⇧F"
                    } else {
                      "Pause on a visible part to frame it"
                    },
                  )
                  .size(px(22.))
                  .when(!can_frame, |b| b.opacity(0.4).cursor_default())
                  .when(can_frame, |b| {
                    b.on_click(cx.listener(|v, _, w, cx| v.apply_mesh(Action::FramePart, w, cx)))
                  }),
                ),
            )
            .child(div().truncate().child(format!(
              "{w}×{h} PNG  ·  {:.0}% opacity",
              pose.opacity * 100.
            )))
            .child(div().truncate().child(format!(
              "X {x:.0}  Y {y:.0}  ·  {:.1}°  ·  {:.2}×",
              pose.degrees, pose.scale
            )))
            .when(layer.has_lights(), |d| {
              let [r, g, b] = layer.rgb_gain(s, p.current_frame(), &p.draw.strengths);
              d.child(
                div()
                  .truncate()
                  .child(format!("RGB  {r:.2}  {g:.2}  {b:.2}×")),
              )
            }),
        )
      })
      .child(self.motion_sliders(p, cx))
      .child(
        div()
          .px_3()
          .h(px(34.))
          .flex_none()
          .flex()
          .items_center()
          .border_t_1()
          .border_color(rgb(BORDER))
          .gap_1()
          .child(div().flex_1().min_w(px(0.)).truncate().child("Layers"))
          .child(
            div()
              .text_color(rgb(MUTED))
              .text_size(px(11.))
              .child(if linked {
                format!("{affected} of {} linked", s.layers.len())
              } else {
                format!("{rigged} grids · {} PNG", s.layers.len())
              }),
          )
          .child(
            action_button(
              self,
              "mesh-pick",
              Icon::PickLayer,
              p.parts.enabled,
              if p.parts.enabled {
                "Stop picking animation parts    Esc"
              } else {
                "Pick a part in Motion · Click again for the next part    ⌥ Click"
              },
            )
            .size(px(23.))
            .on_click(cx.listener(|v, _, w, cx| {
              let enabled = !v.picking_part();
              v.apply_mesh(Action::PickMode { enabled }, w, cx);
            })),
          )
          .child(
            action_button(
              self,
              "mesh-linked",
              Icon::Filter,
              linked,
              if !has_parameter {
                "This part has no adjustable parameter"
              } else if linked {
                "Show all motion layers"
              } else {
                "Show layers driven by the selected parameter"
              },
            )
            .size(px(23.))
            .when(!has_parameter, |b| b.opacity(0.4).cursor_default())
            .when(has_parameter, |b| {
              b.on_click(cx.listener(|v, _, _, cx| {
                if let Some(p) = v.mesh.as_mut() {
                  p.inspector.linked_only = !p.inspector.linked_only;
                  p.inspector.layers.scroll_to_item(0);
                  cx.notify();
                }
              }))
            }),
          ),
      )
      .child(
        div()
          .id(("mesh-layers", p.draw.shot))
          .track_scroll(&p.inspector.layers)
          .flex_1()
          .min_h(px(0.))
          .overflow_y_scroll()
          .px_2()
          .children(
            s.layers
              .iter()
              .enumerate()
              .rev()
              .filter(|(_, l)| !linked || l.driven_by(selected))
              .map(|(i, l)| {
                let solo = p.draw.solo == Some(i);
                let on = p.draw.solo.map_or(p.draw.visible[i], |j| i == j);
                let focused = p.parts.slot() == Some(i);
                let rank = show_order.then(|| s.draw_rank(frame, i));
                let id = l.id.clone();
                let other = id.clone();
                let grid = l.grid();
                div()
                  .flex()
                  .items_center()
                  .gap_1()
                  .h(px(30.))
                  .border_t_1()
                  .border_color(rgb(0x252a30))
                  .child(
                    div()
                      .flex_none()
                      .h(px(14.))
                      .w(px(2.))
                      .rounded_full()
                      .when(has_parameter && l.driven_by(selected), |d| {
                        d.bg(rgb(CURVES[selected % CURVES.len()]))
                      }),
                  )
                  .child(
                    icon_button(
                      ("mesh-eye", i),
                      if on { Icon::Original } else { Icon::Hidden },
                      false,
                      format!(
                        "{} {} in preview    Changes the animation only when applied or placed",
                        if on { "Hide" } else { "Show" },
                        l.label
                      ),
                    )
                    .w(px(24.))
                    .opacity(if on { 1. } else { 0.46 })
                    .on_click(cx.listener(move |v, _, w, cx| {
                      v.apply_mesh(
                        Action::Layer {
                          id: id.clone(),
                          visible: !on,
                        },
                        w,
                        cx,
                      )
                    })),
                  )
                  .child(
                    div()
                      .id(("mesh-solo", i))
                      .role(gpui::Role::Button)
                      .aria_label(if solo {
                        "Show the layer stack".to_owned()
                      } else {
                        format!("Isolate {}", l.label)
                      })
                      .flex_1()
                      .min_w(px(0.))
                      .flex()
                      .items_center()
                      .gap_1()
                      .px_1()
                      .h(px(26.))
                      .rounded(px(3.))
                      .cursor_pointer()
                      .tooltip(hint(if solo {
                        "Show the layer stack"
                      } else {
                        "Isolate this layer · ⌥ Click to inspect its controls"
                      }))
                      .when(solo || focused, |r| r.bg(rgb(SELECTED)))
                      .hover(|r| r.bg(rgb(BORDER)))
                      .text_color(rgb(if on { TEXT } else { MUTED }))
                      .child(
                        div()
                          .flex_1()
                          .min_w(px(0.))
                          .truncate()
                          .child(l.label.clone()),
                      )
                      .when_some(grid, |r, [x, y]| {
                        r.child(
                          div()
                            .text_size(px(10.))
                            .text_color(rgb(ACCENT))
                            .child(format!("{x}×{y}")),
                        )
                      })
                      // Keep the controls under the same pointer while
                      // playing. The number follows the displayed pose.
                      .when_some(rank, |r, rank| {
                        let moved = frame > 0 && s.draw_rank(frame - 1, i) != rank;
                        let color = if moved {
                          GOLD
                        } else if on {
                          TEXT
                        } else {
                          MUTED
                        };
                        r.child(
                          div()
                            .id(("mesh-rank", i))
                            .tooltip(hint(format!(
                              "Draw order  {rank} / {}  ·  1 at the back\nZ index  {}",
                              s.layers.len(),
                              l.pose(frame).z_index
                            )))
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .w(px(36.))
                            .px(px(4.))
                            .h(px(18.))
                            .rounded(px(4.))
                            .bg(rgb(BASE))
                            .text_size(px(10.))
                            .text_color(rgb(color))
                            .child(Icon::Layers.glyph(color).size(px(12.)).flex_none())
                            .child(div().flex_1().text_right().child(rank.to_string())),
                        )
                      })
                      .on_click(cx.listener(move |v, e: &gpui::ClickEvent, w, cx| {
                        let action = if e.modifiers().alt {
                          Action::SelectPart {
                            id: (!focused).then(|| other.clone()),
                          }
                        } else {
                          Action::Solo {
                            id: (!solo).then(|| other.clone()),
                          }
                        };
                        v.apply_mesh(action, w, cx)
                      })),
                  )
              }),
          ),
      )
      .child(workspace::scroll_indicator(&p.inspector.layers))
      .child(self.motion_isolation(p, cx))
  }

  // An isolated layer can fall outside the parameter filter. Keep its name
  // and the way back to the stack in view even when its row isn't visible.
  fn motion_isolation(&self, p: &Panel, cx: &Context<Self>) -> Div {
    let footer = div()
      .flex_none()
      .h(px(34.))
      .flex()
      .items_center()
      .px_3()
      .gap_1()
      .border_t_1()
      .border_color(rgb(BORDER))
      .text_size(px(11.))
      .text_color(rgb(MUTED));
    let Some(i) = p.draw.solo else {
      if p.parts.point().is_some() {
        return footer.child("Finding part…");
      }
      if let Some((rank, count)) = p.parts.rank() {
        let title = p
          .parts
          .slot()
          .map(|i| p.shot().layers[i].label.clone())
          .unwrap_or_else(|| "No part here".into());
        return footer
          .child(
            div()
              .flex_1()
              .min_w(px(0.))
              .truncate()
              .text_color(rgb(ACCENT))
              .child(title),
          )
          .when_some(p.parts.hit().filter(|hit| hit.faint()), |d, hit| {
            d.child(
              div()
                .id("mesh-faint-hit")
                .text_color(rgb(0xffbe75))
                .tooltip(hint(
                  "Only faint artwork at this point · Alpha before focus blur",
                ))
                .child(format!("α {}/255", hit.alpha)),
            )
          })
          .when(count > 1, |d| {
            d.child(format!("{rank}/{count}")).child(
              action_button(
                self,
                "mesh-pick-next",
                Icon::Next,
                false,
                "Pick the next part at this point",
              )
              .size(px(23.))
              .on_click(cx.listener(|v, _, w, cx| {
                if let Some(point) = v.mesh.as_ref().and_then(|p| p.parts.last_point()) {
                  v.pick_motion_part(point, w, cx);
                }
              })),
            )
          })
          .child(
            action_button(
              self,
              "mesh-pick-clear",
              Icon::Close,
              false,
              "Clear picked part    Esc",
            )
            .size(px(23.))
            .on_click(
              cx.listener(|v, _, w, cx| v.apply_mesh(Action::PickMode { enabled: false }, w, cx)),
            ),
          );
      }
      return footer.truncate().child(if p.parts.enabled {
        "Click a part in Motion"
      } else {
        "⌥ Click to find a part"
      });
    };
    footer
      .child(div().text_color(rgb(ACCENT)).child("Solo"))
      .child(
        div()
          .flex_1()
          .min_w(px(0.))
          .truncate()
          .child(p.shot().layers[i].label.clone()),
      )
      .child(
        action_button(
          self,
          "mesh-exit-solo",
          Icon::Close,
          false,
          "Show the layer stack",
        )
        .on_click(cx.listener(|v, _, w, cx| v.apply_mesh(Action::Solo { id: None }, w, cx))),
      )
  }

  fn mesh_pictures(
    &self,
    p: &Panel,
    pair: Option<&Pair>,
    cx: &Context<Self>,
  ) -> impl IntoElement + use<> {
    let [x, y] = p.shot().reference_size();
    let aspect = x as f32 / y as f32;
    let mode = p.draw.mode;
    let picture = |image: Image, reference: bool| {
      let size = image.size(0);
      let ratio = size.width.0 as f32 / size.height.0 as f32;
      self.interactive_picture(
        source_viewer::Pane::Timeline,
        still_image(image),
        ratio,
        reference,
        cx,
      )
    };
    let pictures = div()
      .size_full()
      .flex()
      .gap(px(2.))
      .bg(rgb(BORDER))
      .map(|b| {
        if let Some(error) = &p.error {
          b.child(player_message(error.clone()))
        } else if let Some(pair) = pair {
          b.when_some(pair.left.clone(), |r, img| {
            r.child(frame_panel(
              match mode {
                Mode::Source => "ORIGINAL",
                Mode::Timeline if p.draw.backdrop == Backdrop::Alpha => "TIMELINE · ALPHA",
                _ if p.draw.backdrop == Backdrop::Alpha => "RIGID · ALPHA",
                Mode::Timeline => "TIMELINE",
                _ => "RIGID",
              },
              picture(img, true),
              MUTED,
            ))
          })
          .child(frame_panel(
            if !p.playing() && !p.waiting() && pair.bounds.is_none() {
              if mode == Mode::Timeline {
                "PREVIEW · NO VISIBLE ARTWORK"
              } else {
                "MOTION · NO VISIBLE ARTWORK"
              }
            } else if p.draw.backdrop == Backdrop::Alpha {
              if mode == Mode::Timeline {
                "PREVIEW · ALPHA"
              } else {
                "MOTION · ALPHA"
              }
            } else if mode == Mode::Timeline {
              "PREVIEW"
            } else {
              "MOTION"
            },
            picture(pair.right.clone(), false),
            ACCENT,
          ))
        } else {
          b.child(player_message("Preparing motion…"))
        }
      });
    // Measure after the inspector, curves and any pending changes have taken
    // their space. Use whichever orientation shows the larger pair.
    canvas(
      move |bounds, w, cx| {
        let stack = bounds.size.width < bounds.size.height * aspect;
        let mut body = pictures
          .when(stack, |row| row.flex_col())
          .into_any_element();
        body.prepaint_as_root(
          bounds.origin,
          bounds.size.map(gpui::AvailableSpace::Definite),
          w,
          cx,
        );
        body
      },
      |_, mut body, w, cx| body.paint(w, cx),
    )
    .flex_1()
    .min_h(px(0.))
    .w_full()
  }

  fn mesh_stage(&self, p: &Panel, cx: &Context<Self>) -> Div {
    let mode = p.draw.mode;
    let s = p.shot();
    let n = p.current_frame();
    let at = n as f32 / (s.frames - 1).max(1) as f32;
    let pair = p.current_pair();
    let time = n + s.start_frame;
    let sec = time / s.rate;
    let clock = format!("SRC {:02}:{:02}:{:02}", sec / 60, sec % 60, time % s.rate);
    let pending = p.waiting() && !p.playing();
    let (background_icon, background_tip, next) = backdrop_control(p.draw.backdrop);
    let can_frame = p.artwork_bounds().is_some();
    div()
      .flex_1()
      .min_w(px(0.))
      .min_h(px(0.))
      .flex()
      .flex_col()
      .child(
        div()
          .flex_none()
          .flex()
          .items_center()
          .gap_1()
          .h(px(39.))
          .px_2()
          .bg(rgb(PANEL))
          .children(
            [
              (Mode::Animated, "Motion", "1"),
              (Mode::Source, "Original / Motion", "2"),
              (Mode::Rigid, "Rigid / Motion", "3"),
              (Mode::Timeline, "Timeline / Preview", "4"),
            ]
            .into_iter()
            .enumerate()
            .filter(|(_, (m, _, _))| match m {
              Mode::Source => p.has_reference(),
              Mode::Timeline => self.timeline_draw().is_some(),
              _ => true,
            })
            .map(|(i, (m, name, key))| {
              let tab = tab_button(("mesh-mode", i), name, mode == m).px_1();
              #[cfg(feature = "visual-tests")]
              let tab = if m == Mode::Timeline {
                tab.relative().child(self.measure_monitor("mesh-timeline"))
              } else {
                tab
              };
              tab.tooltip(hint(format!("{name}    {key}"))).on_click(
                cx.listener(move |v, _, w, cx| v.apply_mesh(Action::Mode { mode: m }, w, cx)),
              )
            }),
          )
          .child(
            div()
              .flex_1()
              .min_w(px(0.))
              .truncate()
              .text_color(rgb(0xf5bd79))
              .children(p.notice.clone()),
          )
          .when(p.viewport.zoom > 1., |r| {
            r.child(
              div()
                .text_color(rgb(MUTED))
                .child(format!("{:.1}×", p.viewport.zoom)),
            )
            .child(
              action_button(
                self,
                "mesh-fit",
                Icon::Fit,
                false,
                "Fit motion preview    ⌘0",
              )
              .on_click(cx.listener(|v, _, w, cx| v.apply_mesh(Action::Fit, w, cx))),
            )
          })
          .when(pending, |r| {
            r.child(
              div()
                .min_w(px(0.))
                .truncate()
                .text_color(rgb(MUTED))
                .child("Rendering…"),
            )
          })
          .child(div().text_color(rgb(GOLD)).mr_1().child(clock)),
      )
      .when_some(p.reference_error(), |stage, reason| {
        let message = format!("Motion only · {reason}");
        stage.child(
          div()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .bg(rgb(PANEL))
            .text_size(px(12.))
            .text_color(rgb(GOLD))
            .child(
              action_button(
                self,
                "mesh-retry",
                Icon::Refresh,
                false,
                "Retry original movie    2",
              )
              .on_click(
                cx.listener(|v, _, w, cx| v.apply_mesh(Action::Mode { mode: Mode::Source }, w, cx)),
              ),
            )
            .child(div().flex_1().min_w(px(0.)).child(message)),
        )
      })
      .child(self.mesh_pictures(p, pair, cx))
      .child(
        div()
          .flex_none()
          .h(px(42.))
          .flex()
          .items_center()
          .gap_1()
          .px_2()
          .bg(rgb(PANEL))
          .child(
            action_button(
              self,
              "mesh-step-back",
              Icon::Previous,
              false,
              "Previous frame    ←",
            )
            .on_click(
              cx.listener(|v, _, w, cx| v.apply_mesh(v.mesh.as_ref().unwrap().step(-1), w, cx)),
            ),
          )
          .child(
            action_button(
              self,
              "mesh-play",
              if p.playing() { Icon::Pause } else { Icon::Play },
              p.playing(),
              if p.playing() {
                "Pause    Space"
              } else {
                "Play    Space"
              },
            )
            .on_click(
              cx.listener(|v, _, w, cx| v.apply_mesh(v.mesh.as_ref().unwrap().toggle(), w, cx)),
            ),
          )
          .child(
            action_button(self, "mesh-step-next", Icon::Next, false, "Next frame    →").on_click(
              cx.listener(|v, _, w, cx| v.apply_mesh(v.mesh.as_ref().unwrap().step(1), w, cx)),
            ),
          )
          .child(
            action_button(
              self,
              "mesh-loop",
              Icon::Loop,
              p.looping,
              "Loop this shot    L",
            )
            .on_click(cx.listener(|v, _, w, cx| {
              v.apply_mesh(
                Action::Loop {
                  enabled: !v.mesh.as_ref().unwrap().looping,
                },
                w,
                cx,
              )
            })),
          )
          .when_some(p.origin.as_ref(), |r, o| {
            let frame = o.positions.entry;
            r.child(
              action_button(
                self,
                "mesh-entry",
                Icon::Match,
                n == frame,
                "Return to the animation frame at the original playhead",
              )
              .on_click(
                cx.listener(move |v, _, w, cx| v.apply_mesh(Action::Seek { frame }, w, cx)),
              ),
            )
          })
          .child(
            action_button(
              self,
              "mesh-backdrop",
              background_icon,
              p.draw.backdrop != Backdrop::Dark,
              background_tip,
            )
            .on_click(
              cx.listener(move |v, _, w, cx| v.apply_mesh(Action::Backdrop { value: next }, w, cx)),
            ),
          )
          .child(
            action_button(
              self,
              "mesh-frame-artwork",
              Icon::FrameArtwork,
              false,
              if can_frame {
                "Frame visible artwork    F"
              } else {
                "No visible artwork on this frame"
              },
            )
            .when(!can_frame, |b| b.opacity(0.4).cursor_default())
            .when(can_frame, |b| {
              b.on_click(cx.listener(|v, _, w, cx| v.apply_mesh(Action::FrameArtwork, w, cx)))
            }),
          )
          .when(!s.order_changes().is_empty(), |bar| {
            bar.child(
              action_button(
                self,
                "mesh-order",
                Icon::Layers,
                s.order_changes().contains(&n),
                "Next layer order change    K\nFrame before a change    ⇧K or Shift-click",
              )
              .on_click(cx.listener(|v, e: &gpui::ClickEvent, w, cx| {
                v.apply_mesh(
                  Action::OrderChange {
                    previous: e.modifiers().shift,
                  },
                  w,
                  cx,
                )
              })),
            )
          })
          .child(
            div().flex().flex_1().min_w(px(0.)).mx_2().child(
              self
                .slider(
                  slider::Slider::Mesh(None),
                  "mesh-position",
                  at,
                  "Motion frame".into(),
                  "Scrub both pictures".into(),
                  cx,
                )
                .children(s.order_changes().iter().map(|&frame| {
                  div()
                    .absolute()
                    .top(px(1.))
                    .h(px(5.))
                    .w(px(2.))
                    .ml(px(-1.))
                    .left(relative(frame as f32 / (s.frames - 1) as f32))
                    .bg(rgb(if frame == n { TEXT } else { GOLD }))
                })),
            ),
          )
          .child(
            div()
              .w(px(79.))
              .text_right()
              .text_color(rgb(MUTED))
              .child(format!("{} / {}", n + 1, s.frames)),
          )
          .when_some(p.origin.as_ref(), |r, o| {
            let at = o.positions.nearest[n];
            let id = o.id.clone();
            let tip = if !self.current_motion(o) {
              "Review timeline changes first"
            } else if at.is_none() {
              "No output frame in this placement uses the displayed animation frame"
            } else if p.controls_changed() {
              "Reset to locate, or Option-click Apply to keep changes and locate"
            } else if p.playing() || p.waiting() {
              "Pause to locate the displayed frame"
            } else {
              "Go to the nearest occurrence of this frame in the cut"
            };
            let can_locate = self.motion_position(&id, false).is_ok();
            r.child(
              div()
                .flex_none()
                .ml_2()
                .text_color(rgb(if at.is_some() { ACCENT } else { MUTED }))
                .child(at.map_or_else(|| "Skipped".into(), format_time)),
            )
            .child(
              action_button(self, "mesh-locate", Icon::MatchTimeline, false, tip)
                .when(!can_locate, |b| b.opacity(0.4).cursor_default())
                .when(can_locate, |b| {
                  b.on_click(cx.listener(move |v, _, w, cx| {
                    v.apply_mesh(
                      Action::Locate {
                        placement_id: id.clone(),
                      },
                      w,
                      cx,
                    )
                  }))
                }),
            )
          }),
      )
      .child(self.motion_curves(p, at, cx))
  }

  pub(in crate::review) fn mesh_page(&self, w: &Window, cx: &Context<Self>) -> Stateful<Div> {
    let p = self.mesh.as_ref().unwrap();
    let size = w.viewport_size();
    let side = if size.width < px(980.) { 215. } else { 261. };
    div()
      .id("mesh-workspace")
      .relative()
      .capture_any_mouse_up(cx.listener(Self::finish_view_pan))
      .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_view_pan))
      .on_mouse_up_out(MouseButton::Middle, cx.listener(Self::finish_view_pan))
      .track_focus(&self.focus)
      .key_context("MeshReview")
      .on_key_down(cx.listener(Self::mesh_key))
      .flex()
      .flex_col()
      .size_full()
      .bg(rgb(BASE))
      .text_color(rgb(TEXT))
      .text_size(px(12.))
      .child(self.mesh_header(p, cx))
      .children(self.mesh_updates(p, cx))
      .child(
        div()
          .flex_1()
          .min_h(px(0.))
          .flex()
          .child(self.mesh_stage(p, cx))
          .child(self.mesh_inspector(p, side, cx)),
      )
      .when(self.viewer.dragging(), |body| {
        body.child(self.pan_layer(cx))
      })
      .children(self.motion_picker(p, w, cx))
  }
}
