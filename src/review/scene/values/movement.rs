//! Resolve a move against the actual composed frame. Do not confuse the
//! output picture, the input's playback clock or the viewer zoom.
use super::*;
use crate::render::View;
use crate::review::scene::{layers, pick::Outline};

#[derive(Clone, Copy)]
pub(in crate::review::scene) struct Plane {
  frame_ms: u64,
  camera: Camera,
  world: bool,
  visible: Pose,
  control: Pose,
  weight: f32,
}

impl Plane {
  pub(in crate::review::scene) fn at(
    stage: &Stage,
    id: &str,
    time_ms: u64,
    duration: u64,
    key: bool,
  ) -> Result<Self, String> {
    let (surface, start, end) = match id {
      "camera" => return Err("Choose a picture to move in Program.".into()),
      "primary" => (&stage.primary, 0, duration),
      _ => {
        let (track, p) = stage
          .tracks
          .iter()
          .find_map(|t| t.placements.iter().find(|p| p.id == id).map(|p| (t, p)))
          .ok_or("Unknown placement.")?;
        if track.hidden {
          return Err("Enable the picture track first.".into());
        }
        (&p.surface, p.start_ms, p.end_ms.min(duration))
      }
    };
    if start >= end || !(start..=end).contains(&time_ms) {
      return Err("Choose a time on the selected picture.".into());
    }
    let frame_ms = time_ms.min(end - 1);
    let local = time_ms - start;
    let visible = surface.pose_at(frame_ms - start);
    if surface.hidden || visible.opacity <= 0. {
      return Err("The selected picture is hidden at this frame.".into());
    }
    // If this is an end key, its contribution on the last visible frame
    // is one interpolation step short of full weight.
    let weight = if time_ms > frame_ms && (key || !surface.keys.is_empty()) {
      let previous = surface
        .keys
        .iter()
        .rev()
        .find(|k| k.time_ms < local)
        .map_or(0, |k| k.time_ms);
      let span = local - previous;
      if span < 2 {
        return Err("Move the key on the last visible frame instead.".into());
      }
      (span - 1) as f32 / span as f32
    } else {
      1.
    };
    Ok(Self {
      frame_ms,
      camera: stage.camera_at(frame_ms),
      world: surface.world,
      visible,
      control: surface.pose_at(local),
      weight,
    })
  }

  pub(in crate::review::scene) fn moved(
    &self,
    from: [f32; 2],
    to: [f32; 2],
  ) -> Result<Position, String> {
    let [dx, dy] = self
      .visible
      .point_delta(self.camera, self.world, from, to)
      .ok_or("Start inside the selected picture and move to a visible point on Program.")?;
    let pos = Position {
      x: self.control.x + dx / self.weight,
      y: self.control.y + dy / self.weight,
    };
    if !pos.apply(self.control).valid() {
      return Err("This move is outside the scene limits.".into());
    }
    Ok(pos)
  }

  fn outline(&self, position: Option<Position>) -> Vec<[f32; 2]> {
    let mut pose = self.visible;
    if let Some(p) = position {
      pose.x += (p.x - self.control.x) * self.weight;
      pose.y += (p.y - self.control.y) * self.weight;
    }
    pose.project(self.camera, self.world, 16. / 9.).outline()
  }
}

#[derive(Clone, Copy, PartialEq)]
pub(in crate::review::scene) struct Position {
  x: f32,
  y: f32,
}
impl Position {
  pub(in crate::review::scene) fn fields(self) -> Fields {
    Fields::from([(X, self.x), (Y, self.y)])
  }
  fn apply(self, pose: Pose) -> Pose {
    Pose {
      x: self.x,
      y: self.y,
      ..pose
    }
  }
}

pub(in crate::review) struct Slide {
  plane: Plane,
  id: String,
  generation: u64,
  time_ms: u64,
  from: [f32; 2],
  to: [f32; 2],
  position: Option<Position>,
}

