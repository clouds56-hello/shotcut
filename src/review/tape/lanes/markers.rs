//! Keep key identity, painting and pointer targeting together. Never
//! recover a key's time by converting its rounded pixel back to a clock.
use super::*;
mod groups;
use groups::Group;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::review::tape) struct Key {
  pub lane: MotionLane,
  pub row: Option<usize>,
  pub index: usize,
  pub group: Option<Group>,
  pub ms: u64,
}

impl Key {
  pub(in crate::review::tape) fn seek(self, view: &mut Review, cx: &mut Context<Review>) {
    if let Some((row, section)) = self.row.zip(self.lane.section()) {
      let _ = view.jump_to_key(row, section, self.ms, true, cx);
    } else if self.lane == MotionLane::SceneCamera
      && view.scene_camera_time(self.index) == Some(self.ms)
    {
      view.seek_scene_camera_key(self.index, cx);
    }
  }
}

impl Review {
  fn motion_key_value(&self, key: Key) -> String {
    if let Some((row, section)) = key.row.zip(key.lane.section()) {
      return self.key_value(row, section, key.ms);
    }
    let Some(k) = self.scene_camera_keys().get(key.index) else {
      return String::new();
    };
    format!("{:.2}×   Z {:+.2}", k.camera.zoom, k.camera.z)
  }

  pub(in crate::review::tape) fn hovered_key(&self) -> Option<Key> {
    let Hover::Key(key) = self.tape.hover? else {
      return None;
    };
    (!self.studio.hide_curves
      && self.preview.is_some()
      && !self.comparison.active()
      && match key.row {
        Some(row) => row < self.visible.len(),
        None => self.scene_camera_time(key.index) == Some(key.ms),
      }
      && self.tape.viewport.contains(key.ms))
    .then_some(key)
  }

  pub(in crate::review) fn hovered_key_state(&self) -> Option<serde_json::Value> {
    let key = self.hovered_key()?;
    Some(serde_json::json!({
      "shot_id":key.row.map(|row| self.shot_id(self.visible[row])),
      "inspector_section":key.lane,
      "key_index":key.index + 1,
      "group":key.group,
      "tape_ms":key.ms,
      "value":self.motion_key_value(key)
    }))
  }

  pub(in crate::review::tape) fn key_hint(&self, key: Key, width: f32, top: f32) -> Div {
    let x = self.tape.viewport.fraction(key.ms) as f32 * width;
    let (label, color, size) = match key.lane {
      MotionLane::Camera => ("Camera", ACCENT, 228_f32),
      MotionLane::Speed => ("Speed", SPEED, 205_f32),
      MotionLane::SceneCamera => ("Scene", SCENE_CAMERA, 235_f32),
    };
    let size = (size + if key.group.is_some() { 65. } else { 0. }).min(width);
    let count = key
      .group
      .map_or_else(String::new, |g| format!("  ·  {} keys", g.count));
    let left = (x - size / 2.).clamp(0., width - size);
    let value = self.motion_key_value(key);
    div()
      .absolute()
      .left(px(left))
      .top(px(top - 25.))
      .flex()
      .items_center()
      .justify_between()
      .px_2()
      .gap_1()
      .h(px(23.))
      .w(px(size))
      .rounded(px(4.))
      .bg(rgb(BASE))
      .border_1()
      .border_color(rgb(color))
      .text_size(px(11.))
      .text_color(rgb(TEXT))
      .child(
        div()
          .flex_none()
          .text_color(rgb(color))
          .child(format!("{label} ◆{:02}{count}", key.index + 1)),
      )
      .child(timecode(format_time(key.ms)).flex_none().text_size(px(11.)))
      .child(div().min_w(px(0.)).truncate().child(value))
  }
}

#[derive(Clone, Copy)]
struct Marker {
  key: Key,
  x: f32,
  y: f32,
  color: u32,
  active: bool,
  exact: bool,
}

impl Marker {
  fn priority(self) -> (bool, bool) {
    (self.exact, self.active)
  }

  fn add(self, track: &mut Vec<Self>) {
    // Points arrive in time order. A narrow cluster gets one hit target.
    // Preserve an exact key even if an earlier neighbour filled the space.
    if let Some(last) = track.last_mut()
      && self.x - last.x < 6.
      && (self.y - last.y).abs() < 6.
    {
      let group = Group::merge(last.key, self.key);
      if self.priority() > last.priority()
        || (self.priority() == last.priority() && self.key.ms == last.key.ms)
      {
        *last = self;
      }
      last.key.group = Some(group);
      return;
    }
    track.push(self);
  }

  fn draw(self, path: &mut PathBuilder, bounds: Bounds<Pixels>, r: f32) {
    let p = |dx, dy| bounds.origin + point(px(self.x + dx), px(self.y + dy));
    path.move_to(p(-r, 0.));
    path.line_to(p(0., -r));
    path.line_to(p(r, 0.));
    path.line_to(p(0., r));
    path.close();
  }
}

#[derive(Default)]
pub(in crate::review::tape) struct Markers {
  camera: Vec<Marker>,
  scene: Vec<Marker>,
  speed: Vec<Marker>,
  #[cfg(feature = "visual-tests")]
  pub(super) centers: Option<control::MotionCenters>,
}

