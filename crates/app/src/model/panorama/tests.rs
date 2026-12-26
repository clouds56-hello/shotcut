mod continuity;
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
    through: None,
    held_auto_zoom: None,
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
fn a_wide_inspection_changes_only_the_selected_displayed_picture() -> anyhow::Result<()> {
  let m = initial()?;
  let frame = m.project.frame(&id("film"), Time::ZERO)?;
  let mut picture = frame.picture.clone();
  let mut free = look(None, None);
  free.camera.zoom = 0.4;
  free.apply(&m.project, Some(&id("somewhere")), &mut picture)?;
  assert_eq!(picture, frame.picture);
  free.apply(&m.project, Some(&id("first")), &mut picture)?;
  assert_eq!(picture.panorama_mapping().unwrap().compression(), 0.74);
  assert_eq!(
    frame.picture.panorama_mapping().unwrap().compression(),
    review_core::PanoramaCorrection::Auto
      .at_fov(96.)
      .compression()
  );
  let follow = look(None, Some(PanoramaFollow::Person(2)));
  follow.apply(&m.project, Some(&id("first")), &mut picture)?;
  assert_eq!(picture.panorama_mapping(), follow.camera.panorama_mapping());
  assert_eq!(frame, m.project.frame(&id("film"), Time::ZERO)?);
  Ok(())
}

#[test]
fn a_wide_drag_keeps_the_grabbed_direction_under_the_pointer_across_the_meridian() {
  use review_core::Panorama;
  let mut free = look(None, None);
  free.camera.zoom = 0.45;
  free.camera.yaw = 176.;
  free.camera.pitch = -19.;
  for roll in [0., 17., -10.] {
    free.camera.roll = roll;
    let map = free.camera.panorama_mapping().unwrap();
    let bearing = |cam: Camera, point: [f32; 2]| {
      Panorama::rotation(cam.yaw, cam.pitch, cam.roll)
        .transform_vector3d(map.ray(point.map(f64::from)))
    };
    for (from, to) in [
      ([0.4, 0.], [0., 0.]),
      ([0.39, 0.08], [-0.16, 0.11]),
      ([-0.3, -0.16], [0.23, -0.04]),
    ] {
      let next = free.dragged(map, from, to);
      assert_eq!(next.roll, roll);
      assert_eq!(next.zoom, free.camera.zoom);
      let delta = bearing(free.camera, from) - bearing(next, to);
      assert!(delta.length() < 1e-9, "{roll} {from:?} {to:?} {delta:?}");
    }
  }
}

#[test]
fn first_drag_from_a_wide_shot_uses_the_bearing_visible_before_free_look() {
  let mut shot = look(None, None);
  shot.camera.zoom = 0.45;
  shot.camera.yaw = 0.;
  let source = shot
    .camera
    .with_correction(review_core::PanoramaCorrection::Perspective)
    .panorama_mapping()
    .unwrap();
  let ray = source.ray([0.25, 0.]);
  let turned = shot.dragged(source, [0.25, 0.], [0., 0.]);
  assert!((turned.yaw - ray.y.atan2(ray.x).to_degrees()).abs() < 1e-8);
  assert_eq!(turned.zoom, shot.camera.zoom);
}

#[test]
fn a_horizontal_drag_keeps_turning_the_same_way_near_the_poles() {
  let mut free = look(None, None);
  free.camera.zoom = 0.3;
  free.camera.yaw = 0.;
  for pitch in [-90., -70., -50., -31., 0., 20., 40., 60., 80., 90.] {
    free.camera.pitch = pitch;
    let mut previous = 0.;
    for i in 0..=500 {
      let map = free.camera.panorama_mapping().unwrap();
      let next = free.dragged(map, [0., 0.], [i as f32 / 1000., 0.]);
      assert!((-90. ..=90.).contains(&next.pitch));
      assert!(
        (0. ..1.).contains(&(previous - next.yaw)),
        "{pitch} {i} {previous} {}",
        next.yaw
      );
      previous = next.yaw;
    }
  }
}

#[test]
fn manual_zoom_uses_the_displayed_scale_and_keeps_the_selected_person() -> anyhow::Result<()> {
  let m = initial()?;
  let before = m.status.clone();
  let mut view = look(None, Some(PanoramaFollow::Person(2)));
  view.camera = view.camera.with_auto_zoom(Some(Default::default()));
  let mut frame = m.project.frame(&id("film"), Time::ZERO)?;
  let saved = frame.picture.camera;
  view.apply(&m.project, Some(&id("first")), &mut frame.picture)?;
  let shown = Look {
    camera: frame.picture.camera,
    ..view.clone()
  };
  assert!(shown.camera.zoom > 1.3);
  assert_eq!(view.camera.zoom, 1.);
  let wheel = shown.zoomed(5.);
  assert!((wheel.zoom - shown.camera.zoom * 0.03_f64.exp()).abs() < 1e-9);
  assert_eq!(
    wheel.panorama().unwrap().follow,
    Some(PanoramaFollow::Person(2))
  );
  assert!(wheel.panorama().unwrap().auto_zoom.is_none());
  let displayed = frame.picture.panorama_mapping().unwrap();
  let drag = shown.dragged(displayed, [0.; 2], [56. / 640., 15. / 640.]);
  assert!(drag.panorama().unwrap().follow.is_none());
  assert!(drag.panorama().unwrap().auto_zoom.is_none());
  assert_eq!(drag.zoom, shown.camera.zoom);
  assert_eq!(m.status.token, before.token);
  assert_eq!(
    m.project.frame(&id("film"), Time::ZERO)?.picture.camera,
    saved
  );
  Ok(())
}

