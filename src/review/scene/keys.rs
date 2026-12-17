//! Pose keys are local to the layer. Camera and V1 keys are on the sequence
//! clock. Jumping to a terminal key must stay inside the selected picture.
use super::layers::measured;
use super::navigation::Controls;
use super::view::{info, line, surface_at};
use super::*;
use crate::scene::PoseKey;

#[derive(Default)]
pub(super) struct Keys {
  previous: Option<u64>,
  next: Option<u64>,
  current: bool,
  count: usize,
}

impl Keys {
  fn at(times: impl Iterator<Item = u64>, pos: u64, start: u64, end: u64) -> Self {
    let mut keys = Self::default();
    for local in times {
      let ms = start.saturating_add(local);
      if ms > end {
        break;
      }
      keys.count += 1;
      keys.current |= ms == pos;
      let seek = ms.min(end.saturating_sub(1));
      if seek < pos {
        keys.previous = Some(seek)
      }
      if seek > pos && keys.next.is_none() {
        keys.next = Some(seek)
      }
    }
    keys
  }

  fn target(&self, forward: bool) -> Option<u64> {
    if forward { self.next } else { self.previous }
  }
}

impl Review {
  fn scene_keys(&self, selected: &str) -> Keys {
    let Some(stage) = self.tape.recipe.scene.as_deref() else {
      return Keys::default();
    };
    let at = self.scene_time();
    let end = self.tape.duration();
    if selected == "camera" {
      return Keys::at(stage.camera_keys.iter().map(|k| k.time_ms), at, 0, end);
    }
    let p = stage.entries().find(|p| p.id == selected);
    let (s, _) = surface_at(stage, p, at);
    let (start, end) = p.map_or((0, end), |p| (p.start_ms, p.end_ms.min(end)));
    Keys::at(s.keys.iter().map(|k| k.time_ms), at, start, end)
  }

  pub(in crate::review) fn step_scene_key(
    &mut self,
    forward: bool,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let selected = self
      .scene_target()
      .ok_or("Open the layer inspector first.")?;
    let time = self
      .scene_keys(selected)
      .target(forward)
      .ok_or("No layer key in that direction.")?;
    self.seek_tape(time, 0., cx);
    Ok(())
  }

  fn toggle_scene_key(&mut self, cx: &mut Context<Self>) {
    let Some(selected) = self.scene_target() else {
      return;
    };
    let empty = Stage::default();
    let stage = self.tape.recipe.scene.as_deref().unwrap_or(&empty);
    let at = self.scene_time();
    let edit = if selected == "camera" {
      let camera = stage.camera_at(at);
      let mut keys = stage.camera_keys.clone();
      match keys.binary_search_by_key(&at, |k| k.time_ms) {
        Ok(i) => {
          keys.remove(i);
        }
        Err(i) => keys.insert(
          i,
          CameraKey {
            time_ms: at,
            camera,
          },
        ),
      }
      Change::Camera {
        camera: if keys.is_empty() {
          camera
        } else {
          stage.camera
        },
        keys: Some(keys),
      }
    } else {
      let item = stage.entries().find(|p| p.id == selected);
      let (s, local) = surface_at(stage, item, at);
      let pose = s.pose_at(local);
      let mut keys = s.keys.clone();
      match keys.binary_search_by_key(&local, |k| k.time_ms) {
        Ok(i) => {
          keys.remove(i);
        }
        Err(i) => keys.insert(
          i,
          PoseKey {
            time_ms: local,
            pose,
          },
        ),
      }
      let patch = if keys.is_empty() {
        json!({"keys":[],"pose":pose})
      } else {
        json!({"keys":keys})
      };
      if item.is_none() {
        Change::Primary { patch }
      } else {
        Change::Patch {
          id: selected.into(),
          patch: json!({"surface":patch}),
        }
      }
    };
    self.scene_change(edit, cx)
  }

  pub(super) fn layer_key_row(&self, selected: &str, cx: &Context<Self>) -> Div {
    let keys = self.scene_keys(selected);
    let step = |forward| {
      let (id, icon, label) = if forward {
        ("scene-next-key", Icon::KeyNext, "Next key    ⌥↓")
      } else {
        ("scene-prev-key", Icon::KeyBack, "Previous key    ⌥↑")
      };
      let ms = keys.target(forward);
      let tip = ms.map_or_else(
        || "No more keys in this direction".into(),
        |t| format!("{label}   {}", format_time(t)),
      );
      measured(self, id, icon_button(id, icon, false, tip))
        .when(ms.is_none(), |b| b.opacity(0.42).cursor_default())
        .when(ms.is_some(), |b| {
          b.on_click(cx.listener(move |v, _, w, cx| {
            let _ = v.step_scene_key(forward, cx);
            v.focus_player(w, cx)
          }))
        })
    };
    let toggle = icon_button(
      "scene-key",
      Icon::Key,
      keys.current,
      if keys.current {
        "Remove key at the playhead"
      } else {
        "Add a key at the playhead"
      },
    );
    let toggle = measured(self, "scene-key", toggle)
      .when(!self.can_trim(), |b| b.opacity(0.42).cursor_default())
      .when(self.can_trim(), |b| {
        b.on_click(cx.listener(|v, _, _, cx| v.toggle_scene_key(cx)))
      });
    let label = if selected == "camera" {
      "Camera"
    } else {
      "Pose"
    };
    line()
      .child(info(format!("{label} keys · {}", keys.count)))
      .child(step(false))
      .child(toggle)
      .child(step(true))
  }

  pub(super) fn placement_range(&self, p: &Placement, cx: &Context<Self>) -> Div {
    let end = p.end_ms.min(self.tape.duration());
    let jump = |id: &'static str, icon, tip: &'static str, ms: u64| {
      let b = icon_button(id, icon, false, tip).w(px(22.)).h(px(22.));
      measured(self, id, b).on_click(cx.listener(move |v, _, w, cx| {
        v.seek_tape(ms, 0., cx);
        v.focus_player(w, cx)
      }))
    };
    let times = format!("{} – {}", format_time(p.start_ms), format_time(p.end_ms));
    line()
      .gap(px(2.))
      .children(self.placement_button(false, Controls::Range, cx))
      .child(jump(
        "scene-in",
        Icon::MarkIn,
        "Go to the start of this layer",
        p.start_ms,
      ))
      .child(
        info(times.clone())
          .text_center()
          .text_color(rgb(MUTED))
          .id("scene-times")
          .tooltip(hint(times)),
      )
      .child(jump(
        "scene-out",
        Icon::MarkOut,
        "Go to the last moment of this layer",
        end.saturating_sub(1),
      ))
      .children(self.placement_button(true, Controls::Range, cx))
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn pose_navigation_uses_the_placement_clock_and_stays_inside_its_cut() {
    let keys = Keys::at([0, 130, 300, 340].into_iter(), 530, 400, 700);
    assert_eq!(
      (keys.previous, keys.current, keys.next, keys.count),
      (Some(400), true, Some(699), 3)
    );
    let keys = Keys::at([0, 300].into_iter(), 699, 400, 700);
    assert_eq!((keys.previous, keys.next), (Some(400), None));
  }
}
