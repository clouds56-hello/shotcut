use super::*;
use review_core::{Object, Transition};

/// The middle angle starts one second into the recording and covers
/// 1.5 seconds of input in 2 seconds of shot time, including a hold.
fn through_angles() -> anyhow::Result<Model> {
  let mut m = initial()?;
  let size = m.project.shot(&id("turn"))?.size;
  let camera = json!({"yaw":64,"projection":{"kind":"panorama","horizon":"locked"}});
  let s = Time::seconds;
  let ms = Time::millis;
  let changes: Vec<Edit> = serde_json::from_value(json!([
    {"op":"replace","id":"turn","object":{"kind":"shot","source":"trim","size":size,"duration":s(1),"camera":camera}},
    {"op":"create","id":"tail","name":"Second trim","object":{"kind":"clip","source":"pair",
      "span":{"start":ms(750),"duration":s(3)}}},
    {"op":"create","id":"side","name":"To the side","object":{"kind":"shot","source":"tail","size":size,
      "offset":ms(250),"duration":s(2),"camera":camera,
      "time_map":[{"at":s(0),"input":s(0)},{"at":s(1),"input":ms(1500)},{"at":s(2),"input":ms(1500)}]}},
    {"op":"create","id":"away","name":"Look ahead","object":{"kind":"shot","source":"pair","size":size,
      "offset":ms(2500),"duration":ms(500),"camera":camera}},
    {"op":"replace","id":"film","object":{"kind":"sequence","size":size,"frame_duration":Time::new(1,30)?,
      "shots":[{"id":"first","shot":"turn"},{"id":"second","shot":"side"},
               {"id":"third","shot":"away"},{"id":"repeat","shot":"turn"}]}}
  ]))?;
  update(&mut m, &changes)?;
  Ok(m)
}

fn middle(follow: Option<PanoramaFollow>) -> Look {
  let mut view = look(None, follow);
  view.shot = id("side");
  view.placement = Some(id("second"));
  view
}

#[test]
fn only_a_monitor_follow_crosses_adjacent_angles_and_a_retimed_trim() -> anyhow::Result<()> {
  let m = through_angles()?;
  let initial = m.status.token;
  for follow in [
    None,
    Some(PanoramaFollow::Ahead),
    Some(PanoramaFollow::Person(2)),
  ] {
    let view = middle(follow).bind(&m).unwrap();
    let restored: Look = serde_json::from_slice(&serde_json::to_vec(&view)?)?;
    assert_eq!(restored.bind(&m).unwrap(), view);
    for n in [3100, 0, 1450, 3210, 2700, 3650] {
      let at = Time::millis(n);
      let mut frame = m.project.frame(&id("film"), at)?;
      let saved = frame.picture.camera;
      let local = frame.placement == id("second");
      let active = local || (follow.is_some() && frame.placement != id("repeat"));
      assert_eq!(
        view.matches(Some(&frame.placement), &frame.picture.shot),
        local
      );
      assert_eq!(
        view.covers(Some(&frame.placement), &frame.picture.shot),
        active
      );
      view.apply(&m.project, Some(&frame.placement), &mut frame.picture)?;
      assert_eq!(frame.picture.camera != saved, active);
      assert_eq!(m.project.frame(&id("film"), at)?.picture.camera, saved);
    }
  }
  assert_eq!(m.status.token, initial);
  Ok(())
}

