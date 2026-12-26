//! Hit regions belong to a displayed surface. The input can be a trim or
//! a retimed placement. Never project the playhead onto an older surface.
use review_core::{Content, Id, PanoramaFollow, Picture, SubjectFraming, Time, TrackedPerson};
use review_render::{PanoramaGate, Point};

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
  /// Pointer hit regions on the fitted picture only.
  pub people: Vec<BodyRegion>,
  pub source: Id,
  /// Measured people across the whole sphere at this recording time.
  pub subjects: Vec<Observed>,
  #[serde(skip)]
  gate: Option<PanoramaGate>,
  #[serde(skip)]
  selected_body: Option<TrackedPerson>,
}

#[derive(Clone, Copy, Debug, serde::Serialize)]
pub(crate) struct Observed {
  pub id: u32,
  pub framing: SubjectFraming,
}

#[derive(Clone, Copy, Debug, serde::Serialize)]
pub(crate) struct BodyRegion {
  pub id: u32,
  pub center: Point,
  pub half_size: Point,
}

impl BodyRegion {
  /// A tracked box can be asymmetric in a wide lens. Fit its measured
  /// bounds to the surface once, keeping even a partially visible edge.
  fn fitted(id: u32, framing: SubjectFraming, extent: Point) -> Option<Self> {
    let bounds = match framing {
      SubjectFraming::Inside { bounds, .. }
      | SubjectFraming::Clipped {
        bounds: Some(bounds),
      } => bounds,
      _ => return None,
    };
    let [l, t, r, b] = bounds.map(|v| v.clamp(0., 1.) as f32);
    (l < r && t < b).then_some(Self {
      id,
      center: [
        0.5 + (l + r - 1.) * extent[0],
        0.5 + (t + b - 1.) * extent[1],
      ],
      half_size: [(r - l) * extent[0], (b - t) * extent[1]],
    })
  }
}

impl PanoramaTargets {
  pub fn capture(picture: &Picture, gate: Option<PanoramaGate>) -> Option<Self> {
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
        subjects: vec![],
      });
    };
    let gate = gate?;
    let mut people = vec![];
    let mut subjects = vec![];
    for p in sample.people.iter().filter(|p| p.visible) {
      let framing = gate.framing(Some(p));
      subjects.push(Observed { id: p.id, framing });
      if let Some(region) = BodyRegion::fitted(p.id, framing, gate.half_extent) {
        people.push(region);
      }
    }
    subjects.sort_unstable_by_key(|p| p.id);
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
      subjects,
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

/// Center the card on the measurement. A follow camera might lead or
/// lag that position. Leave some space around the projected contour.
fn portrait(body: &TrackedPerson, stitch: review_core::Stitch) -> review_core::Camera {
  use review_core::{Camera, Horizon, Panorama, Projection};
  let view = Panorama::rotation(body.yaw, body.pitch, 0.).inverse();
  let fov = body.projected_bounds(view, 1.).map_or(150., |bounds| {
    let extent = bounds.into_iter().map(f64::abs).fold(0., f64::max);
    (2. * (extent / 0.76).atan().to_degrees()).clamp(3., 150.)
  });
  Camera {
    yaw: body.yaw,
    pitch: body.pitch,
    projection: Projection::Panorama(Panorama {
      correction: Some(review_core::PanoramaCorrection::Perspective),
      horizontal_fov: fov,
      horizon: Horizon::Locked,
      stitch,
      ..Default::default()
    }),
    ..Default::default()
  }
}

