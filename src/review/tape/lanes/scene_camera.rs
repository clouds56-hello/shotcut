//! Scene camera keys run on the sequence clock across cuts and overlaps.
//! Use the Inspector's out-point convention and keep motion read-only.
use super::*;
use crate::scene::CameraKey;

impl Review {
  pub(in crate::review) fn scene_camera_keys(&self) -> &[CameraKey] {
    let Some(stage) = self.tape.recipe.scene.as_ref() else {
      return &[];
    };
    let end = self.tape.duration();
    let limit = stage.camera_keys.partition_point(|k| k.time_ms <= end);
    &stage.camera_keys[..limit]
  }

  pub(super) fn scene_camera_time(&self, index: usize) -> Option<u64> {
    let ms = self.scene_camera_keys().get(index)?.time_ms;
    let end = self.tape.duration();
    (ms <= end && end > 0).then(|| ms.min(end - 1))
  }

  pub(super) fn seek_scene_camera_key(&mut self, index: usize, cx: &mut Context<Self>) {
    if self.require_sequence_seek().is_err() || self.comparing_versions() {
      return;
    }
    if let Some(time) = self.scene_camera_time(index) {
      self.clear_skim(cx);
      self.inspect_layer("camera".into(), cx);
      self.seek_tape(time, 0., cx);
    }
  }

  pub(super) fn mark_scene_camera(
    &self,
    lanes: Lanes,
    width: f32,
    markers: &mut Markers,
  ) -> Option<(f32, f32)> {
    if lanes.scene == 0. {
      return None;
    }
    let viewport = self.tape.viewport;
    let keys = self.scene_camera_keys();
    let first = self.scene_camera_time(0)?;
    let last = self.scene_camera_time(keys.len() - 1)?;
    let start = first.max(viewport.start());
    let end = last.min(viewport.end());
    if start > end {
      return None;
    }
    let inset = 4_f32.min(width / 2.);
    let x = |time| (viewport.fraction(time) as f32 * width).clamp(inset, width - inset);
    let y = lanes.camera + lanes.scene * 0.5 + 0.5;
    let from = keys.partition_point(|k| k.time_ms < start);
    let playhead = self.scene_time();
    for index in from..keys.len() {
      let Some(ms) = self.scene_camera_time(index) else {
        break;
      };
      if ms > end || !viewport.contains(ms) {
        break;
      }
      let key = Key {
        lane: MotionLane::SceneCamera,
        row: None,
        group: None,
        index,
        ms,
      };
      markers.add(key, (x(ms), y), SCENE_CAMERA, true, playhead);
    }
    (end > start).then(|| (x(start), x(end)))
  }

  pub(in crate::review::tape) fn scene_camera_gap(
    &self,
    lanes: Lanes,
    width: f32,
    top: f32,
    cx: &Context<Self>,
  ) -> Option<Div> {
    if lanes.scene == 0. || width < 64. || self.comparing_versions() || self.comparison.active() {
      return None;
    }
    let view = self.tape.viewport;
    let keys = self.scene_camera_keys();
    let next = keys.partition_point(|k| k.time_ms < view.start());
    if self
      .scene_camera_time(next)
      .is_some_and(|t| view.contains(t))
    {
      return None;
    }
    let mut row = div()
      .absolute()
      .left_0()
      .right_0()
      .top(px(top + lanes.camera))
      .h(px(lanes.scene))
      .flex()
      .items_center()
      .px_1()
      .text_size(px(10.))
      .text_color(rgb(SCENE_CAMERA));
    for forward in [false, true] {
      let index = if forward {
        row = row.child(div().flex_1());
        next
      } else if let Some(i) = next.checked_sub(1) {
        i
      } else {
        continue;
      };
      let Some(time) = self.scene_camera_time(index) else {
        continue;
      };
      let (id, label) = if forward {
        ("scene-camera-gap-next", "next")
      } else {
        ("scene-camera-gap-prev", "previous")
      };
      let stamp = format_time(time);
      let tip = format!("Inspect the {label} scene camera key    {stamp}");
      let link = time_link(id, forward, width, stamp, tip)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |v, _, w, cx| {
          if v.scene_camera_time(index) == Some(time) {
            v.seek_scene_camera_key(index, cx);
            v.focus_player(w, cx);
          }
        }));
      #[cfg(feature = "visual-tests")]
      let link = link.child(self.measure_monitor(id));
      row = row.child(link);
    }
    Some(row)
  }

  pub(super) fn scene_camera_header(&self, height: f32, cx: &Context<Self>) -> Div {
    let active = self.scene_target() == Some("camera");
    let enabled = !self.comparing_versions() && self.require_sequence_seek().is_ok();
    let (previous, next) = if enabled {
      self.scene_camera_neighbors()
    } else {
      (None, None)
    };
    let step = |forward: bool, target: Option<u64>| {
      let (id, icon, name, shortcut) = if forward {
        ("scene-camera-key-next", Icon::KeyNext, "Next", "⌥↓")
      } else {
        ("scene-camera-key-back", Icon::KeyBack, "Previous", "⌥↑")
      };
      let tip = target.map_or_else(
        || format!("No {} scene camera key", name.to_lowercase()),
        |ms| {
          format!(
            "{name} scene camera key    {}    {}",
            format_time(ms),
            if active { shortcut } else { "" }
          )
        },
      );
      let b = icon_button(id, icon, false, tip)
        .w(px(22.))
        .h(px(height - 1.));
      if target.is_none() {
        return b.cursor_default().opacity(0.3);
      }
      #[cfg(feature = "visual-tests")]
      let b = b.child(self.measure_monitor(id));
      b.on_click(cx.listener(move |v, _, w, cx| {
        if v.require_sequence_seek().is_ok() && !v.comparing_versions() {
          v.clear_skim(cx);
          v.select_layer("camera".into(), w, cx);
          let _ = v.step_scene_key(forward, cx);
        }
      }))
    };
    let title = div()
      .id("scene-camera-track")
      .h_full()
      .flex()
      .flex_1()
      .pl(px(5.))
      .items_center()
      .text_color(rgb(if active { SCENE_CAMERA } else { TEXT }))
      .child("Scene")
      .tooltip(hint(format!(
        "Inspect the scene camera    {} keys across the sequence",
        self.scene_camera_keys().len()
      )))
      .when(!enabled, |d| d.opacity(0.4))
      .when(enabled, |d| {
        d.cursor_pointer()
          .hover(|d| d.bg(rgb(BORDER)))
          .on_click(cx.listener(|v, _, w, cx| v.select_layer("camera".into(), w, cx)))
      });
    #[cfg(feature = "visual-tests")]
    let title = title
      .relative()
      .child(self.measure_monitor("scene-camera-track"));
    div()
      .h(px(height))
      .flex()
      .items_center()
      .border_b_1()
      .border_color(rgb(BASE))
      .bg(rgb(RAISED))
      .child(title)
      .child(step(false, previous))
      .child(step(true, next))
  }
}
