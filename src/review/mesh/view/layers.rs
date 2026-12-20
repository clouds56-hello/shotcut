use super::*;

impl Review {
  pub(super) fn motion_layer_row(
    &self,
    p: &Panel,
    i: usize,
    show_order: bool,
    cx: &Context<Self>,
  ) -> Div {
    let s = p.shot();
    let frame = p.current_frame();
    let l = &s.layers[i];
    let selected = p.inspector.selected;
    let has_parameter = p.part_parameter(selected);
    let solo = p.draw.solo == Some(i);
    let on = p.draw.solo.map_or(p.draw.visible[i], |j| i == j);
    let focused = p.parts.slot() == Some(i);
    let rank = show_order.then(|| s.draw_rank(frame, i));
    let select_id = l.id.clone();
    let eye_id = l.id.clone();
    let solo_id = l.id.clone();
    let measure = |button: Stateful<Div>, _name: &str| {
      #[cfg(feature = "visual-tests")]
      if s.layer_slots().last() == Some(&i) {
        return button.relative().child(self.measure_monitor(_name));
      }
      button
    };
    let inspect = format!(
      "{} {}",
      if focused { "Deselect" } else { "Inspect" },
      l.label
    );
    let isolate = if solo {
      "Show the layer stack".to_owned()
    } else {
      format!("Isolate {}", l.label)
    };
    let grid = l.grid();
    let parent = l.support().map(|j| &s.layers[j]);
    let relation = parent
      .map(|q| format!("\nOn {}", q.label))
      .unwrap_or_default();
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
      .child(measure(
        icon_button(
          ("mesh-eye", i),
          if on { Icon::Original } else { Icon::Hidden },
          false,
          format!(
            "{} {} in preview    ⇧ Click to {}",
            if on { "Hide" } else { "Show" },
            l.label,
            if solo {
              "restore the layer stack"
            } else {
              "isolate"
            }
          ),
        )
        .w(px(24.))
        .opacity(if on { 1. } else { 0.46 })
        .on_click(cx.listener(move |v, e: &gpui::ClickEvent, w, cx| {
          let action = if e.modifiers().shift {
            Action::Solo {
              id: (!solo).then(|| eye_id.clone()),
            }
          } else {
            Action::Layer {
              id: eye_id.clone(),
              visible: !on,
            }
          };
          v.apply_mesh(action, w, cx)
        })),
        "mesh-top-eye",
      ))
      .child(measure(
        icon_button(
          ("mesh-solo", i),
          Icon::SoloPart,
          solo,
          format!("{isolate}    ⇧ Click the eye"),
        )
        .w(px(21.))
        .opacity(if solo { 1. } else { 0.68 })
        .on_click(cx.listener(move |v, _, w, cx| {
          v.apply_mesh(
            Action::Solo {
              id: (!solo).then(|| solo_id.clone()),
            },
            w,
            cx,
          )
        })),
        "mesh-top-solo",
      ))
      .child(measure(
        div()
          .id(("mesh-select-part", i))
          .role(gpui::Role::Button)
          .aria_label(inspect.clone())
          .tooltip(hint(format!(
            "{inspect}{relation}\n{}    H to highlight a selected part",
            l.id
          )))
          .flex_1()
          .min_w(px(0.))
          .flex()
          .items_center()
          .gap_1()
          .px_1()
          .h(px(26.))
          .rounded(px(3.))
          .cursor_pointer()
          .when(focused, |r| r.bg(rgb(SELECTED)))
          .hover(|r| r.bg(rgb(BORDER)))
          .text_color(rgb(if on { TEXT } else { MUTED }))
          .when(parent.is_some(), |d| {
            d.child(Icon::Surface.glyph(MUTED).size(px(13.)).flex_none())
          })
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
          .on_click(cx.listener(move |v, _, w, cx| {
            v.apply_mesh(
              Action::SelectPart {
                id: (!focused).then(|| select_id.clone()),
              },
              w,
              cx,
            )
          })),
        "mesh-top-part",
      ))
  }

  /// Navigate a painted surface without changing any visibility or solo flags.
  pub(super) fn surface_navigation(&self, p: &Panel, cx: &Context<Self>) -> Option<Div> {
    let s = p.shot();
    let slot = p.parts.slot()?;
    let l = &s.layers[slot];
    let root = l.support().unwrap_or(slot);
    let children = s.attachments(root).collect::<Vec<_>>();
    let first = *children.first()?;
    let target = &s.layers[if slot == root { first } else { root }];
    let id = target.id.clone();
    let action = format!("Inspect {}", target.label);
    let (text, tip) = if let Some([x, y, w, h]) = l.surface_cells() {
      let area = if let Some([cols, rows]) = target.grid() {
        format!("{w}×{h} cells at ({x}, {y}) on a {cols}×{rows} grid")
      } else {
        "Full surface".to_string()
      };
      (
        format!("On {}", target.label),
        format!(
          "{action} · {}\n{area}\nFollows motion, depth and opacity",
          target.id
        ),
      )
    } else {
      let n = children.len();
      let labels = children
        .iter()
        .take(5)
        .map(|&i| s.layers[i].label.as_str())
        .collect::<Vec<_>>()
        .join(", ");
      (
        format!("{n} attached · {}", target.label),
        format!(
          "{action} · {}\nAttached artwork · {labels}{}",
          target.id,
          if n > 5 { "…" } else { "" }
        ),
      )
    };
    let link = div()
      .id("mesh-surface")
      .role(gpui::Role::Button)
      .aria_label(action)
      .aria_description(tip.clone())
      .tooltip(hint(tip))
      .relative()
      .cursor_pointer()
      .flex_1()
      .min_w(px(0.))
      .flex()
      .items_center()
      .gap_1()
      .h(px(20.))
      .rounded(px(3.))
      .text_color(rgb(ACCENT))
      .hover(|r| r.bg(rgb(BORDER)))
      .child(Icon::Surface.glyph(ACCENT).size(px(13.)).flex_none())
      .child(div().flex_1().min_w(px(0.)).truncate().child(text))
      .on_click(cx.listener(move |v, _, w, cx| {
        v.apply_mesh(
          Action::SelectPart {
            id: Some(id.clone()),
          },
          w,
          cx,
        )
      }));
    #[cfg(feature = "visual-tests")]
    let link = link.child(self.measure_monitor("mesh-surface"));
    let index = children
      .iter()
      .position(|&i| i == slot)
      .filter(|_| children.len() > 1);
    Some(
      div()
        .h(px(22.))
        .flex_none()
        .flex()
        .items_center()
        .gap_1()
        .child(link)
        .when_some(index, |d, idx| {
          let next = &s.layers[children[(idx + 1) % children.len()]];
          let id = next.id.clone();
          d.child(format!("{}/{}", idx + 1, children.len())).child(
            action_button(
              self,
              "mesh-surface-next",
              Icon::Next,
              false,
              format!("Inspect next attachment · {}", next.label),
            )
            .size(px(20.))
            .on_click(cx.listener(move |v, _, w, cx| {
              v.apply_mesh(
                Action::SelectPart {
                  id: Some(id.clone()),
                },
                w,
                cx,
              )
            })),
          )
        }),
    )
  }

  // An isolated layer can fall outside the parameter filter. Keep its name
  // and the way back to the stack in view even when its row isn't visible.
  pub(super) fn motion_isolation(&self, p: &Panel, cx: &Context<Self>) -> Div {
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
}
