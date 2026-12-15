use super::*;

fn magnification(zoom: f32) -> String {
  let number = format!("{zoom:.2}");
  format!("{}×", number.trim_end_matches('0').trim_end_matches('.'))
}

impl Review {
  pub(in crate::review) fn viewer_shortcut(
    &mut self,
    event: &gpui::KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> bool {
    let key = &event.keystroke;
    let m = &key.modifiers;
    if self.comparison.active()
      || m.control
      || (self.current().is_none() && self.files.selected().is_none())
    {
      return false;
    }
    if key.key == "enter" && !m.shift && !m.alt && !m.platform {
      if !event.is_held {
        self.edit_viewer_time(window, cx);
      }
      return true;
    }
    if self.preview.is_some() && !m.platform {
      use tape::TimelineMarks::*;
      let action = match (key.key.as_str(), m.shift, m.alt) {
        ("i", false, false) => Some(In {}),
        ("o", false, false) => Some(Out {}),
        ("x", false, false) => Some(Shot {}),
        ("i", true, false) => Some(GoIn {}),
        ("o", true, false) => Some(GoOut {}),
        ("i", false, true) => Some(ClearIn {}),
        ("o", false, true) => Some(ClearOut {}),
        ("x", false, true) => Some(Clear {}),
        _ => None,
      };
      if let Some(action) = action {
        if !event.is_held {
          self.timeline_mark_action(action, window, cx);
        }
        return true;
      }
    }
    if key.key == "/" && !m.shift && !m.platform {
      if !event.is_held {
        if !m.alt && self.has_playable_marks() {
          self.preview_range(Audition::Once, window, cx);
        } else {
          self.preview_playhead(window, cx);
        }
      }
      return true;
    }
    let action = match (key.key.as_str(), m.shift, m.alt, m.platform) {
      ("g", true, false, false) => Self::toggle_viewer_tools,
      ("g", false, true, false) if !self.monitor_view().is_framing() => Self::toggle_guides,
      ("m", false, true, false) => Self::toggle_viewer_markers,
      ("0", false, false, true) => Self::fit_viewer,
      _ => return false,
    };
    if !event.is_held {
      action(self, cx);
    }
    true
  }

  fn toggle_guides(&mut self, cx: &mut Context<Self>) {
    let enabled = !self.active_panels().viewer.guides.enabled;
    self.apply_guide(
      GuideChange {
        enabled: Some(enabled),
        ..Default::default()
      },
      cx,
    );
  }

  fn apply_guide(&mut self, change: GuideChange, cx: &mut Context<Self>) {
    let settings = &mut self.active_panels_mut().viewer;
    settings.guides = settings.guides.updated(change);
    cx.notify();
  }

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
    compact: bool,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let settings = self.active_panels().viewer;
    let label = magnification(settings.zoom);
    let action = format!("Viewer zoom ({label}), guides and clip markers");
    let tip = format!("{action}    ⇧G · Scroll or pinch to zoom, drag to pan, ⌘0 to fit");
    let show_zoom = settings.zoom > 1. && !settings.tools;
    let control = if show_zoom && compact {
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
        settings.tools || show_zoom || self.composition_guides().is_some() || settings.markers,
        tip,
      )
      .when(show_zoom, |b| {
        b.w(px(66.)).gap_1().text_size(px(11.)).child(label)
      })
    };
    control.on_click(cx.listener(|v, _, _, cx| v.toggle_viewer_tools(cx)))
  }

  pub(in crate::review) fn viewer_tools(&self, width: Pixels, cx: &Context<Self>) -> Div {
    let settings = self.active_panels().viewer;
    let zoom = settings.zoom;
    let size = if width < px(530.) { px(25.) } else { px(30.) };
    let button = |id: &'static str, icon, label: &'static str, factor, enabled| {
      icon_button(id, icon, false, label).w(size).when_else(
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
      .child(self.guide_controls(size, cx))
      .child(div().flex_1())
      .child(self.viewer_marker_button(cx).w(size))
      .child(
        icon_button(
          "close-viewer-tools",
          Icon::Close,
          false,
          "Close viewer tools    ⇧G",
        )
        .w(size)
        .on_click(cx.listener(|v, _, _, cx| v.toggle_viewer_tools(cx))),
      )
  }
  fn guide_controls(&self, size: Pixels, cx: &Context<Self>) -> Div {
    let guides = self.active_panels().viewer.guides;
    let available = !self.monitor_view().is_framing();
    let tip = |action: &str| {
      if available {
        action.to_owned()
      } else {
        format!("{action}    Switch from Framing to Source or Program to use guides")
      }
    };
    let visibility = if guides.enabled {
      "Hide guides"
    } else {
      "Show guides"
    };
    let mut controls = div()
      .flex()
      .flex_none()
      .items_center()
      .gap(px(2.))
      .when(!available, |row| row.opacity(0.42))
      .child(
        icon_button(
          "guides",
          Icon::GuideVisibility,
          available && guides.enabled,
          if available {
            format!("{visibility}    ⌥G")
          } else {
            tip(visibility)
          },
        )
        .w(size)
        .when_else(
          available,
          |b| b.on_click(cx.listener(|v, _, _, cx| v.toggle_guides(cx))),
          |b| b.cursor_default(),
        ),
      );
    for (index, (icon, name, selected, change)) in [
      (
        Icon::Thirds,
        "Rule of thirds",
        guides.thirds,
        GuideChange {
          thirds: Some(!guides.thirds),
          ..Default::default()
        },
      ),
      (
        Icon::Crosshair,
        "Center crosshair",
        guides.center,
        GuideChange {
          center: Some(!guides.center),
          ..Default::default()
        },
      ),
      (
        Icon::ActionSafe,
        "Action safe (5% inset)",
        guides.action_safe,
        GuideChange {
          action_safe: Some(!guides.action_safe),
          ..Default::default()
        },
      ),
      (
        Icon::TitleSafe,
        "Title safe (10% inset)",
        guides.title_safe,
        GuideChange {
          title_safe: Some(!guides.title_safe),
          ..Default::default()
        },
      ),
    ]
    .into_iter()
    .enumerate()
    {
      controls = controls.child(
        icon_button(("guide", index), icon, selected, tip(name))
          .w(size)
          .when(selected && !guides.enabled, |b| b.opacity(0.55))
          .when_else(
            available,
            |b| b.on_click(cx.listener(move |v, _, _, cx| v.apply_guide(change, cx))),
            |b| b.cursor_default(),
          ),
      );
    }
    controls = controls.child(
      div()
        .flex_none()
        .mx(px(3.))
        .w(px(1.))
        .h(px(14.))
        .bg(rgb(BORDER)),
    );
    for (index, aspect) in Aspect::OPTIONS.into_iter().enumerate() {
      let label = aspect.label();
      let selected = guides.aspect == aspect;
      let action = format!("{label} aspect guide");
      let tip = tip(&action);
      let change = GuideChange {
        aspect: Some(if selected { Aspect::Original } else { aspect }),
        ..Default::default()
      };
      controls = controls.child(
        button(("guide-aspect", index), label, selected)
          .flex_none()
          .px_0()
          .w(px(36.))
          .h(px(26.))
          .text_size(px(11.))
          .role(gpui::Role::Button)
          .aria_label(action)
          .aria_description(tip.clone())
          .tooltip(hint(tip))
          .when(selected && !guides.enabled, |b| b.opacity(0.55))
          .when_else(
            available,
            |b| b.on_click(cx.listener(move |v, _, _, cx| v.apply_guide(change, cx))),
            |b| b.cursor_default(),
          ),
      );
    }
    controls
  }
}
