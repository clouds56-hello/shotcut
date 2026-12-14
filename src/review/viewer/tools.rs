use super::*;

fn magnification(zoom: f32) -> String {
  let number = format!("{zoom:.2}");
  format!("{}×", number.trim_end_matches('0').trim_end_matches('.'))
}

impl Review {
  pub(in crate::review) fn toggle_viewer_tools(&mut self, cx: &mut Context<Self>) {
    let settings = &mut self.active_panels_mut().viewer;
    settings.tools = !settings.tools;
    cx.notify();
  }

  pub(in crate::review) fn fit_viewer(&mut self, cx: &mut Context<Self>) {
    self.zoom_viewer(0., None, cx);
  }

  pub(in crate::review) fn viewer_tools_button(
    &self,
    width: Pixels,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let settings = self.active_panels().viewer;
    let label = magnification(settings.zoom);
    let action = format!("Viewer zoom ({label})");
    let tip = format!("{action}    ⇧G · Scroll or pinch to zoom, drag to pan, ⌘0 to fit");
    let show_zoom = settings.zoom > 1. && !settings.tools;
    let control = if show_zoom && width < px(530.) {
      button("viewer-tools", label, true)
        .role(gpui::Role::Button)
        .aria_label(action)
        .aria_description(tip.clone())
        .tooltip(hint(tip))
        .flex_none()
        .px_0()
        .w(px(40.))
        .text_size(px(11.))
    } else {
      icon_button(
        "viewer-tools",
        Icon::ViewerTools,
        settings.tools || show_zoom,
        tip,
      )
      .when(show_zoom, |b| {
        b.w(px(66.)).gap_1().text_size(px(11.)).child(label)
      })
    };
    control.on_click(cx.listener(|v, _, _, cx| v.toggle_viewer_tools(cx)))
  }

  pub(in crate::review) fn viewer_tools(&self, cx: &Context<Self>) -> Div {
    let settings = self.active_panels().viewer;
    let zoom = settings.zoom;
    let button = |id: &'static str, icon, label: &'static str, factor, enabled| {
      icon_button(id, icon, false, label).when_else(
        enabled,
        |b| b.on_click(cx.listener(move |v, _, _, cx| v.zoom_viewer(factor, None, cx))),
        |b| b.opacity(0.4).cursor_default(),
      )
    };
    div()
      .flex_none()
      .h(px(TOOLS_HEIGHT))
      .flex()
      .items_center()
      .gap_1()
      .px_2()
      .border_b_1()
      .border_color(rgb(BORDER))
      .bg(rgb(PANEL))
      .child(button(
        "viewer-out",
        Icon::ZoomOut,
        "Zoom viewer out",
        0.5,
        zoom > 1.,
      ))
      .child(
        div()
          .w(px(40.))
          .text_size(px(12.))
          .text_color(rgb(TEXT))
          .text_center()
          .child(magnification(zoom)),
      )
      .child(button(
        "viewer-in",
        Icon::ZoomIn,
        "Zoom viewer in",
        2.,
        zoom < MAX_ZOOM,
      ))
      .child(button(
        "viewer-fit",
        Icon::Fit,
        "Fit viewer    ⌘0",
        0.,
        zoom > 1.,
      ))
      .child(div().flex_1())
      .child(
        icon_button(
          "close-viewer-tools",
          Icon::Close,
          false,
          "Close viewer tools    ⇧G",
        )
        .on_click(cx.listener(|v, _, _, cx| v.toggle_viewer_tools(cx))),
      )
  }
}