#[test]
fn a_custom_zoom_survives_manual_takeover_only_on_its_own_placement() -> anyhow::Result<()> {
  let person = Some(PanoramaFollow::Person(2));
  let mut shown = look(None, person);
  let settings = PanoramaZoom {
    target_height: 0.28,
    min_fov: 20.,
    max_fov: 130.,
    response: review_core::ZoomResponse::Quick,
  };
  let mut requested = shown.clone();
  requested.request_camera(shown.camera.with_auto_zoom(Some(settings)), None)?;
  assert_eq!(requested.camera.zoom, 1.);
  assert_eq!(requested.held_auto_zoom, None);

  // The wheel can arrive while the current surface still shows a
  // different lens. Keep the most recent settings through a handoff.
  let fixed = shown.zoomed(2.);
  shown.request_camera(fixed, Some(&requested))?;
  assert_eq!(shown.camera, fixed);
  assert_eq!(shown.camera.panorama().unwrap().auto_zoom, None);
  let held: Look = serde_json::from_slice(&serde_json::to_vec(&shown)?)?;
  assert_eq!(held.zoom_settings(), Some(settings));

  let mut next = look(None, person);
  next.placement = Some(id("second"));
  next.request_camera(fixed, Some(&held))?;
  assert_eq!(next.zoom_settings(), None);

  let resume = held.camera.with_auto_zoom(held.zoom_settings());
  shown.request_camera(resume, Some(&held))?;
  assert_eq!(shown.camera.panorama().unwrap().auto_zoom, Some(settings));
  assert_eq!(shown.held_auto_zoom, None);
  Ok(())
}

#[test]
fn the_wheel_starts_at_the_displayed_zoom_even_beyond_the_usual_stops() -> anyhow::Result<()> {
  let settings = PanoramaZoom {
    min_fov: 5.,
    max_fov: 165.,
    ..Default::default()
  };
  for (field, delta) in [(8_f64, -2_f32), (156., 2.)] {
    let mut shown = look(None, Some(PanoramaFollow::Ahead));
    shown.camera = shown.camera.with_auto_zoom(Some(settings));
    let initial = 48_f64.to_radians().tan() / (field.to_radians() / 2.).tan();
    shown.camera.zoom = initial;
    let adjusted = shown.zoomed(delta);
    assert!((adjusted.zoom / initial - (f64::from(delta) * 0.006).exp()).abs() < 1e-9);
    shown.request_camera(adjusted, None)?;
    assert_eq!(shown.zoom_settings(), Some(settings));
    let back = shown.zoomed(-delta);
    assert!((back.zoom - initial).abs() < 1e-9);
    assert!(back.panorama().unwrap().auto_zoom.is_none());
    let mut manual = look(None, None);
    manual.camera.zoom = initial;
    assert_eq!(manual.zoomed(-delta).zoom, initial);
    assert!((manual.zoomed(delta).zoom - adjusted.zoom).abs() < 1e-9);
  }
  Ok(())
}

#[test]
fn the_zoom_lane_draws_automatic_motion_without_inventing_keys() -> anyhow::Result<()> {
  let mut m = initial()?;
  let mut pass = m
    .project
    .panorama_media(&id("pair"))
    .unwrap()
    .panorama_tracking()
    .unwrap()
    .clone();
  let first = pass.frames[0].clone();
  pass.frames = (0..20)
    .map(|i| {
      let mut f = first.clone();
      f.at = Time::millis(i * 200);
      f.people[0].height = 20. - i as f64 * 0.76;
      f
    })
    .collect();
  let camera = m
    .project
    .shot(&id("turn"))?
    .camera
    .with_auto_zoom(Some(Default::default()));
  let saved = update(
    &mut m,
    &[
      Edit::SetPanoramaTracking {
        id: id("pair"),
        tracking: Some(pass),
      },
      Edit::SetCamera {
        id: id("turn"),
        camera,
      },
    ],
  )?;
  assert!(saved.picture && !saved.waveform && !saved.clock);
  assert!(m.camera_track.visible());
  assert_eq!(m.camera_track.zoom.count, 0);
  let curve = &m.camera_track.zoom.strips[0].curve;
  assert!(curve.points.len() > 12);
  let last = curve.points.last().unwrap();
  let before = m
    .project
    .frame(&id("film"), Time::millis(3999))?
    .picture
    .camera
    .zoom;
  assert!(last.value > curve.points[0].value * 1.3);
  assert!((last.value - before).abs() < 1e-8);
  for p in &curve.points[..curve.points.len() - 1] {
    assert_eq!(
      m.project.frame(&id("film"), p.at)?.picture.camera.zoom,
      p.value
    );
  }
  Ok(())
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
