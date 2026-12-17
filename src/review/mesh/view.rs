use super::*;
use gpui::{PathBuilder, point};

const CURVES: [u32; 4] = [0x6bdcc6, 0xffbe75, 0xaea5ff, 0x8abcf9];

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

fn frame_panel(label: &'static str, img: Option<Image>, accent: u32) -> Div {
  div()
    .relative()
    .flex_1()
    .min_h(px(0.))
    .min_w(px(0.))
    .overflow_hidden()
    .bg(rgb(0x080a0d))
    .when_some(img, |b, p| b.child(fitted_frame(p)))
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

fn curve(samples: Vec<f32>, strength: f32, at: f32, color: u32) -> impl IntoElement {
  canvas(
    |_, _, _| {},
    move |bounds, (), window, _| {
      let w = bounds.size.width;
      let h = bounds.size.height;
      let mid = bounds.top() + h * 0.5;
      let mut p = PathBuilder::stroke(px(1.5));
      let mut marker = PathBuilder::stroke(px(1.));
      let x = bounds.left() + w * at;
      marker.move_to(point(x, bounds.top()));
      marker.line_to(point(x, bounds.bottom()));
      let mut axis = PathBuilder::stroke(px(1.));
      axis.move_to(point(bounds.left(), mid));
      axis.line_to(point(bounds.right(), mid));
      if let Ok(line) = axis.build() {
        window.paint_path(line, rgb(BORDER))
      }
      for (i, &s) in samples.iter().enumerate() {
        let x = bounds.left() + w * (i as f32 / (samples.len() - 1).max(1) as f32);
        let v = point(x, mid - h * (0.24 * s * strength));
        if i == 0 { p.move_to(v) } else { p.line_to(v) }
      }
      if let Ok(line) = p.build() {
        window.paint_path(line, rgb(color))
      }
      if let Ok(line) = marker.build() {
        window.paint_path(line, rgb(PLAYHEAD))
      }
    },
  )
  .size_full()
}

impl Review {
  pub(in crate::review) fn mesh_button(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
    self.mesh_path.as_ref()?;
    Some(
      action_button(
        self,
        "mesh-open",
        Icon::Mesh,
        false,
        "Open motion review    ⇧Y",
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
    if k.modifiers.platform || k.modifiers.control || k.modifiers.alt {
      return;
    }
    let action = match k.key.as_str() {
      "escape" => Action::Close,
      "space" if !e.is_held => p.toggle(),
      "left" => p.step(-1),
      "right" => p.step(1),
      "home" => Action::Seek { frame: 0 },
      "end" => Action::Seek {
        frame: p.shot().frames - 1,
      },
      "l" if !e.is_held => Action::Loop {
        enabled: !p.looping,
      },
      "w" if !e.is_held => Action::Wire {
        enabled: !p.draw.wire,
      },
      "r" if !e.is_held => Action::Reset,
      "1" => Action::Mode {
        mode: Mode::Animated,
      },
      "2" if p.has_reference() => Action::Mode { mode: Mode::Source },
      "3" => Action::Mode { mode: Mode::Rigid },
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
      .child(
        div()
          .id("mesh-shots")
          .min_w(px(0.))
          .flex_1()
          .flex()
          .overflow_x_scroll()
          .gap_1()
          .children(p.book.shots.iter().enumerate().map(|(i, s)| {
            let id = s.id.clone();
            tab_button(("mesh-shot", i), s.label.clone(), i == p.draw.shot)
              .flex_none()
              .tooltip(hint(format!("{} · {} frames", s.label, s.frames)))
              .on_click(
                cx.listener(move |v, _, w, cx| {
                  v.apply_mesh(Action::Shot { id: id.clone() }, w, cx)
                }),
              )
          })),
      )
      .when_some(p.origin.as_ref(), |b, origin| {
        let id = origin.id.clone();
        let current = self.current_motion(origin);
        let can_apply = current && self.can_trim() && p.controls_changed() && p.error.is_none();
        let name = origin.sequence.as_deref().unwrap_or("Sequence");
        let label = if current {
          format!("{name}  ·  {}  ·  {}", origin.id, format_time(origin.at))
        } else {
          "Layer changed · Reopen to update".into()
        };
        let tip = if !current {
          "The layer changed while reviewing"
        } else if !p.controls_changed() {
          "No changes to apply"
        } else {
          "Apply controls to this placement and return"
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
              b.on_click(cx.listener(move |v, _, w, cx| {
                v.apply_mesh(
                  Action::Apply {
                    placement_id: id.clone(),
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
    let n = p.current_frame();
    let rigged = s.layers.iter().filter(|l| l.grid().is_some()).count();
    div()
      .flex()
      .flex_col()
      .flex_none()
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
          .child(div().flex_1().child("Deformation"))
          .child(
            action_button(
              self,
              "mesh-wire",
              Icon::Mesh,
              p.draw.wire,
              "Show mesh edges    W",
            )
            .on_click(cx.listener(|v, _, w, cx| {
              let enabled = !v.mesh.as_ref().unwrap().draw.wire;
              v.apply_mesh(Action::Wire { enabled }, w, cx)
            })),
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
      .child(
        div()
          .id("motion-parameters")
          .flex_none()
          .max_h(px(204.))
          .overflow_y_scroll()
          .children(s.parameters.iter().enumerate().map(|(i, param)| {
            let a = p.draw.strengths[i];
            let tip = format!("{} strength · double-click to reset", param.label);
            div()
              .flex_none()
              .px_3()
              .pb_1()
              .child(
                div()
                  .flex()
                  .items_center()
                  .gap_2()
                  .child(div().size(px(7.)).rounded_full().bg(rgb(CURVES[i % 4])))
                  .child(div().flex_1().truncate().child(param.label.clone()))
                  .child(
                    div()
                      .text_color(rgb(MUTED))
                      .text_size(px(11.))
                      .child(format!("{:+.2}", param.samples[n] * a)),
                  )
                  .child(
                    div()
                      .w(px(42.))
                      .text_right()
                      .text_color(rgb(CURVES[i % 4]))
                      .child(format!("{:.0}%", a * 100.)),
                  ),
              )
              .child(div().flex().child(self.slider(
                slider::Slider::Mesh(Some(i)),
                ("mesh-gain", i),
                a * 0.5,
                param.label.clone(),
                tip,
                cx,
              )))
          })),
      )
      .child(
        div()
          .px_3()
          .h(px(34.))
          .flex_none()
          .flex()
          .items_center()
          .border_t_1()
          .border_color(rgb(BORDER))
          .child(div().flex_1().child("Layers"))
          .child(
            div()
              .text_color(rgb(MUTED))
              .text_size(px(11.))
              .child(format!("{rigged} meshes · {} PNG", s.layers.len())),
          ),
      )
      .child(
        div()
          .id(("mesh-layers", p.draw.shot))
          .flex_1()
          .min_h(px(0.))
          .overflow_y_scroll()
          .px_2()
          .children(s.layers.iter().enumerate().rev().map(|(i, l)| {
            let solo = p.draw.solo == Some(i);
            let on = p.draw.solo.map_or(p.draw.visible[i], |j| i == j);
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
                icon_button(
                  ("mesh-eye", i),
                  if on { Icon::Original } else { Icon::Hidden },
                  false,
                  format!("{} {}", if on { "Hide" } else { "Show" }, l.label),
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
                    "Isolate this layer"
                  }))
                  .when(solo, |r| r.bg(rgb(SELECTED)))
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
                  .on_click(cx.listener(move |v, _, w, cx| {
                    v.apply_mesh(
                      Action::Solo {
                        id: (!solo).then(|| other.clone()),
                      },
                      w,
                      cx,
                    )
                  })),
              )
          })),
      )
      .child(
        div()
          .flex_none()
          .px_3()
          .py_2()
          .text_size(px(11.))
          .text_color(rgb(MUTED))
          .child("Click a layer to isolate it."),
      )
  }

  fn mesh_stage(&self, p: &Panel, stack: bool, cx: &Context<Self>) -> Div {
    let mode = p.draw.mode;
    let s = p.shot();
    let n = p.current_frame();
    let at = n as f32 / (s.frames - 1).max(1) as f32;
    let pair = p
      .shown
      .as_ref()
      .filter(|f| f.request.shot == p.draw.shot && f.request.mode == mode);
    let time = n + s.start_frame;
    let sec = time / s.rate;
    let clock = format!("{:02}:{:02}:{:02}", sec / 60, sec % 60, time % s.rate);
    let pending = p.waiting() && !p.playing();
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
            ]
            .into_iter()
            .enumerate()
            .filter(|(_, (m, _, _))| *m != Mode::Source || p.has_reference())
            .map(|(i, (m, name, key))| {
              tab_button(("mesh-mode", i), name, mode == m)
                .tooltip(hint(format!("{name}    {key}")))
                .on_click(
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
          .when(pending, |r| {
            r.child(div().text_color(rgb(MUTED)).child("Rendering…"))
          })
          .child(div().text_color(rgb(GOLD)).mr_1().child(clock)),
      )
      .child(
        div()
          .flex_1()
          .min_h(px(0.))
          .flex()
          .gap(px(2.))
          .bg(rgb(BORDER))
          .when(stack, |r| r.flex_col())
          .map(|b| {
            if let Some(error) = &p.error {
              b.child(player_message(error.clone()))
            } else if let Some(pair) = pair {
              b.when_some(pair.left.clone(), |r, img| {
                r.child(frame_panel(
                  if mode == Mode::Source {
                    "ORIGINAL"
                  } else {
                    "RIGID"
                  },
                  Some(img),
                  MUTED,
                ))
              })
              .child(frame_panel("MOTION", Some(pair.right.clone()), ACCENT))
            } else {
              b.child(player_message("Preparing motion…"))
            }
          }),
      )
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
          .child(div().flex().flex_1().mx_2().child(self.slider(
            slider::Slider::Mesh(None),
            "mesh-position",
            at,
            "Motion frame".into(),
            "Scrub both pictures".into(),
            cx,
          )))
          .child(
            div()
              .w(px(79.))
              .text_right()
              .text_color(rgb(MUTED))
              .child(format!("{} / {}", n + 1, s.frames)),
          ),
      )
      .child(
        div()
          .px_3()
          .py_1()
          .id("motion-curves")
          .max_h(px(108.))
          .overflow_y_scroll()
          .flex_none()
          .border_t_1()
          .border_color(rgb(BORDER))
          .children(s.parameters.iter().enumerate().map(|(i, param)| {
            let color = CURVES[i % 4];
            div()
              .flex()
              .items_center()
              .gap_2()
              .h(px(25.))
              .child(
                div()
                  .w(px(83.))
                  .truncate()
                  .text_size(px(11.))
                  .text_color(rgb(color))
                  .child(param.label.clone()),
              )
              .child(div().flex_1().h_full().child(curve(
                param.samples.clone(),
                p.draw.strengths[i],
                at,
                color,
              )))
          })),
      )
  }

  pub(in crate::review) fn mesh_page(&self, w: &Window, cx: &Context<Self>) -> Stateful<Div> {
    let p = self.mesh.as_ref().unwrap();
    let size = w.viewport_size();
    let side = if size.width < px(980.) { 215. } else { 261. };
    let height =
      (size.height - px(132. + p.shot().parameters.len().min(4) as f32 * 25.)).max(px(1.));
    let [x, y] = p.shot().reference_size();
    let stack = (size.width - px(side)) / height < x as f32 / y as f32;
    div()
      .id("mesh-workspace")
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
      .child(
        div()
          .flex_1()
          .min_h(px(0.))
          .flex()
          .child(self.mesh_stage(p, stack, cx))
          .child(self.mesh_inspector(p, side, cx)),
      )
  }
}
