use super::*;

const BUTTON: f32 = 23.;
const GAP: f32 = 4.;

// The time at any horizontal coordinate must be the same on the scrubber,
// visible area, deformation traces and rigid pose channels.
pub(super) fn time_row(
  p: &Panel,
  label: impl IntoElement,
  chart: impl IntoElement,
  value: impl IntoElement,
) -> Div {
  let count =
    6 + usize::from(p.origin.is_some()) + usize::from(!p.shot().order_changes().is_empty());
  let leading = (BUTTON + GAP) * count as f32 - GAP;
  div()
    .flex()
    .items_center()
    .flex_none()
    .h(px(25.))
    .px(px(12.))
    .gap(px(8.))
    .child(
      div()
        .w(px(leading))
        .flex_none()
        .flex()
        .items_center()
        .child(label),
    )
    .child(chart)
    .child(
      div()
        .flex_none()
        .w(px(126.))
        .flex()
        .items_center()
        .justify_end()
        .child(value),
    )
}

fn transport_button(
  v: &Review,
  id: &'static str,
  icon: Icon,
  on: bool,
  tip: &'static str,
) -> Stateful<Div> {
  action_button(v, id, icon, on, tip).w(px(BUTTON))
}

impl Review {
  pub(super) fn motion_transport(&self, p: &Panel, at: f32, cx: &Context<Self>) -> Div {
    let s = p.shot();
    let n = p.current_frame();
    let can_frame = p.artwork_bounds().is_some();
    let (background_icon, background_tip, next) = backdrop_control(p.draw.backdrop);
    let controls = div()
      .flex()
      .items_center()
      .gap(px(GAP))
      .child(
        transport_button(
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
        transport_button(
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
        transport_button(self, "mesh-step-next", Icon::Next, false, "Next frame    →").on_click(
          cx.listener(|v, _, w, cx| v.apply_mesh(v.mesh.as_ref().unwrap().step(1), w, cx)),
        ),
      )
      .child(
        transport_button(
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
          transport_button(
            self,
            "mesh-entry",
            Icon::Match,
            n == frame,
            "Return to the animation frame at the original playhead",
          )
          .on_click(cx.listener(move |v, _, w, cx| v.apply_mesh(Action::Seek { frame }, w, cx))),
        )
      })
      .child(
        transport_button(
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
        transport_button(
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
          transport_button(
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
      });
    let scrubber = self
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
      }));
    let readout = div()
      .flex()
      .items_center()
      .gap_1()
      .child(
        div()
          .flex()
          .flex_col()
          .items_end()
          .text_color(rgb(MUTED))
          .child(format!("{} / {}", n + 1, s.frames))
          .when_some(p.origin.as_ref(), |d, o| {
            let t = o.positions.nearest[n];
            d.child(
              div()
                .text_size(px(11.))
                .text_color(rgb(if t.is_some() { ACCENT } else { MUTED }))
                .child(t.map_or_else(|| "Skipped".into(), format_time)),
            )
          }),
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
      });
    time_row(p, controls, scrubber, readout)
      .h(px(42.))
      .bg(rgb(PANEL))
  }
}