#[test]
fn picking_in_a_composed_shot_starts_fresh_but_respects_a_held_or_saved_lens() -> anyhow::Result<()>
{
  let mut m = through_angles()?;
  let person = PanoramaFollow::Person(2);
  let mut cut = middle(None);
  cut.camera.zoom = 3.5;
  let follow = cut.follow_preview(person, &m);
  assert_eq!(follow.zoom, 1.);
  assert_eq!(
    follow.panorama().unwrap().auto_zoom,
    Some(PanoramaZoom {
      response: review_core::ZoomResponse::Quick,
      ..Default::default()
    })
  );
  assert_eq!(follow.panorama().unwrap().follow, Some(person));
  assert_eq!(cut.camera.zoom, 3.5);
  m.look = Some(cut.clone());
  let held = cut.follow_preview(person, &m);
  assert_eq!(held.zoom, 3.5);
  assert!(held.panorama().unwrap().auto_zoom.is_none());
  m.look = None;
  let mut saved = middle(Some(PanoramaFollow::Ahead));
  let next = saved.follow_preview(person, &m);
  assert_eq!(next.zoom, saved.camera.zoom);
  assert!(next.panorama().unwrap().auto_zoom.is_none());
  let cfg = PanoramaZoom {
    target_height: 0.34,
    ..Default::default()
  };
  saved.camera = saved.camera.with_auto_zoom(Some(cfg));
  assert_eq!(
    saved
      .follow_preview(person, &m)
      .panorama()
      .unwrap()
      .auto_zoom,
    Some(cfg)
  );
  for source in ["pair", "trim"] {
    let mut original = look(None, Some(PanoramaFollow::Ahead));
    original.shot = id(source);
    original.camera = original.camera.with_auto_zoom(Some(Default::default()));
    let picked = original.follow_preview(person, &m);
    assert_eq!(
      picked.panorama().unwrap().auto_zoom,
      follow.panorama().unwrap().auto_zoom
    );
    let ahead = original.follow_preview(PanoramaFollow::Ahead, &m);
    assert_eq!(
      ahead.panorama().unwrap().auto_zoom,
      Some(PanoramaZoom::default())
    );
  }
  Ok(())
}

#[test]
fn a_lens_handoff_keeps_the_preview_zoom_until_reset_or_a_free_angle() -> anyhow::Result<()> {
  let m = through_angles()?;
  let person = Some(PanoramaFollow::Person(2));
  let config = PanoramaZoom {
    target_height: 0.27,
    ..Default::default()
  };
  let mut view = middle(person);
  view.camera = view.camera.with_auto_zoom(Some(config));
  let view = view.bind(&m).unwrap();
  let mut next = look(None, person);
  let wheel = next.zoomed(2.);
  next.request_camera(wheel, Some(&view))?;
  let held = next.bind(&m).unwrap();
  assert_eq!(held.zoom_settings(), Some(config));
  assert!(held.covers(Some(&id("third")), &id("away")));
  assert!(!held.covers(Some(&id("repeat")), &id("turn")));
  let mut free = middle(None);
  let displayed = PanoramaView::Perspective.mapping(held.camera).unwrap();
  free.request_camera(
    held.dragged(displayed, [0.; 2], [10. / 640., -6. / 640.]),
    Some(&held),
  )?;
  let free = free.bind(&m).unwrap();
  assert_eq!(free.zoom_settings(), Some(config));
  assert!(!free.covers(Some(&id("first")), &id("turn")));
  Ok(())
}