impl Slide {
  pub(super) fn trial(&self) -> Option<Trial> {
    let position = self.position?;
    if position.apply(self.plane.control) == self.plane.control {
      return None;
    }
    Some(Trial {
      generation: self.generation,
      id: self.id.clone(),
      time_ms: self.time_ms,
      frame_ms: self.plane.frame_ms,
      values: position.fields(),
    })
  }

  pub(super) fn sample(&self) -> Sample {
    let p = self.plane.control;
    Sample::Pose(self.position.map_or(p, |xy| xy.apply(p)))
  }
}

impl Review {
  fn move_plane(&self, id: &str) -> Result<Plane, String> {
    if self.external_lens().is_some() {
      return Err(
        "Switch to Camera to move a layer. Dragging here moves only the observer.".into(),
      );
    }
    if self.monitor_view() != View::Program
      || self.tape.layers.pin_preview.is_some()
      || self.mesh.is_some()
    {
      return Err("Return to Program to move a picture.".into());
    }
    let empty = Stage::default();
    let stage = self.tape.recipe.scene.as_deref().unwrap_or(&empty);
    if !self.layer_filter().is_empty()
      && !layers::monitored_rows(stage, self.scene_time(), false, self.layer_filter())
        .iter()
        .any(|row| row.id() == id && !row.hidden)
    {
      return Err("Show this picture in the monitor before moving it.".into());
    }
    Plane::at(
      stage,
      id,
      self.scene_edit_time(id),
      self.tape.duration(),
      false,
    )
  }

  pub(in crate::review) fn moving_layer(&self) -> bool {
    self.tape.layers.move_id.is_some()
      && self.tape.layers.move_id.as_deref() == self.scene_target()
      && self.monitor_view() == View::Program
      && self.external_lens().is_none()
      && self.tape.layers.pin_preview.is_none()
      && self.mesh.is_none()
      && self.active_panels().inspector
      && !self.active_panels().cinema
      && self.scene_entry.is_none()
      && self.transport_rate() == 0.
  }

  pub(in crate::review) fn check_scene_move(&mut self, w: &Window, cx: &mut Context<Self>) {
    if self.tape.layers.move_id.is_none() && self.viewer.slide.is_none() {
      return;
    }
    let enabled = self.moving_layer()
      && self.panel_layout(w.viewport_size().width).inspector > 0
      && self
        .scene_target()
        .is_some_and(|id| self.move_plane(id).is_ok());
    if self.viewer.slide.is_some()
      && (!enabled || !self.offscreen && !w.is_window_active() || !self.move_unchanged())
    {
      self.cancel_view_pan(cx)
    }
    if !enabled {
      self.tape.layers.move_id = None;
    }
  }

  fn move_unchanged(&self) -> bool {
    self.viewer.slide.as_ref().is_some_and(|d| {
      self.media_generation == d.generation
        && self.scene_time() == d.plane.frame_ms
        && self.scene_target() == Some(d.id.as_str())
        && self.scene_edit_time(&d.id) == d.time_ms
    })
  }

  pub(in crate::review) fn scene_move_state(&self) -> Value {
    if !self.moving_layer() {
      return Value::Null;
    }
    let Some(id) = self.scene_target() else {
      return Value::Null;
    };
    let drag = self.viewer.slide.as_ref();
    json!({"id":id,"time_ms":self.scene_edit_time(id),"dragging":drag.is_some(),
      "from":drag.map(|d|d.from),"to":drag.map(|d|d.to),
      "values":drag.and_then(|d|d.position.map(Position::fields)),
      "preview":self.scene_preview_state()})
  }

