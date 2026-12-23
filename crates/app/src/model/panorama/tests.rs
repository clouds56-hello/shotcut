use super::*;
use crate::model::Model;
use review_core::{Edit, PanoramaReadout, Time};
use review_store::{Snapshot, Status};
use serde_json::json;
use uuid::Uuid;

fn id(s: &str) -> Id {
  s.parse().unwrap()
}

fn initial() -> anyhow::Result<Model> {
  let duration = Time::seconds(4);
  let span = json!({"start":Time::ZERO,"duration":duration});
  let size = json!({"width":640,"height":360});
  let step = Time::new(1, 30)?;
  let edits: Vec<Edit> = serde_json::from_value(json!([
    {"op":"create","id":"pair","name":"Hill","object":{"kind":"media","path":"hill.osv",
     "media":{"kind":"panorama","eye_size":1920,"duration":duration,"frame_duration":step,"has_audio":true,
     "tracking":{"span":span,"frames":[{"at":Time::ZERO,"heading":0,"yaw":3,"pitch":-6,"leader":2,
       "people":[{"id":2,"yaw":4,"pitch":-6,"width":5,"height":10,"aim_yaw":3,"aim_pitch":-6,"visible":true}]}]}}}},
    {"op":"create","id":"trim","name":"Run","object":{"kind":"clip","source":"pair","span":span}},
    {"op":"create","id":"turn","name":"Turn","object":{"kind":"shot","source":"trim","size":size,"duration":duration,
      "camera":{"projection":{"kind":"panorama","horizon":"locked","follow":"ahead"}}}},
    {"op":"create","id":"film","name":"Trip","object":{"kind":"sequence","size":size,"frame_duration":step,
      "shots":[{"id":"first","shot":"turn"}],"audio":[{"id":"sound","source":"trim","offset":Time::ZERO,"span":span}]}}
  ]))?;
  let project = Project::default().edit(&edits)?;
  let status = Status {
    id: Uuid::new_v4(),
    project: Uuid::new_v4(),
    base: Uuid::new_v4(),
    token: Uuid::new_v4(),
    generation: 1,
    dirty: false,
    can_undo: false,
    can_redo: false,
  };
  Model::open(Snapshot { status, project }, None, Some(id("film")))
}

fn update(m: &mut Model, edits: &[Edit]) -> anyhow::Result<crate::model::Refresh> {
  let project = m.project.edit(edits)?;
  let status = Status {
    token: Uuid::new_v4(),
    generation: m.status.generation + 1,
    dirty: true,
    ..m.status.clone()
  };
  m.refresh(Snapshot { project, status })
}

fn look(source: Option<&str>, follow: Option<PanoramaFollow>) -> Look {
  Look {
    placement: source.is_none().then(|| id("first")),
    shot: id(source.unwrap_or("turn")),
    camera: Camera {
      yaw: 27.,
      zoom: 1.25,
      ..Default::default()
    }
    .for_panorama(false)
    .with_follow(follow),
  }
}

#[test]
fn an_updated_scan_or_aim_keeps_inspection_and_the_sound_clock() -> anyhow::Result<()> {
  for source in [None, Some("pair"), Some("trim"), Some("turn")] {
    for follow in [
      None,
      Some(PanoramaFollow::Ahead),
      Some(PanoramaFollow::Person(2)),
    ] {
      let mut m = initial()?;
      if let Some(s) = source {
        m.select_source(Some(id(s)))?;
      }
      let lens = look(source, follow);
      m.look = Some(lens.clone());
      let step = Time::new(1, 30)?;
      m.cadence = Some(step);
      let mut track = m
        .project
        .panorama_media(&id("pair"))
        .unwrap()
        .panorama_tracking()
        .unwrap()
        .clone();
      track.easing = review_core::Easing::Monotone;
      std::sync::Arc::make_mut(&mut track.frames)[0].people[0].aim_yaw = 6.;
      for edit in [
        Edit::SetPanoramaReadout {
          id: id("pair"),
          readout: Some(PanoramaReadout {
            first_row_ms: 1.,
            last_row_ms: 14.,
          }),
        },
        Edit::SetPanoramaTracking {
          id: id("pair"),
          tracking: Some(track),
        },
      ] {
        let change = update(&mut m, &[edit])?;
        assert!(change.picture && !change.remapped);
        assert!(!change.clock && !change.waveform && !change.source_wave);
        assert!(change.affected.contains(&id("film")));
        assert_eq!(m.look.as_ref(), Some(&lens));
        assert_eq!(m.cadence, Some(step));
      }
    }
  }
  Ok(())
}