#[test]
fn a_follow_cannot_cross_a_time_skip_a_source_change_or_a_blend() -> anyhow::Result<()> {
  let lock = || middle(Some(PanoramaFollow::Person(2)));
  for case in ["skip", "other", "optics", "blend"] {
    let mut m = through_angles()?;
    let mut away = m.project.shot(&id("away"))?.clone();
    let mut edits = Vec::new();
    match case {
      "skip" => away.offset = Time::millis(2501),
      "other" => {
        let Object::Media(mut other) = m.project.get(&id("pair"))?.object.clone() else {
          unreachable!()
        };
        other.path = "other.osv".into();
        edits.push(Edit::Create {
          id: id("other"),
          name: "Another run".into(),
          object: Object::Media(other),
        });
        away.source = id("other");
      }
      "optics" => {
        if let review_core::Projection::Panorama(ref mut p) = away.camera.projection {
          p.stitch = review_core::Stitch::Water;
        }
      }
      _ => edits.push(Edit::SetTransition {
        id: id("film"),
        placement: id("third"),
        transition: Some(Transition {
          from: id("second"),
          duration: Time::millis(160),
          blend: Default::default(),
          easing: Default::default(),
        }),
      }),
    }
    edits.push(Edit::Replace {
      id: id("away"),
      object: Object::Shot(Box::new(away)),
    });
    update(&mut m, &edits)?;
    let view = lock().bind(&m).unwrap();
    assert!(view.covers(Some(&id("first")), &id("turn")));
    assert!(!view.covers(Some(&id("third")), &id("away")), "{case}");
    assert!(!view.covers(None, &id("side")));
    let visibility =
      crate::review::crossings::Report::measure(&m.project, &id("film"), &view, 2, || false)?;
    assert!(visibility.state(Time::millis(2750)).is_some());
    assert!(visibility.state(Time::millis(3060)).is_none());
    if case == "blend" {
      assert!(visibility.state(Time::millis(2900)).is_none());
      let mut other = lock();
      other.placement = Some(id("third"));
      other.shot = id("away");
      let view = other.bind(&m).unwrap();
      let incoming =
        crate::review::crossings::Report::measure(&m.project, &id("film"), &view, 2, || false)?;
      assert!(incoming.state(Time::millis(2900)).is_none());
      assert!(incoming.state(Time::seconds(3)).is_some());
    }
  }
  Ok(())
}

#[test]
fn camera_comparison_tracks_the_edit_and_closes_when_the_inspection_ends() -> anyhow::Result<()> {
  use crate::model::{Reference, ReferenceSource};
  let mut m = through_angles()?;
  m.look = middle(Some(PanoramaFollow::Person(2))).bind(&m);
  m.reference = Some(Reference {
    source: ReferenceSource::PanoramaPreview {},
    project: m.project.clone(),
  });
  update(
    &mut m,
    &[Edit::Rename {
      id: id("away"),
      name: "Finish".into(),
    }],
  )?;
  assert!(m.panorama_pair() && m.preview_pair());
  assert!(std::sync::Arc::ptr_eq(
    &m.project,
    &m.reference.as_ref().unwrap().project
  ));
  let mut camera = m.project.shot(&id("away"))?.camera;
  camera.yaw += 12.;
  let refresh = update(
    &mut m,
    &[Edit::SetCamera {
      id: id("away"),
      camera,
    }],
  )?;
  assert!(refresh.picture);
  assert!(m.look.is_none() && m.reference.is_none());
  Ok(())
}

#[test]
fn a_recognized_cut_is_rebound_after_reorder_and_released_on_camera_edit() -> anyhow::Result<()> {
  let mut m = through_angles()?;
  let person = Some(PanoramaFollow::Person(2));
  m.look = middle(person).bind(&m);
  update(
    &mut m,
    &[Edit::Reorder {
      id: id("film"),
      order: ["first", "repeat", "second", "third"].map(id).to_vec(),
    }],
  )?;
  let view = m.look.as_ref().unwrap();
  assert!(!view.covers(Some(&id("first")), &id("turn")));
  assert!(view.covers(Some(&id("repeat")), &id("turn")));
  assert!(view.covers(Some(&id("third")), &id("away")));
  let mut camera = m.project.shot(&id("away"))?.camera;
  camera.yaw = -70.;
  update(
    &mut m,
    &[Edit::SetCamera {
      id: id("away"),
      camera,
    }],
  )?;
  assert!(m.look.is_none());

  m.look = middle(person).bind(&m);
  let mut seq = m.project.sequence(&id("film"))?.clone();
  seq.shots.retain(|p| p.id != id("second"));
  update(
    &mut m,
    &[Edit::Replace {
      id: id("film"),
      object: Object::Sequence(seq),
    }],
  )?;
  assert!(m.look.is_none());
  Ok(())
}

