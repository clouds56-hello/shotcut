//! Size the timeline from the lanes actually in this sequence. A camera
//! cut or a new playhead position never changes these measurements.
use super::Model;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heights {
  short: bool,
  pub compact: bool,
  pub shot: f32,
  pub caption: f32,
  pub gap: f32,
  pub camera: f32,
  pub speed: f32,
  pub scene: f32,
  pub audio: f32,
  pub bottom: f32,
  pub layers: usize,
}

impl Default for Heights {
  fn default() -> Self {
    Self::regular(false)
  }
}

impl Heights {
  fn regular(pair: bool) -> Self {
    Self {
      short: false,
      compact: false,
      shot: if pair { 74. * 0.76 } else { 74. },
      caption: 22.,
      gap: 5.,
      camera: 34.,
      speed: 30.,
      scene: 42.,
      audio: 40.,
      bottom: 14.,
      layers: 3,
    }
  }

  fn compact(pair: bool) -> Self {
    Self {
      compact: true,
      shot: if pair { 48. } else { 57. },
      camera: 28.,
      speed: 22.,
      scene: 39.,
      audio: 30.,
      bottom: 9.,
      layers: 2,
      ..Self::regular(pair)
    }
  }

  fn short(pair: bool) -> Self {
    Self {
      short: true,
      compact: true,
      shot: if pair { 37. } else { 43. },
      caption: 17.,
      gap: 2.,
      camera: 24.,
      speed: 20.,
      scene: 39.,
      audio: 22.,
      bottom: 5.,
      layers: 2,
    }
  }

  pub const READING: f32 = 21.;

  pub fn crossings(self) -> f32 {
    if self.short { 16. } else { 19. }
  }

  pub fn toolbar(self) -> f32 {
    if self.short { 37. } else { 45. }
  }
  pub fn legend(self) -> f32 {
    if self.short { 19. } else { 24. }
  }
  pub fn transport(self) -> f32 {
    if self.short { 38. } else { 46. }
  }
  pub fn comparison(self) -> f32 {
    if self.short { 24. } else { 30. }
  }
  pub fn inset(self) -> f32 {
    if self.compact { 6. } else { 13. }
  }
  pub fn vertical_inset(self, scene_pair: bool) -> f32 {
    if scene_pair {
      (self.inset() - 0.5 * Self::READING).max(0.).floor()
    } else {
      self.inset()
    }
  }
  pub fn header(self) -> f32 {
    if self.compact { 30. } else { 36. }
  }

  pub fn overlay(self) -> f32 {
    if self.compact { 30. } else { 36. }
  }

  pub fn speed_height(self, count: usize) -> f32 {
    (count as f32 * (self.speed + 2.) - 2.).max(0.)
  }

  pub fn picture(self) -> f32 {
    self.shot - self.caption - 3.
  }

  pub(super) fn from_window(height: f32, m: &Model) -> Self {
    let cameras = if m.lens_open() {
      3
    } else {
      usize::from(m.camera_track.visible() || m.shot_camera_pair())
    };
    let art = m
      .scene_lanes
      .as_ref()
      .is_some_and(|lanes| !lanes.rows.is_empty())
      || !m.overlay_rows.is_empty();
    Self::fit(
      height,
      m.shared_timeline(),
      m.reference.is_some(),
      m.compared_person().is_some(),
      cameras,
      m.speed_track.rows.len(),
      art,
    )
  }

  // Reserve both captions, the observer legend, zoom reading and transport
  // even when a smaller view is selected. Use the tallest artwork row.
  fn fit(
    height: f32,
    pair: bool,
    comparison: bool,
    crossings: bool,
    cameras: usize,
    rates: usize,
    art: bool,
  ) -> Self {
    let shots = if pair { 2. } else { 1. };
    for (mut h, threshold, monitor) in [
      (Self::regular(pair), 730., 144.),
      (Self::compact(pair), 650., 102.),
      (Self::short(pair), 0., 80.),
    ] {
      if height < threshold {
        continue;
      }
      let monitor_bars =
        h.toolbar() + h.legend() + h.transport() + 2. * h.vertical_inset(comparison);
      let captions = if comparison {
        h.comparison() + Self::READING
      } else {
        0.
      };
      // Project header, monitor controls, timeline header, ruler and border.
      let fixed = 50. + monitor_bars + captions + h.header() + 23. + h.bottom + 1.;
      let lanes = shots * (h.shot + h.gap)
        + if crossings { h.crossings() + h.gap } else { 0. }
        + cameras as f32 * (h.camera + h.gap)
        + if rates > 0 {
          h.speed_height(rates) + h.gap
        } else {
          0.
        }
        + h.audio;
      let remaining = height - fixed - lanes - monitor;
      if remaining < 0. {
        continue;
      }
      if art {
        let rows = ((remaining - h.gap) / h.scene).floor() as usize;
        if rows == 0 {
          continue;
        }
        h.layers = h.layers.min(rows);
      }
      return h;
    }
    // A pair of retimed shots can add two speed plots during an overlap.
    // Keep both plots, the thumbnail, every label and all layer controls.
    Self {
      gap: 1.,
      camera: 22.,
      speed: if rates > 1 { 14. } else { 20. },
      scene: 34.,
      audio: 18.,
      bottom: 3.,
      layers: 1,
      ..Self::short(pair)
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_short_window_can_still_compare_two_scene_layers_with_room_to_spare() {
    let room = Heights::fit(608., false, false, false, 1, 0, true);
    assert_eq!(room.layers, 2);
    let full = Heights::fit(560., true, true, false, 3, 0, true);
    assert_eq!(full.layers, 1);
  }

  #[test]
  fn two_retimed_shots_and_a_pinned_scene_keep_room_for_both_monitors() {
    for height in 560..1000 {
      let h = Heights::fit(height as f32, true, true, false, 3, 2, true);
      let bars = if h.short {
        189.
      } else if h.compact {
        216.
      } else {
        220.
      };
      let ruler = h.header() + 23. + h.bottom + 1.;
      let tracks = h.shot * 2.
        + h.camera * 3.
        + h.speed_height(2)
        + h.audio
        + h.layers as f32 * h.scene
        + 7. * h.gap;
      let remaining = height as f32 - bars - ruler - tracks;
      assert!(remaining >= 76., "{height} leaves {remaining} in {h:?}");
      assert!(h.picture() >= 17. && h.layers > 0);
    }
    assert_eq!(
      Heights::fit(900., false, false, false, 1, 0, true),
      Heights::regular(false)
    );
  }
}