#[test]
fn a_reused_person_number_or_an_authored_camera_change_releases_the_old_inspection()
-> anyhow::Result<()> {
  let mut m = initial()?;
  m.look = Some(look(None, Some(PanoramaFollow::Person(2))));
  let mut tracking = m
    .project
    .panorama_media(&id("pair"))
    .unwrap()
    .panorama_tracking()
    .unwrap()
    .clone();
  std::sync::Arc::make_mut(&mut tracking.frames)[0].people[0].yaw = -43.;
  update(
    &mut m,
    &[Edit::SetPanoramaTracking {
      id: id("pair"),
      tracking: Some(tracking),
    }],
  )?;
  assert!(m.look.is_none());
  m.look = Some(look(None, None));
  update(
    &mut m,
    &[Edit::SetCamera {
      id: id("turn"),
      camera: Camera::default().for_panorama(false),
    }],
  )?;
  assert!(m.look.is_none());
  m.look = Some(look(None, Some(PanoramaFollow::Ahead)));
  update(
    &mut m,
    &[Edit::SetPanoramaTracking {
      id: id("pair"),
      tracking: None,
    }],
  )?;
  assert!(m.look.is_none());
  Ok(())
}

#[test]
fn extending_a_track_preserves_the_local_pick_until_a_previous_box_disappears() -> anyhow::Result<()>
{
  let mut m = initial()?;
  let mut pass = m
    .project
    .panorama_media(&id("pair"))
    .unwrap()
    .panorama_tracking()
    .unwrap()
    .clone();
  let mut first = pass.frames[0].clone();
  first.at = Time::seconds(1);
  let mut last = first.clone();
  last.at = Time::seconds(3);
  let mut blank = pass.frames[0].clone();
  blank.people.clear();
  blank.leader = None;
  pass.frames = vec![blank, first.clone(), last.clone()].into();
  let edit = |p| Edit::SetPanoramaTracking {
    id: id("pair"),
    tracking: Some(p),
  };
  update(&mut m, &[edit(pass.clone())])?;
  let lens = look(None, Some(PanoramaFollow::Person(2)));
  m.look = Some(lens.clone());
  let mut earlier = first.clone();
  earlier.at = Time::ZERO;
  let mut extra = first.clone();
  extra.at = Time::seconds(2);
  pass.frames = vec![earlier, first, extra, last].into();
  update(&mut m, &[edit(pass.clone())])?;
  assert_eq!(m.look.as_ref(), Some(&lens));
  pass.frames = pass.frames[..3].into();
  update(&mut m, &[edit(pass)])?;
  assert!(m.look.is_none());
  Ok(())
}

#[test]
fn masking_an_unchanged_box_during_a_crossing_keeps_the_personal_lock() -> anyhow::Result<()> {
  let mut m = initial()?;
  let mut pass = m
    .project
    .panorama_media(&id("pair"))
    .unwrap()
    .panorama_tracking()
    .unwrap()
    .clone();
  pass.frames = (0..5)
    .map(|n| {
      let mut f = pass.frames[0].clone();
      f.at = Time::millis(n * 200);
      f.people[0].yaw += n as f64;
      f
    })
    .collect::<Vec<_>>()
    .into();
  let edit = |p| Edit::SetPanoramaTracking {
    id: id("pair"),
    tracking: Some(p),
  };
  update(&mut m, &[edit(pass.clone())])?;
  let lens = look(None, Some(PanoramaFollow::Person(2)));
  m.look = Some(lens.clone());
  let f = &mut std::sync::Arc::make_mut(&mut pass.frames)[2];
  f.people[0].visible = false;
  f.leader = None;
  update(&mut m, &[edit(pass.clone())])?;
  assert_eq!(m.look.as_ref(), Some(&lens));
  let first = &mut std::sync::Arc::make_mut(&mut pass.frames)[0];
  first.people[0].visible = false;
  first.leader = None;
  update(&mut m, &[edit(pass)])?;
  assert!(m.look.is_none());
  Ok(())
}
