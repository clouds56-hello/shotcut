//! Locate artwork at the displayed pose. A hit changes inspector focus only.
//! Keep the source picker, placement controls and program edits independent.
use super::*;
use crate::mesh::Hit;

#[derive(Default)]
pub(super) struct Picking {
  pub enabled: bool,
  pub highlight: bool,
  pub follow: Option<Follow>,
  // Keep following the same part through a scrub. Only the sampled point
  // and overlap order expire when the pose changes.
  focused: Option<usize>,
  pub controls: gpui::ScrollHandle,
  pub curves: gpui::ScrollHandle,
  pub pose_curves: Option<Vec<pose::Curve>>,
  requested: Option<PartRequest>,
  last: Option<Selection>,
}

#[derive(Clone, Copy)]
pub(super) struct Follow {
  zoom: f32,
  pub visible: bool,
}

struct PartRequest {
  pose: Draw,
  point: [f32; 2],
  frame_small: bool,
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
  pub(super) fn from_program(pose: &Draw, point: [f32; 2]) -> Self {
    Self {
      requested: Some(PartRequest {
        pose: pose.clone(),
        point,
        frame_small: true,
      }),
      ..Default::default()
    }
  }

  pub(super) fn cancel_framing(&mut self) {
    if let Some(request) = &mut self.requested {
      request.frame_small = false;
    }
  }

  pub fn point(&self) -> Option<[f32; 2]> {
    self.requested.as_ref().map(|request| request.point)
  }

  pub fn has_focus(&self) -> bool {
    self.enabled || self.requested.is_some() || self.last.is_some() || self.focused.is_some()
  }