  pub(in crate::review::scene) fn move_button(
    &self,
    id: &str,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let active = self.moving_layer();
    let plane = self.move_plane(id).and_then(|p| {
      if p.outline(None).len() >= 3 {
        Ok(p)
      } else {
        Err("Bring the picture into view with X and Y first.".into())
      }
    });
    let enabled = active || (self.can_trim() && plane.is_ok());
    let hint = if active {
      "Stop moving the layer    Esc".to_string()
    } else if let Err(e) = plane {
      e
    } else {
      "Move this layer in Program · Drag inside its outline".to_string()
    };
    let button = icon_button("scene-move", Icon::MoveLayer, active, hint);
    layers::measured(self, "scene-move", button)
      .when(!enabled, |b| b.opacity(0.4).cursor_default())
      .when(enabled, |b| {
        b.on_click(cx.listener(move |v, _, w, cx| {
          if active {
            v.tape.layers.move_id = None;
          } else {
            v.pause_for_input(cx);
            v.clear_skim(cx);
            v.tape.layers.picker = Default::default();
            v.tape.layers.move_id = v.scene_target().map(str::to_owned);
            v.tape.layers.error = None;
          }
          v.focus_player(w, cx);
          cx.notify();
        }))
      })
  }

  pub(in crate::review::scene) fn move_outline(&self) -> Option<Outline> {
    let id = self.scene_target()?;
    let plane = self.move_plane(id).ok()?;
    let pos = self.viewer.slide.as_ref().and_then(|m| m.position);
    Some(Outline {
      polygon: plane.outline(pos),
      color: GOLD,
      label: None,
    })
  }

  // Keep the picture clear for alignment, even in a narrow comparison.
  pub(in crate::review) fn scene_readout(&self, space: f32) -> Option<String> {
    if !self.moving_layer() {
      return self
        .scene_preview_label()
        .filter(|_| self.layer_comparison().is_none())
        .map(str::to_owned);
    }
    let Some(p) = self.viewer.slide.as_ref().and_then(|d| d.position) else {
      return Some(
        if space < 156. {
          "Move    Esc"
        } else {
          "Drag inside the outline    Esc"
        }
        .into(),
      );
    };
    let status = match self.scene_preview_state() {
      Some("pending") => "Updating…",
      Some("error") => return Some("Preview unavailable    Esc".into()),
      Some("ready") => "Preview",
      _ => "Move",
    };
    let xy = format!("X {:.4}   Y {:.4}", p.x, p.y);
    Some(if space < 122. {
      status.into()
    } else if space < 188. {
      xy
    } else {
      format!("{status}    {xy}")
    })
  }

  pub(in crate::review) fn begin_scene_move(
    &mut self,
    from: [f32; 2],
    cx: &mut Context<Self>,
  ) -> bool {
    let Some(id) = self.scene_target() else {
      return false;
    };
    if !self.can_trim() {
      return false;
    }
    let Ok(plane) = self.move_plane(id) else {
      return false;
    };
    if let Err(message) = plane.moved(from, from) {
      self.tape.layers.error = Some(message);
      cx.notify();
      return false;
    }
    self.viewer.slide = Some(Slide {
      plane,
      id: id.to_string(),
      generation: self.media_generation,
      time_ms: self.scene_edit_time(id),
      from,
      to: from,
      position: None,
    });
    self.tape.layers.error = None;
    true
  }

  pub(in crate::review) fn drag_scene_move(&mut self, to: [f32; 2], cx: &mut Context<Self>) {
    let Some(d) = &mut self.viewer.slide else {
      return;
    };
    d.to = to;
    let result = d.plane.moved(d.from, to);
    d.position = result.as_ref().ok().copied();
    self.tape.layers.error = result.err();
    cx.notify();
  }

  pub(in crate::review) fn finish_scene_move(&mut self, cx: &mut Context<Self>) {
    let valid = self.move_unchanged() && self.can_trim();
    if let Some(d) = self.viewer.slide.take()
      && valid
      && d.trial().is_some()
    {
      self.scene_change(
        Change::MovePoint {
          id: d.id,
          time_ms: d.time_ms,
          from: d.from,
          to: d.to,
          key: false,
        },
        cx,
      );
    }
    cx.notify()
  }
}
