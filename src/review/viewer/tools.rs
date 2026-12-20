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
      ("g", false, true, false) if self.guides_available(self.tool_pane()) => Self::toggle_guides,
      ("m", false, true, false) => Self::toggle_viewer_markers,
      ("0", false, false, true) => Self::fit_viewer,
      _ => return false,
    };
    if !event.is_held && !(self.source_has_keys() && self.source_viewer_skim().is_some()) {
      action(self, cx);
    }
    true
  }

  fn toggle_guides(&mut self, cx: &mut Context<Self>) {
    if self.tool_pane() == Pane::Timeline && self.external_lens().is_some() {
      self.observer_guides(cx);
      return;
    }
    let enabled = !self.picture_settings(self.tool_pane()).guides.enabled;
    self.apply_guide(
      GuideChange {
        enabled: Some(enabled),
        ..Default::default()
      },
      cx,
    );
  }

  fn apply_guide(&mut self, change: GuideChange, cx: &mut Context<Self>) {
    let settings = self.picture_settings_mut(self.tool_pane());
    settings.guides = settings.guides.updated(change);
    cx.notify();
  }

  pub(in crate::review) fn toggle_viewer_tools(&mut self, cx: &mut Context<Self>) {
    let panels = self.active_panels_mut();
    panels.viewer_tools = !panels.viewer_tools;
    cx.notify();
  }

  pub(in crate::review) fn fit_viewer(&mut self, cx: &mut Context<Self>) {
    if self.tool_pane() == Pane::Timeline && self.external_lens().is_some() {
      self.observer_fit(cx);
      return;
    }
    self.zoom_viewer(self.tool_pane(), 0., None, cx);
  }

  pub(in crate::review) fn viewer_tools_button(
    &self,
    compact: bool,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    if self.external_lens().is_some() {
      return self.observer_tools_button("viewer-tools", cx);
    }
    let settings = self.active_panels().viewer;
    let label = magnification(settings.zoom);
    let action = format!("Viewer zoom ({label}), guides and clip markers");
    let tip = format!("{action}    ⇧G · Scroll or pinch to zoom, drag to pan, ⌘0 to fit");
    let tools = self.active_panels().viewer_tools;
    let show_zoom = settings.zoom > 1. && !tools;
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
        tools || show_zoom || self.composition_guides(Pane::Timeline).is_some() || settings.markers,
        tip,
      )
      .when(show_zoom, |b| {
        b.w(px(66.)).gap_1().text_size(px(11.)).child(label)
      })
    };
    control.on_click(cx.listener(|v, _, _, cx| v.toggle_viewer_tools(cx)))
  }

  // One tool strip leaves both pictures at equal height. Each header
  // can open it directly, even when its player does not own the keys.
  pub(in crate::review) fn pane_zoom_button(
    &self,
    pane: Pane,
    width: Pixels,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    if pane == Pane::Timeline && self.external_lens().is_some() {
      return self.observer_tools_button("timeline-zoom", cx);
    }
    let (id, name, color) = match pane {
      Pane::Source => ("source-zoom", "Source", source_viewer::SOURCE),
      Pane::Timeline => ("timeline-zoom", "Timeline", ACCENT),
    };
    let settings = self.picture_settings(pane);
    let label = if settings.zoom == 1. {
      "Fit".to_owned()
    } else {
      magnification(settings.zoom)
    };
    let active = self.show_viewer_tools() && pane == self.tool_pane();
    let action = format!("{name} zoom ({label}), guides and markers");
    let tip = format!("{action}    ⇧G · Scroll or pinch to zoom, drag to pan, ⌘0 to fit");
    let control = button(id, label, active)
      .role(gpui::Role::Button)
      .aria_label(action)
      .aria_description(tip.clone())
      .tooltip(hint(tip))
      .flex_none()
      .h(px(21.))
      .px_1()
      .text_size(px(if width < px(300.) { 10. } else { 11. }))
      .when(width >= px(360.), |d| {
        d.gap_1()
          .child(Icon::ViewerTools.glyph(color).size(px(14.)))
      })
      .when(
        active || settings.zoom > 1. || settings.markers || self.composition_guides(pane).is_some(),
        |d| d.text_color(rgb(color)),
      );
    #[cfg(feature = "visual-tests")]
    let control = control.child(self.measure_monitor(id));
    control.on_click(cx.listener(move |v, _, w, cx| {
      v.select_pane(pane, cx);
      v.active_panels_mut().viewer_tools = !active;
      v.focus_player(w, cx);
      cx.notify();
    }))
  }

  pub(in crate::review) fn viewer_tools(&self, width: Pixels, cx: &Context<Self>) -> Div {
    let pane = self.tool_pane();
    if pane == Pane::Timeline
      && let Some(lens) = self.external_lens()
    {
      return self.observer_tools(width, lens, cx);
    }
    let settings = self.picture_settings(pane);
    let (name, color) = match pane {
      Pane::Source => ("Source", source_viewer::SOURCE),
      Pane::Timeline => ("Timeline", ACCENT),
    };
    let zoom = settings.zoom;
    let size = if width < px(530.) { px(25.) } else { px(30.) };
    let button = |id: &'static str, icon, label: &'static str, factor, enabled| {
      let item = icon_button(id, icon, false, label).w(size);
      #[cfg(feature = "visual-tests")]
      let item = item.child(self.measure_monitor(id));
      item.when_else(
        enabled,
        |b| b.on_click(cx.listener(move |v, _, _, cx| v.zoom_viewer(pane, factor, None, cx))),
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
      .when(self.source_viewer_visible(), |bar| {
        bar
          .border_l_2()
          .border_color(rgb(color))
          .when(width >= px(610.), |bar| {
            bar.child(
              div()
                .flex_none()
                .text_color(rgb(color))
                .text_size(px(11.))
                .child(name),
            )
          })
      })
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
      .when(width >= px(760.), |bar| {
        bar.children(
          [("viewer-2x", 2.), ("viewer-4x", 4.), ("viewer-8x", 8.)].map(|(id, scale)| {
            let label = magnification(scale);
            let tip = format!("Set viewer magnification to {label}");
            let item = super::button(id, label, (zoom - scale).abs() < 0.001)
              .flex_none()
              .px_0()
              .w(px(30.))
              .h(px(23.))
              .text_size(px(11.))
              .role(gpui::Role::Button)
              .aria_label(tip.clone())
              .tooltip(hint(tip));
            #[cfg(feature = "visual-tests")]
            let item = item.child(self.measure_monitor(id));
            item
              .on_click(cx.listener(move |v, _, _, cx| v.zoom_viewer(pane, scale / zoom, None, cx)))
          }),
        )
      })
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
    let pane = self.tool_pane();
    let guides = self.picture_settings(pane).guides;
    let available = self.guides_available(pane);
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