impl Markers {
  pub(super) fn add(&mut self, key: Key, pos: (f32, f32), color: u32, active: bool, playhead: u64) {
    let track = match key.lane {
      MotionLane::Camera => &mut self.camera,
      MotionLane::Speed => &mut self.speed,
      MotionLane::SceneCamera => &mut self.scene,
    };
    Marker {
      key,
      x: pos.0,
      y: pos.1,
      color,
      active,
      exact: active && key.ms == playhead,
    }
    .add(track);
  }

  pub(in crate::review::tape) fn hit(&self, lane: MotionLane, x: f32, y: f32) -> Option<Key> {
    let track = match lane {
      MotionLane::Camera => &self.camera,
      MotionLane::Speed => &self.speed,
      MotionLane::SceneCamera => &self.scene,
    };
    let start = track.partition_point(|m| m.x < x - 6.);
    track[start..]
      .iter()
      .take_while(|m| m.x <= x + 6.)
      .filter_map(|m| {
        let distance = (m.x - x).powi(2) + (m.y - y).powi(2);
        (distance <= 36.).then_some((m.key, distance))
      })
      .min_by(|(_, a), (_, b)| a.total_cmp(b))
      .map(|(key, _)| key)
  }

  fn all(&self) -> impl Iterator<Item = &Marker> {
    self.camera.iter().chain(&self.scene).chain(&self.speed)
  }

  pub(in crate::review::tape) fn overlay(
    self: std::rc::Rc<Self>,
    top: f32,
    height: f32,
    hover: Option<Key>,
  ) -> impl IntoElement {
    canvas(
      |_, _, _| (),
      move |bounds, (), window, _| {
        let mut paths = std::collections::BTreeMap::new();
        for marker in self.all() {
          #[cfg(feature = "visual-tests")]
          if let Some(centers) = &self.centers {
            let at = bounds.origin + point(px(marker.x), px(marker.y));
            if window.content_mask().bounds.contains(&at) {
              centers
                .borrow_mut()
                .insert((marker.key.row, marker.key.lane, marker.key.index + 1), at);
            }
          }
          let hot = hover == Some(marker.key);
          let (color, radius) = if marker.exact || hot {
            let mut outline = PathBuilder::fill();
            marker.draw(&mut outline, bounds, 6.4);
            if let Ok(shape) = outline.build() {
              window.paint_path(shape, rgb(BASE));
            }
            (if marker.exact { TRANSITION } else { TEXT }, 5.)
          } else {
            (marker.color, if marker.active { 3.5 } else { 2.5 })
          };
          let path = paths.entry(color).or_insert_with(PathBuilder::fill);
          marker.draw(path, bounds, radius);
        }
        for (color, path) in paths {
          if let Ok(shape) = path.build() {
            window.paint_path(shape, rgb(color));
          }
        }
      },
    )
    .absolute()
    .top(px(top))
    .left_0()
    .right_0()
    .h(px(height))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn pose(index: usize, ms: u64) -> Key {
    Key {
      index,
      ms,
      lane: MotionLane::Camera,
      row: Some(2),
      group: None,
    }
  }

  #[test]
  fn clusters_keep_the_selected_key_and_use_the_last_coincident_index() {
    let mut markers = Markers::default();
    for (i, ms) in [100, 119, 120, 120, 128].into_iter().enumerate() {
      markers.add(pose(i, ms), (ms as f32 * 0.1, 10.), ACCENT, true, 120);
    }
    assert_eq!(markers.camera.len(), 1);
    let key = markers.hit(MotionLane::Camera, 12., 10.).unwrap();
    assert_eq!((key.index, key.ms), (3, 120));
    assert_eq!(
      key.group,
      Some(Group {
        count: 5,
        start_ms: 100,
        end_ms: 128
      })
    );
    assert_eq!(markers.hit(MotionLane::Speed, 12., 10.), None);
    assert_eq!(markers.hit(MotionLane::Camera, 12., 17.), None);
  }

  #[test]
  fn overlapping_hit_areas_choose_the_closest_visible_diamond() {
    let mut markers = Markers::default();
    markers.add(pose(0, 512), (20.6, 10.), ACCENT, true, 512);
    markers.add(pose(1, 677), (28.2, 10.), ACCENT, true, 512);
    assert_eq!(
      markers.hit(MotionLane::Camera, 24., 10.),
      Some(pose(0, 512))
    );
    assert_eq!(
      markers.hit(MotionLane::Camera, 25., 10.),
      Some(pose(1, 677))
    );
    assert_eq!(markers.hit(MotionLane::Camera, 33., 15.), None);
  }

  #[test]
  fn a_held_frame_and_a_fast_key_stay_separate_on_a_compact_curve() {
    let lanes = Lanes::new(true, true, true, true);
    let mut markers = Markers::default();
    for (index, rate) in [0., 2.].into_iter().enumerate() {
      let key = Key {
        lane: MotionLane::Speed,
        ..pose(index, index as u64 * 400)
      };
      let y = lanes.speed_position(speed_y(rate));
      markers.add(key, (21., y), SPEED, true, 0);
      assert_eq!(lanes.section(y), Some(MotionLane::Speed));
      assert_eq!(markers.hit(MotionLane::Speed, 21., y), Some(key));
    }
    assert_eq!(markers.speed.len(), 2);
    assert_eq!(lanes.section(lanes.height()), None);
  }
}
