//! Key navigation works with the Inspector folded. A track button selects
//! its section only when it can move to a key, and never opens a panel.
use super::*;

impl Review {
  pub(super) fn key_button(
    &self,
    section: Section,
    forward: bool,
    target: Option<u64>,
    lane_height: Option<f32>,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let (id, kind) = match (lane_height, section, forward) {
      (Some(_), Section::Camera, false) => ("camera-key-back", "camera keyframe"),
      (Some(_), Section::Camera, true) => ("camera-key-next", "camera keyframe"),
      (Some(_), Section::Speed, false) => ("speed-key-back", "speed keyframe"),
      (Some(_), Section::Speed, true) => ("speed-key-next", "speed keyframe"),
      _ => (
        if forward { "next-key" } else { "previous-key" },
        "keyframe",
      ),
    };
    let (icon, action, shortcut) = if forward {
      (Icon::KeyNext, "Next", "    ⌥↓")
    } else {
      (Icon::KeyBack, "Previous", "    ⌥↑")
    };
    let shortcut = if section == self.studio.section {
      shortcut
    } else {
      ""
    };
    let tip = match target {
      Some(ms) => format!("{action} {kind}{shortcut}    {}", format_time(ms)),
      None => format!("No {} {kind} in this shot", action.to_lowercase()),
    };
    let button = icon_button(id, icon, false, tip)
      .w(px(if lane_height.is_some() { 22. } else { 25. }))
      .h(px(lane_height.unwrap_or(23.) - 1.));
    if target.is_none() {
      return button.opacity(0.3).cursor_default();
    }
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor(id));
    button.on_click(cx.listener(move |v, _, w, cx| {
      let _ = v.step_inspector_key(section, forward, w, cx);
    }))
  }

  pub(in crate::review) fn motion_header(
    &self,
    section: Section,
    height: f32,
    cx: &Context<Self>,
  ) -> Div {
    let (id, label, color) = if section == Section::Camera {
      (
        "camera-track",
        if self.scene_camera_keys().is_empty() {
          "Camera"
        } else {
          "V1 cam"
        },
        ACCENT,
      )
    } else {
      ("speed-track", "Speed", SPEED)
    };
    let navigation = self.monitor_point().and_then(|(time, p)| {
      if self.comparison.active() || self.notes.composing() || self.notes.saving() {
        return None;
      }
      let keys = self.shot_key_times(p.row, section);
      Some(KeyNavigation::from_times(
        section,
        &keys,
        time,
        self.tape.timing().end_ms(p.row),
        self.tape_duration(),
      ))
    });
    let back = navigation.as_ref().and_then(|n| n.previous_ms);
    let next = navigation.as_ref().and_then(|n| n.next_ms);
    let title = div()
      .h_full()
      .flex_1()
      .flex()
      .pl(px(5.))
      .items_center()
      .text_color(rgb(if self.studio.section == section {
        color
      } else {
        TEXT
      }))
      .child(label);
    div()
      .h(px(height))
      .flex()
      .items_center()
      .border_b_1()
      .border_color(rgb(BASE))
      .bg(rgb(RAISED))
      .child(self.inspect_button(
        id,
        section,
        if section == Section::Camera {
          "Inspect the shot camera at the playhead".into()
        } else {
          format!("Inspect {label} at the playhead")
        },
        title,
        cx,
      ))
      .child(self.key_button(section, false, back, Some(height), cx))
      .child(self.key_button(section, true, next, Some(height), cx))
  }
}
