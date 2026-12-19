//! Locate artwork at the displayed pose. A hit changes inspector focus only.
//! Keep the source picker, placement controls and program edits independent.
use super::*;
use crate::mesh::Hit;

#[derive(Default)]
pub(super) struct Picking {
  pub enabled: bool,
  // Keep following the same part through a scrub. Only the sampled point
  // and overlap order expire when the pose changes.
  focused: Option<usize>,
  pub controls: gpui::ScrollHandle,
  requested: Option<(Draw, [f32; 2])>,
  last: Option<Selection>,
}

struct Selection {
  draw: Draw,
  point: [f32; 2],
  hits: Vec<Hit>,
  index: usize,
}

impl Picking {
  // Queue against this exact pose. The worker can inspect it on initial
  // load. Seeking, changing a control or playing supersedes that request.
  pub(super) fn request(&mut self, pose: &Draw, point: [f32; 2]) {
    self.requested = Some((pose.clone(), point));
  }

  pub fn point(&self) -> Option<[f32; 2]> {
    self.requested.as_ref().map(|(_, point)| *point)
  }

  pub fn has_focus(&self) -> bool {
    self.enabled || self.requested.is_some() || self.last.is_some() || self.focused.is_some()
  }

  pub fn retain_pose(&mut self, draw: &Draw, playing: bool) {
    if playing
      || self
        .requested
        .as_ref()
        .is_some_and(|(pose, _)| pose != draw)
    {
      self.requested = None;
    }
    if playing || self.last.as_ref().is_some_and(|pick| &pick.draw != draw) {
      self.last = None;
    }
  }

  fn current(&self) -> Option<&Selection> {
    self.last.as_ref().filter(|_| self.requested.is_none())
  }

  pub fn last_point(&self) -> Option<[f32; 2]> {
    self.current().map(|p| p.point)
  }

  pub fn slot(&self) -> Option<usize> {
    self.focused
  }

  pub fn rank(&self) -> Option<(usize, usize)> {
    if let Some(pick) = self.current() {
      return Some((pick.index + 1, pick.hits.len()));
    }
    self.focused.map(|_| (1, 1))
  }

  pub fn state(&self, shot: &Shot, details: bool) -> Value {
    if let Some((pose, point)) = &self.requested {
      return json!({"point":point,"frame":pose.frame,"pending":true});
    }
    let Some(pick) = self.current() else {
      return Value::Null;
    };
    let hit = pick.hits.get(pick.index);
    let mut value = json!({
      "point":pick.point, "frame":pick.draw.frame, "pending":false,
      "layer_id":hit.map(|h|&shot.layers[h.slot].id),
      "alpha":hit.map(|h|h.alpha),"rank":hit.map(|_|pick.index+1),
      "count":pick.hits.len()
    });
    if details {
      value["hits"] = json!(
        pick
          .hits
          .iter()
          .map(|h| json!({"layer_id":shot.layers[h.slot].id,"alpha":h.alpha}))
          .collect::<Vec<_>>()
      );
    }
    value
  }
}

impl Panel {
  pub(super) fn focused_part(&self) -> Option<&crate::mesh::Layer> {
    self.parts.slot().and_then(|i| self.shot().layers.get(i))
  }

  pub(super) fn part_parameter(&self, index: usize) -> bool {
    self.focused_part().is_none_or(|part| part.driven_by(index))
  }

  pub(super) fn focus_parameter(&mut self, index: usize) {
    if !self.part_parameter(index) {
      self.focus_part(None);
    } else if self.focused_part().is_some() {
      let row = (0..index).filter(|i| self.part_parameter(*i)).count();
      self.parts.controls.scroll_to_item(row);
    }
    self.inspector.select(index);
  }

  pub(super) fn request_part(&mut self, point: [f32; 2]) -> Result<(), String> {
    if !point.iter().all(|v| (0.0..=1.0).contains(v)) {
      return Err("Choose a point inside the motion picture.".into());
    }
    let mut pose = self.draw.clone();
    pose.frame = self.current_frame();
    if self.current_pair().is_none_or(|p| p.request != pose) {
      return Err("Wait for the requested animation frame before picking a part.".into());
    }
    self.start = None;
    self.draw.frame = pose.frame;
    self.parts.request(&pose, point);
    Ok(())
  }

