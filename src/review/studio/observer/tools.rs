//! In an outside view the existing viewer toolbar belongs to the observer.
//! Source zoom and the Program crop remain separate.
use super::*;
use crate::review::source_viewer::Pane;

impl Review {
  pub(in crate::review) fn observer_fit(&mut self, cx: &mut Context<Self>) {
    self.adjust_observer(
      Change {
        reset: true,
        ..Default::default()
      },
      cx,
    );
  }

  pub(in crate::review) fn observer_guides(&mut self, cx: &mut Context<Self>) {
    let visible = self.review_settings().hide_guides;
    self.adjust_observer(
      Change {
        guides: Some(visible),
        ..Default::default()
      },
      cx,
    );
  }

  pub(in crate::review) fn observer_tools_button(
    &self,
    id: &'static str,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let active = self.show_viewer_tools() && self.tool_pane() == Pane::Timeline;
    let b = icon_button(
      id,
      Icon::ViewerTools,
      active,
      "Observer tools    ⇧G · Reset view with ⌘0",
    );
    #[cfg(feature = "visual-tests")]
    let b = b.child(self.measure_monitor(id));
    b.on_click(cx.listener(move |v, _, w, cx| {
      v.select_pane(Pane::Timeline, cx);
      v.active_panels_mut().viewer_tools = !active;
      v.focus_player(w, cx);
      cx.notify();
    }))
  }

  fn observer_angle(
    &self,
    id: &'static str,
    label: &'static str,
    angles: [f32; 2],
    lens: Lens,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let [yaw, pitch] = angles;
    let active = (lens.yaw_deg - yaw).abs() < 0.05 && (lens.pitch_deg - pitch).abs() < 0.05;
    let tip = format!("Observe the scene from the {}", label.to_lowercase());
    let b = button(id, label, active)
      .role(gpui::Role::Button)
      .aria_label(tip.clone())
      .tooltip(hint(tip))
      .text_size(px(11.))
      .px(px(7.))
      .h(px(23.));
    #[cfg(feature = "visual-tests")]
    let b = b.child(self.measure_monitor(id));
    b.on_click(cx.listener(move |v, _, w, cx| {
      v.adjust_observer(
        Change {
          yaw_deg: Some(yaw),
          pitch_deg: Some(pitch),
          pan: Some([0., 0.]),
          ..Default::default()
        },
        cx,
      );
      v.focus_player(w, cx);
    }))
  }

  // This readout follows the sampled taking camera. Zoom controls on the
  // other side of the bar always belong to the independent observer.
  fn camera_readout(&self, width: Pixels, lens: Lens) -> Option<Stateful<Div>> {
    let scene = lens.perspective == Perspective::Scene;
    let room = f32::from(width) - if scene { 404. } else { 235. };
    if room < 176. {
      return None;
    }
    let monitor = self.studio.monitor.as_ref()?;
    let d = monitor
      .drawing
      .as_deref()
      .filter(|d| d.at_ms == self.scene_time())?;
    let c = d.camera;
    let name = if d.flat { "V1 framing" } else { "Scene camera" };
    let position = format!("X {:.2}  Y {:.2}  Z {:.2}", c.x, c.y, c.z);
    let angle = format!(
      "Rotation {:.1}°  {:.1}°  {:.1}°",
      c.rotation[0], c.rotation[1], c.rotation[2]
    );
    let title = format!("{name}   ·   {:.2}×\n{position}\n{angle}", c.zoom);
    let mut text = position;
    if room >= 238. {
      text.push_str(&format!("   {:.2}×", c.zoom));
    }
    if room >= 450. {
      text.push_str(&format!("   {angle}"));
    }
    Some(
      div()
        .id("observer-camera-readout")
        .min_w(px(0.))
        .flex()
        .items_center()
        .gap(px(5.))
        .aria_label(title.clone())
        .tooltip(hint(title))
        .child(Icon::Camera.glyph(GOLD).size(px(14.)).flex_none())
        .when(room >= 318., |d| {
          d.child(div().text_size(px(11.)).text_color(rgb(GOLD)).child(name))
        })
        .child(
          timecode(text)
            .min_w(px(0.))
            .truncate()
            .text_size(px(11.))
            .text_color(rgb(TEXT)),
        ),
    )
  }

  pub(in crate::review) fn observer_tools(
    &self,
    width: Pixels,
    lens: Lens,
    cx: &Context<Self>,
  ) -> Div {
    let zoom = |id: &'static str, icon: Icon, label: &'static str, factor: f32| {
      let b = icon_button(id, icon, false, label).w(px(26.)).h(px(24.));
      #[cfg(feature = "visual-tests")]
      let b = b.child(self.measure_monitor(id));
      let enabled = if factor < 1. {
        lens.zoom > 0.15
      } else {
        lens.zoom < 10.
      };
      b.when_else(
        enabled,
        |b| {
          b.on_click(cx.listener(move |v, _, w, cx| {
            if let Some(lens) = v.external_lens() {
              v.adjust_observer(pointer::zoomed(lens, factor, [0.5, 0.5]), cx)
            }
            v.focus_player(w, cx);
          }))
        },
        |b| b.cursor_default().opacity(0.35),
      )
    };
    div()
      .flex_none()
      .h(px(viewer::TOOLS_HEIGHT))
      .flex()
      .items_center()
      .gap(px(4.))
      .px_2()
      .border_b_1()
      .border_color(rgb(BORDER))
      .bg(rgb(PANEL))
      .when(width >= px(485.), |d| {
        d.child(
          div()
            .text_size(px(11.))
            .text_color(rgb(ACCENT))
            .child("Observer"),
        )
      })
      .child(zoom("viewer-out", Icon::ZoomOut, "Zoom observer out", 0.8))
      .child(
        timecode(format!("{:.0}%", lens.zoom * 100.))
          .text_size(px(11.))
          .text_color(rgb(TEXT)),
      )
      .child(zoom("viewer-in", Icon::ZoomIn, "Zoom observer in", 1.25))
      .child(
        icon_button(
          "viewer-fit",
          Icon::Fit,
          false,
          "Reset observer position    ⌘0",
        )
        .on_click(cx.listener(|v, _, _, cx| v.observer_fit(cx))),
      )
      .when(
        lens.perspective == Perspective::Scene && width >= px(330.),
        |d| {
          d.child(self.observer_angle("observer-front", "Front", [0., 0.], lens, cx))
            .child(self.observer_angle("observer-side", "Side", [90., 0.], lens, cx))
            .child(self.observer_angle("observer-top", "Top", [0., 89.], lens, cx))
        },
      )
      .child(div().flex_1())
      .children(self.camera_readout(width, lens))
      .child(
        icon_button(
          "close-observer-tools",
          Icon::Close,
          false,
          "Close observer tools    ⇧G",
        )
        .on_click(cx.listener(|v, _, _, cx| v.toggle_viewer_tools(cx))),
      )
  }
}