#[test]
fn entries_use_the_delivery_grid_across_a_hold_and_stop_at_a_repeat() -> anyhow::Result<()> {
  use crate::model::{Reference, ReferenceSource};
  use crate::review::crossings::{Crossing, Report, State};
  let mut m = through_angles()?;
  let mut seq = m.project.sequence(&id("film"))?.clone();
  let step = Time::new(1001, 30000)?;
  seq.frame_duration = step;
  let mut edits = vec![Edit::Replace {
    id: id("film"),
    object: Object::Sequence(seq),
  }];
  for (s, yaw) in [("turn", 4.), ("side", 170.), ("away", 4.)] {
    let mut camera = m.project.shot(&id(s))?.camera;
    camera.yaw = yaw;
    edits.push(Edit::SetCamera { id: id(s), camera });
  }
  update(&mut m, &edits)?;
  m.look = middle(Some(PanoramaFollow::Person(2))).bind(&m);
  assert!(m.compared_person().is_none());
  m.reference = Some(Reference {
    source: ReferenceSource::PanoramaPreview {},
    project: m.project.clone(),
  });
  assert_eq!(m.compared_person(), Some(2));
  let token = m.status.token;
  let read = |m: &Model| {
    Report::measure(&m.project, &id("film"), m.look.as_ref().unwrap(), 2, || {
      false
    })
  };
  let r = read(&m)?;
  assert_eq!(
    r.crossings,
    [
      Crossing {
        at: step.times(30)?,
        entering: false
      },
      Crossing {
        at: step.times(90)?,
        entering: true
      },
    ]
  );
  assert_eq!(r.state(step.times(29)?), Some(State::In));
  assert_eq!(r.state(step.times(30)?), Some(State::Out));
  assert_eq!(r.state(step.times(89)?), Some(State::Out));
  assert_eq!(r.state(step.times(90)?), Some(State::In));
  assert_eq!(r.state(step.times(105)?), None);
  let r = Report::measure(&m.project, &id("film"), m.look.as_ref().unwrap(), 2, || {
    true
  })?;
  assert!(r.runs.is_empty());
  assert_eq!(m.status.token, token);
  m.look = middle(Some(PanoramaFollow::Ahead)).bind(&m);
  assert!(m.compared_person().is_none());
  Ok(())
}

#[test]
fn scans_are_discarded_on_retarget_or_refresh_and_ignore_monitor_zoom() -> anyhow::Result<()> {
  use crate::model::{Reference, ReferenceSource};
  use crate::review::crossings::Crossings;
  use std::time::{Duration, Instant};
  let mut m = through_angles()?;
  m.look = middle(Some(PanoramaFollow::Person(2))).bind(&m);
  m.reference = Some(Reference {
    source: ReferenceSource::PanoramaPreview {},
    project: m.project.clone(),
  });
  let mut scan = Crossings::default();
  let start = Instant::now();
  let wait = |scan: &mut Crossings, m: &Model| {
    while !scan.poll(m) {
      assert!(start.elapsed() < Duration::from_secs(20));
      std::thread::yield_now();
    }
    assert_eq!(scan.status(m)["state"], "ready");
  };
  scan.poll(&m);
  m.look = middle(Some(PanoramaFollow::Ahead)).bind(&m);
  assert!(!scan.poll(&m));
  assert!(scan.status(&m).is_null());
  m.look = middle(Some(PanoramaFollow::Person(2))).bind(&m);
  wait(&mut scan, &m);
  let token = m.status.token;
  let report = scan.status(&m);
  m.look.as_mut().unwrap().camera.zoom = 1.4;
  m.seek(Time::millis(1500));
  assert!(!scan.poll(&m));
  assert_eq!(scan.status(&m)["count"], report["count"]);
  assert_eq!(scan.status(&m)["state"], "ready");
  assert_eq!(m.status.token, token);
  update(
    &mut m,
    &[Edit::Rename {
      id: id("turn"),
      name: "Renamed".into(),
    }],
  )?;
  assert_eq!(scan.status(&m)["state"], "scanning");
  wait(&mut scan, &m);
  m.reference = None;
  assert!(scan.status(&m).is_null());
  Ok(())
}