  pub(super) fn accept_part(
    &mut self,
    point: [f32; 2],
    result: Result<crate::mesh::Answer, String>,
  ) {
    if self.parts.point() != Some(point) {
      return;
    }
    self.parts.requested = None;
    let hits = match result {
      Ok(crate::mesh::Answer::Hits(hits)) => hits,
      Err(error) => {
        self.notice = Some(error);
        self.parts.last = None;
        return;
      }
      Ok(crate::mesh::Answer::Frame(_)) => return,
    };
    let index = self
      .parts
      .last
      .as_ref()
      .filter(|old| {
        !hits.is_empty()
          && old.draw == self.draw
          && (old.point[0] - point[0]).hypot(old.point[1] - point[1]) < 0.006
          && hits
            .iter()
            .map(|h| h.slot)
            .eq(old.hits.iter().map(|h| h.slot))
      })
      .map_or(0, |old| (old.index + 1) % hits.len());
    self.focus_part(hits.get(index).map(|hit| hit.slot));
    self.parts.last = Some(Selection {
      draw: self.draw.clone(),
      point,
      hits,
      index,
    });
  }

  pub(super) fn focus_part(&mut self, slot: Option<usize>) {
    self.parts.focused = slot;
    self.parts.requested = None;
    self.parts.last = None;
    let Some(slot) = slot else {
      self.inspector.select(self.inspector.selected);
      return;
    };
    let shot = &self.book.shots[self.draw.shot];
    let layer = &shot.layers[slot];
    let inspector = &mut self.inspector;
    if !layer.driven_by(inspector.selected) {
      if let Some(param) = (0..shot.parameters.len()).find(|i| layer.driven_by(*i)) {
        inspector.select(param);
      } else {
        inspector.linked_only = false;
      }
    }
    self.parts.controls.set_offset(Default::default());
    self.parts.controls.scroll_to_item(
      (0..inspector.selected)
        .filter(|i| layer.driven_by(*i))
        .count(),
    );
    let before = shot.layers[slot + 1..]
      .iter()
      .filter(|l| !inspector.linked_only || l.driven_by(inspector.selected))
      .count();
    inspector.layers.scroll_to_item(before);
  }
}

pub(in crate::review) struct PartMarker {
  point: [f32; 2],
  color: u32,
}

impl PartMarker {
  pub(in crate::review) fn paint(self, picture: Bounds<Pixels>, window: &mut Window) {
    let [x, y] = self.point;
    let center = picture.origin + gpui::point(picture.size.width * x, picture.size.height * y);
    // Fixed screen size, with an open center for fine strokes and stars.
    for (radius, color) in [(8., BASE), (7., self.color), (6., BASE)] {
      let edge = gpui::point(px(radius), px(radius));
      let mut circle = gpui::outline(
        Bounds::from_corners(center - edge, center + edge),
        rgb(color),
        Default::default(),
      );
      circle.corner_radii = px(radius).into();
      window.paint_quad(circle);
    }
  }
}

impl Review {
  pub(in crate::review) fn part_marker(&self) -> Option<PartMarker> {
    let parts = &self.mesh.as_ref()?.parts;
    Some(PartMarker {
      point: parts.point().or_else(|| parts.last_point())?,
      color: if parts.point().is_some() {
        TEXT
      } else if parts.slot().is_some() {
        ACCENT
      } else {
        0xffbe75
      },
    })
  }

  pub(in crate::review) fn picking_part(&self) -> bool {
    self.mesh.as_ref().is_some_and(|p| p.parts.enabled)
  }

  pub(in crate::review) fn pick_motion_part(
    &mut self,
    point: [f32; 2],
    w: &mut Window,
    cx: &mut Context<Self>,
  ) {
    self.focus_player(w, cx);
    self.apply_mesh(Action::Pick { point }, w, cx);
  }
}
