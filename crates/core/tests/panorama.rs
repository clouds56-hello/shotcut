use review_core::*;
use serde_json::{Value, json};

fn id(s: &str) -> Id {
  s.parse().unwrap()
}
fn edits(x: Value) -> Vec<Edit> {
  serde_json::from_value(x).unwrap()
}

fn setup() -> Project {
  let t = Time::seconds;
  let size = json!({"width":640,"height":360});
  Project::default().edit(&edits(json!([
   {"op":"create","id":"pair","name":"Ski pole","object":{"kind":"media","path":"pole.OSV","media":{"kind":"panorama","eye_size":3840,"duration":t(8),"frame_duration":{"ticks":1001,"scale":30000},"has_audio":true}}},
   {"op":"create","id":"section","name":"Crossing","object":{"kind":"clip","source":"pair","span":{"start":t(2),"duration":t(5)}}},
   {"op":"create","id":"look","name":"Other side","object":{"kind":"shot","source":"section","size":size,"offset":t(1),"duration":t(2),
     "camera":{"projection":{"kind":"panorama","horizontal_fov":90,"horizon":"locked","stitch":"water"},"pitch":12,"zoom":2},
     "time_map":[{"at":t(0),"input":t(0)},{"at":t(2),"input":t(4)}],
     "motion":{"kind":"inline","animation":{"duration":t(2),"channels":[{"property":"yaw","keys":[{"at":t(0),"value":170},{"at":t(2),"value":190}]}]}}}},
   {"op":"create","id":"insert","name":"Flat","object":{"kind":"clip","source":"look","span":{"start":t(0),"duration":t(1)}}},
   {"op":"create","id":"edit","name":"Ski trip","object":{"kind":"sequence","size":size,"frame_duration":{"ticks":1,"scale":30},"shots":[{"id":"first","shot":"look"}],
    "audio":[{"id":"sound","source":"section","span":{"start":t(0),"duration":t(2)},"offset":t(1)}]}}
 ]))).unwrap()
}

#[test]
fn a_turn_crosses_the_back_seam_on_the_shot_clock_while_the_recording_runs_faster()
-> Result<(), Error> {
  let project = setup();
  let p: Project = serde_json::from_slice(&serde_json::to_vec(&project).unwrap()).unwrap();
  assert_eq!(project, p);
  let frame = p.frame(&id("edit"), Time::seconds(1))?;
  let camera = frame.picture.camera;
  assert_eq!((camera.yaw, camera.pitch), (180., 12.));
  let view = camera.panorama().unwrap();
  assert_eq!(view.horizon, Horizon::Locked);
  assert_eq!(view.stitch, Stitch::Water);
  assert!((view.fov_at(camera.zoom) - 53.13010235).abs() < 1e-6);
  assert_eq!(frame.audio[0].input.at, Time::seconds(4));
  assert_eq!(frame.sources()[0].at, Time::seconds(5));
  assert_eq!(
    p.source_sound(&id("section"))?.unwrap().source.at,
    Time::seconds(2)
  );
  for s in ["pair", "section"] {
    assert!(p.is_panorama(&id(s)));
    let pic = p.source_picture(&id(s), Time::ZERO)?;
    assert!(matches!(pic.content, Content::Panorama { .. }));
    assert_eq!(pic.camera.panorama(), Some(Panorama::default()));
  }
  assert!(!p.is_panorama(&id("insert")));
  assert!(matches!(
    p.source_picture(&id("insert"), Time::ZERO)?.content,
    Content::Filmed { .. }
  ));
  assert_eq!(p.shot_original(&id("look")), Some(&id("pair")));
  Ok(())
}

#[test]
fn spherical_cameras_validate_the_source_and_angular_motion() {
  let project = setup();
  let good=project.edit(&edits(json!([
   {"op":"create","id":"framed","name":"Framed","object":{"kind":"shot","source":"insert","size":{"width":480,"height":480},"duration":Time::seconds(1)}}
 ]))).unwrap();
  for op in [
    json!({"op":"set_camera","id":"look","camera":{"x":1}}),
    json!({"op":"set_camera","id":"look","camera":{"projection":{"kind":"panorama","horizontal_fov":180}}}),
    json!({"op":"set_camera","id":"framed","camera":{"projection":{"kind":"panorama"}}}),
    json!({"op":"set_motion","id":"look","motion":{"kind":"inline","animation":{"duration":Time::seconds(1),"channels":[{"property":"x","keys":[{"at":Time::ZERO,"value":2}]}]}}}),
  ] {
    let err = good.edit(&edits(json!([op]))).unwrap_err().to_string();
    assert!(err.contains("panorama"), "{err}");
  }
}