  pub fn retain_pose(&mut self, draw: &Draw, playing: bool) {
    if playing
      || self
        .requested
        .as_ref()
        .is_some_and(|request| &request.pose != draw)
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

  pub fn hit(&self) -> Option<&Hit> {
    let pick = self.current()?;
    pick.hits.get(pick.index)
  }

  pub fn last_point(&self) -> Option<[f32; 2]> {
    self.current().map(|p| p.point)
  }

  pub fn slot(&self) -> Option<usize> {
    self.focused
  }

  fn reveal_parameter(&self, row: usize) {
    self.controls.scroll_to_item(row);
    self.curves.scroll_to_item(row);
  }

  pub fn rank(&self) -> Option<(usize, usize)> {
    if let Some(pick) = self.current() {
      return Some((pick.index + 1, pick.hits.len()));
    }
    self.focused.map(|_| (1, 1))
  }

  pub fn state(&self, shot: &Shot, details: bool) -> Value {
    if let Some(request) = &self.requested {
      return json!({"point":request.point,"frame":request.pose.frame,"pending":true});
    }
    let Some(pick) = self.current() else {
      return Value::Null;
    };
    let hit = pick.hits.get(pick.index);
    let mut value = json!({
      "point":pick.point, "frame":pick.draw.frame, "pending":false,
      "layer_id":hit.map(|h|&shot.layers[h.slot].id),
      "alpha":hit.map(|h|h.alpha),"faint":hit.is_some_and(Hit::faint),"rank":hit.map(|_|pick.index+1),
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
  pub(super) fn can_highlight(&self) -> bool {
    !self.draw.wire && self.draw.backdrop != Backdrop::Alpha
  }

  pub(super) fn highlight_slot(&self) -> Option<usize> {
    if self.parts.highlight && self.can_highlight() {
      self.parts.slot()
    } else {
      None
    }
  }

  pub(super) fn displayed_highlight(&self) -> Option<(crate::mesh::Highlight, &Draw)> {
    let slot = self.highlight_slot()?;
    let pair = self.displayed_pair()?;
    pair
      .highlight
      .filter(|h| h.slot == slot)
      .map(|h| (h, &pair.request))
  }

  pub(super) fn highlight_state(&self) -> Option<Value> {
    let (h, draw) = self.displayed_highlight()?;
    Some(json!({
      "layer_id":self.shot().layers[h.slot].id, "frame":draw.frame,
      "area_px":h.total as f64 / 255., "exposed_px":h.exposed as f64 / 255.,
      "overlap":h.overlap()
    }))
  }

  pub(super) fn focused_part(&self) -> Option<&crate::mesh::Layer> {
    self.parts.slot().and_then(|i| self.shot().layers.get(i))
  }

  pub(super) fn selected_part_bounds(&self) -> Option<[f32; 4]> {
    if self.playing() || self.parts.point().is_some() {
      return None;
    }
    self.shot().part_bounds(self.parts.slot()?, &self.draw)
  }

  pub(super) fn follow_bounds(&self) -> Option<[f32; 4]> {
    if self.parts.point().is_some() {
      return None;
    }
    let shown = &self.current_pair()?.request;
    self.shot().part_bounds(self.parts.slot()?, shown)
  }

  pub(super) fn set_follow(&mut self, enabled: bool) -> Result<(), String> {
    if !enabled {
      self.parts.follow = None;
      return Ok(());
    }
    let bounds = self
      .follow_bounds()
      .ok_or("Select a visible part to follow.")?;
    let zoom = self.viewport.zoom;
    if zoom > 1. {
      self.center_follow(bounds, zoom);
    } else {
      self.frame_bounds(bounds, 0.78);
    }
    self.parts.follow = Some(Follow {
      zoom: if zoom > 1. { zoom } else { self.viewport.zoom },
      visible: true,
    });
    Ok(())
  }

  // Keep the same magnification as the part moves. Back off only if the
  // selected grid grows beyond the safety margin. Keep the last framing
  // across absent frames instead of jumping to the full picture.
  pub(super) fn track_presented_part(&mut self, shown: &Draw) {
    let Some(slot) = self.parts.slot() else {
      return;
    };
    let Some(follow) = self.parts.follow else {
      return;
    };
    let bounds = self.shot().part_bounds(slot, shown);
    self.parts.follow = Some(Follow {
      visible: bounds.is_some(),
      ..follow
    });
    if let Some(bounds) = bounds {
      self.center_follow(bounds, follow.zoom);
    }
  }

  fn center_follow(&mut self, bounds @ [l, t, r, b]: [f32; 4], zoom: f32) {
    let limit = 0.92 / (r - l).max(b - t);
    self.place_bounds(bounds, zoom.min(limit));
  }

  pub(in crate::review) fn release_follow(&mut self) {
    self.parts.follow = None;
  }

  pub(super) fn part_parameter(&self, index: usize) -> bool {
    self.focused_part().is_none_or(|part| part.driven_by(index))
  }

  pub(super) fn focus_parameter(&mut self, index: usize) {
    if !self.part_parameter(index) {
      self.focus_part(None);
    } else if self.focused_part().is_some() {
      let row = (0..index).filter(|i| self.part_parameter(*i)).count();
      self.parts.reveal_parameter(row);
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
    self.parts.requested = Some(PartRequest {
      pose,
      point,
      frame_small: false,
    });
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
    let frame_small = self.parts.requested.take().is_some_and(|r| r.frame_small);
    let hits = match result {
      Ok(crate::mesh::Answer::Hits(hits)) => hits,
      Err(error) => {
        self.notice = Some(error);
        self.parts.last = None;
        return;
      }
      Ok(crate::mesh::Answer::Frame(_) | crate::mesh::Answer::Coverage(_)) => return,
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
    // Enter small details with some surrounding artwork. Later picks in
    // this viewer keep their screen point so overlap cycling stays usable.
    if frame_small
      && self.viewport == viewer::Settings::default()
      && let Some(bounds @ [l, t, r, b]) = self.selected_part_bounds()
      && (r - l).max(b - t) < 0.23
    {
      self.frame_bounds(bounds, 0.46);
    }
    self.parts.last = Some(Selection {
      draw: self.draw.clone(),
      point,
      hits,
      index,
    });
  }

  pub(super) fn focus_part(&mut self, slot: Option<usize>) {
    if self.parts.focused != slot {
      self.exposure = None;
      self.release_follow();
    }
    self.parts.focused = slot;
    self.parts.pose_curves = None;
    self.parts.requested = None;
    self.parts.last = None;
    let Some(slot) = slot else {
      self.parts.highlight = false;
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
    if layer.grid().is_none() {
      self.parts.pose_curves = Some(pose::Curve::for_layer(layer, shot.frames));
    }
    self.parts.controls.set_offset(Default::default());
    self.parts.curves.set_offset(Default::default());
    self.parts.reveal_parameter(
      (0..inspector.selected)
        .filter(|i| layer.driven_by(*i))
        .count(),
    );
    let before = shot
      .layer_slots()
      .iter()
      .copied()
      .rev()
      .take_while(|&i| i != slot)
      .filter(|&i| !inspector.linked_only || shot.layers[i].driven_by(inspector.selected))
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
      } else if parts.hit().is_some_and(|hit| !hit.faint()) {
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