pub(super) fn person_picture(
  project: &review_core::Project,
  source: &Id,
  at: Time,
  number: u32,
  stitch: review_core::Stitch,
) -> anyhow::Result<Picture> {
  use anyhow::Context;
  let mut picture = project.source_picture(source, at)?;
  let person = picture
    .content
    .panorama_frame()
    .filter(|f| f.at == at)
    .and_then(|f| f.people.iter().find(|p| p.id == number && p.visible))
    .context("No observation at this instant")?;
  picture.camera = portrait(person, stitch);
  picture.size = review_core::Size {
    width: 224,
    height: 224,
  };
  Ok(picture)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_card_centers_the_measured_box_across_the_seam_and_near_the_poles() {
    use review_core::{Horizon, Panorama, Size, Stitch};
    for (yaw, pitch, width, height) in [
      (179.5, 1., 25., 45.),
      (543., -78., 32., 19.),
      (-185., 65., 3., 5.),
    ] {
      let body = TrackedPerson {
        id: 1,
        yaw,
        pitch,
        width,
        height,
        aim_yaw: 23.,
        aim_pitch: -12.,
        visible: true,
      };
      for stitch in [Stitch::Air, Stitch::Water] {
        let camera = portrait(&body, stitch);
        assert_eq!((camera.yaw, camera.pitch), (yaw, pitch));
        let lens = camera.panorama().unwrap();
        assert_eq!(lens.horizon, Horizon::Locked);
        assert_eq!(lens.stitch, stitch);
        assert!(lens.follow.is_none() && lens.auto_zoom.is_none());
        let view = Panorama::rotation(camera.yaw, camera.pitch, camera.roll).inverse();
        let gate = Size {
          width: 224,
          height: 224,
        };
        let SubjectFraming::Inside { bounds, .. } =
          SubjectFraming::measure(Some(&body), view, gate, lens.horizontal_fov)
        else {
          panic!("card cuts off its own subject")
        };
        let edge = bounds
          .map(|v| (v - 0.5).abs())
          .into_iter()
          .fold(0., f64::max);
        assert!((edge - 0.38).abs() < 1e-8);
      }
    }
  }

  #[test]
  fn a_card_uses_the_linked_number_and_drops_an_unobserved_person() -> anyhow::Result<()> {
    use review_core::{Edit, Project, Stitch};
    use serde_json::json;
    let at = Time::millis;
    let frames: Vec<_> = (0..=8)
      .map(|i| {
        let people = if i == 3 {
          vec![]
        } else {
          vec![json!({
            "id":if i<3 {8} else {9}, "yaw":175+i*2, "pitch":-5, "width":5, "height":15,
            "aim_yaw":170+i*2, "aim_pitch":-7, "visible":true
          })]
        };
        json!({"at":at(i*200),"heading":0,"yaw":0,"pitch":0,"people":people})
      })
      .collect();
    let edits: Vec<Edit> = serde_json::from_value(json!([{
      "op":"create","id":"take","name":"Slope","object":{"kind":"media","path":"take.osv",
        "media":{"kind":"panorama","eye_size":1920,"frame_duration":Time::new(1,30)?,"duration":at(2000),
          "has_audio":false,"tracking":{"span":{"start":at(0),"duration":at(1800)},"frames":frames,
          "subjects":[[8,9]]}}}
    }]))?;
    let project = Project::default().edit(&edits)?;
    let source = "take".parse().unwrap();
    let card = |ms, number| person_picture(&project, &source, at(ms), number, Stitch::Air);
    let before = project.source_picture(&source, at(1000))?;
    let after = card(1000, 8)?;
    assert_eq!(before.content, after.content);
    assert_eq!(after.at, at(1000));
    assert_eq!(after.camera.yaw, 185.);
    assert_eq!(after.size.width, after.size.height);
    assert_eq!(card(200, 8)?.camera.yaw, 177.);
    assert!(card(1000, 9).is_err());
    assert!(card(600, 8).is_err());
    assert!(card(1900, 8).is_err());
    assert_eq!(before, project.source_picture(&source, at(1000))?);
    Ok(())
  }

  #[test]
  fn partial_hits_follow_the_measured_edges_inside_a_letterboxed_picture() {
    let extent = [0.5, 0.25];
    let clipped = |bounds| SubjectFraming::Clipped { bounds };
    let pick = BodyRegion::fitted(7, clipped(Some([0.875, -0.25, 1.4, 0.5])), extent).unwrap();
    assert_eq!(pick.center, [0.9375, 0.375]);
    assert_eq!(pick.half_size, [0.0625, 0.125]);
    assert!(BodyRegion::fitted(7, clipped(None), extent).is_none());
    assert!(BodyRegion::fitted(7, SubjectFraming::Outside, extent).is_none());
  }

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
      subjects: vec![],
      people: vec![p(1, 0.50), p(2, 0.52)],
    };
    let gate = [500., 250.];
    assert_eq!(targets.pick([0.519, 0.48], gate), Some(2));
    assert_eq!(targets.pick([0.486, 0.5], gate), Some(1));
    assert_eq!(targets.pick([0.486, 0.5], [2000., 1000.]), None);
    assert_eq!(targets.pick([0.5, 0.24], gate), None);
  }
}
