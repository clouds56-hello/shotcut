//! Hit regions belong to a displayed surface. The input can be a trim or
//! a retimed placement. Never project the playhead onto an older surface.
use review_core::{Content, Id, PanoramaFollow, Picture, SubjectFraming, Time, TrackedPerson};
use review_render::{PanoramaGate, Point, Rendered};

#[derive(Clone, Debug, serde::Serialize)]
pub(crate) struct FramingPair {
  pub source: Id,
  pub source_at: Time,
  pub person: u32,
  pub a: SubjectFraming,
  pub b: SubjectFraming,
}

#[derive(Clone, Debug, serde::Serialize)]
pub(crate) struct PanoramaTargets {
  pub source_at: Time,
  pub travel_yaw: Option<f64>,
  pub leader: Option<u32>,
  pub selected: Option<u32>,
  /// No reliable path is available. The camera holds its bearing.
  pub holding: bool,
  /// The lock moves between two sightings, without a selectable region.
  pub bridging_gap: bool,
  pub people: Vec<BodyRegion>,
  #[serde(skip)]
  source: Id,
  #[serde(skip)]
  gate: Option<PanoramaGate>,
  #[serde(skip)]
  selected_body: Option<TrackedPerson>,
}

#[derive(Clone, Copy, Debug, serde::Serialize)]
pub(crate) struct BodyRegion {
  pub id: u32,
  pub center: Point,
  pub half_size: Point,
}

impl PanoramaTargets {
  pub fn capture(picture: &Picture, surface: &Rendered) -> Option<Self> {
    let follow = picture.camera.panorama()?.follow;
    let Content::Panorama {
      input, tracking, ..
    } = &picture.content
    else {
      return None;
    };
    let Some(sample) = tracking.as_deref() else {
      let Some(PanoramaFollow::Person(id)) = follow else {
        return None;
      };
      return Some(Self {
        source: input.media.clone(),
        source_at: input.at,
        gate: None,
        selected_body: None,
        travel_yaw: None,
        leader: None,
        selected: Some(id),
        holding: true,
        bridging_gap: false,
        people: vec![],
      });
    };
    let gate = surface.panorama_gate(picture)?;
    let mut people = vec![];
    for p in sample.people.iter().filter(|p| p.visible) {
      let Some(center) = gate.project(p.yaw, p.pitch) else {
        continue;
      };
      // A box almost tangent to the projection can extend to infinity.
      if (0..2).any(|k| (center[k] - 0.5).abs() > gate.half_extent[k] + 0.03) {
        continue;
      }
      let mut half_size = [0_f32; 2];
      for dx in [-0.5, 0.5] {
        for dy in [-0.5, 0.5] {
          if let Some(corner) = gate.project(
            p.yaw + dx * p.width,
            (p.pitch + dy * p.height).clamp(-90., 90.),
          ) {
            for k in 0..2 {
              half_size[k] = half_size[k].max((corner[k] - center[k]).abs());
            }
          }
        }
      }
      let mut left = [0.; 2];
      let mut right = [0.; 2];
      for k in 0..2 {
        left[k] = (center[k] - half_size[k]).max(0.5 - gate.half_extent[k]);
        right[k] = (center[k] + half_size[k]).min(0.5 + gate.half_extent[k]);
      }
      if left[0] >= right[0] || left[1] >= right[1] {
        continue;
      }
      people.push(BodyRegion {
        id: p.id,
        center: std::array::from_fn(|i| (left[i] + right[i]) * 0.5),
        half_size: std::array::from_fn(|i| (right[i] - left[i]) * 0.5),
      });
    }
    let selected = match follow {
      Some(PanoramaFollow::Person(id)) => Some(id),
      Some(PanoramaFollow::Ahead) => sample.leader,
      None => None,
    };
    let personal = matches!(follow, Some(PanoramaFollow::Person(_)));
    let target = sample.people.iter().find(|p| Some(p.id) == selected);
    Some(Self {
      source: input.media.clone(),
      source_at: sample.at,
      gate: Some(gate),
      selected_body: target.copied(),
      travel_yaw: sample.travel_yaw,
      leader: sample.leader,
      selected,
      holding: personal && target.is_none(),
      bridging_gap: personal && target.is_some_and(|p| !p.visible),
      people,
    })
  }

  /// Take the observation from B even when A's own follow uses another
  /// person. Projecting the visible hit regions would understate the
  /// height at an edge and confuse an exit with a tracking loss.
  pub(super) fn compare(&self, saved: Option<&Self>) -> Option<FramingPair> {
    let person = self.selected?;
    if saved.is_some_and(|a| a.source != self.source || a.source_at != self.source_at) {
      return None;
    }
    let (a, b) = if let Some(gate) = self.gate {
      let target = self.selected_body.as_ref();
      (saved?.gate?.framing(target), gate.framing(target))
    } else {
      (SubjectFraming::Untracked, SubjectFraming::Untracked)
    };
    Some(FramingPair {
      source: self.source.clone(),
      source_at: self.source_at,
      person,
      a,
      b,
    })
  }

  /// Small distant skiers need a little pointer tolerance in logical
  /// points. Prefer a hit inside a person over a near miss on a neighbor.
  pub fn pick(&self, uv: Point, size: Point) -> Option<u32> {
    self
      .people
      .iter()
      .filter_map(|p| {
        let [dx, dy] = std::array::from_fn(|i| (p.center[i] - uv[i]).abs() * size[i]);
        let [w, h] = std::array::from_fn(|i| p.half_size[i] * size[i]);
        let distance = (dx - w).max(0.).hypot((dy - h).max(0.));
        if distance > 9. {
          return None;
        }
        let score = distance + (dx / w.max(6.)).hypot(dy / h.max(6.));
        Some((p.id, score))
      })
      .min_by(|a, b| a.1.total_cmp(&b.1))
      .map(|p| p.0)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_click_prefers_the_body_under_the_pointer_and_uses_screen_tolerance() {
    let p = |id, x| BodyRegion {
      id,
      center: [x, 0.5],
      half_size: [0.005, 0.03],
    };
    let targets = PanoramaTargets {
      source: "take".parse().unwrap(),
      gate: None,
      selected_body: None,
      source_at: Time::ZERO,
      travel_yaw: None,
      leader: Some(1),
      selected: Some(1),
      holding: false,
      bridging_gap: false,
      people: vec![p(1, 0.50), p(2, 0.52)],
    };
    let gate = [500., 250.];
    assert_eq!(targets.pick([0.519, 0.48], gate), Some(2));
    assert_eq!(targets.pick([0.486, 0.5], gate), Some(1));
    assert_eq!(targets.pick([0.486, 0.5], [2000., 1000.]), None);
    assert_eq!(targets.pick([0.5, 0.24], gate), None);
  }
}
