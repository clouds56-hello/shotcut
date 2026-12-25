use anyhow::{Result, ensure};
use review_agent::Session;
use review_core::Time;
use serde_json::{Value, json};
use std::fs;

fn ask(session: &Session, request: Value) -> Result<Value> {
  let response = session.respond(&serde_json::to_vec(&request)?);
  ensure!(response.ok, "{request} failed: {:?}", response.error);
  Ok(response.data.unwrap())
}

#[test]
fn prepare_a_panorama_move_without_opening_the_recording_or_changing_the_cut() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let root = temp.path().canonicalize()?;
  let session = Session {
    working: Some(root.join("plan.changes")),
    project: Some(root.join("plan.review")),
    ..Default::default()
  };
  let files = || -> Result<_> {
    Ok((
      fs::read(root.join("plan.review"))?,
      fs::read(root.join("plan.changes"))?,
    ))
  };
  let history = ask(&session, json!({"op":"init"}))?;
  let base = ask(
    &session,
    json!({"op":"checkout","revision":history["branches"]["main"]}),
  )?;
  let t = Time::seconds;
  let size = json!({"width":1280,"height":720});
  let step = Time::new(1, 30)?;
  let frames:Vec<_>=(0..4).map(|n|json!({
    "at":t(n),"heading":0,"yaw":7,"pitch":-5,"leader":8,
    "people":[{"id":8,"yaw":40+n*12,"pitch":-10,"width":4,"height":9,"aim_yaw":38+n*12,"aim_pitch":-8,"visible":true}]
  })).collect();
  let take = ask(
    &session,
    json!({"op":"apply","token":base["token"],"edits":[
      {"op":"create","id":"hill","name":"Slope","object":{"kind":"media","path":"hill.osv","media":{
        "kind":"panorama","eye_size":1920,"duration":t(4),"frame_duration":step,"has_audio":true,
        "tracking":{"span":{"start":t(0),"duration":t(4)},"frames":frames}}}},
      {"op":"create","id":"pan","name":"Pan","object":{"kind":"shot","source":"hill","duration":t(3),
        "offset":t(1),"size":size,"camera":{"projection":{"kind":"panorama","horizon":"locked","follow":"ahead","auto_zoom":{}}}}},
      {"op":"create","id":"run","name":"Run","object":{"kind":"sequence","size":size,"frame_duration":step,
        "shots":[{"id":"first","shot":"pan"}],"audio":[{"id":"ski","source":"hill","offset":t(1),
        "span":{"start":t(0),"duration":t(3)}}]}}
    ]}),
  )?;
  let published = ask(
    &session,
    json!({"op":"publish","token":take["token"],"branch":"main","message":"Keep the original angle"}),
  )?;
  let request = json!({"op":"plan_panorama","id":"pan","keys":[
    {"at":t(0),"aim":{"kind":"person","person":8,"anchor":[0.35,0.51],"target_height":0.24}},
    {"at":t(1),"aim":{"kind":"person","person":8,"sample_at":Time::millis(1250),"horizontal_fov":58}},
    {"at":t(2),"aim":{"kind":"hold"}},
    {"at":t(3),"aim":{"kind":"angle","yaw":104,"pitch":-3,"horizontal_fov":90}}
  ]});
  let before = files()?;
  let still = Session {
    output: Some(root.join("inspect.png")),
    ..session.clone()
  };
  let mut preview = json!({
    "op":"render_source","id":"pan","at":t(0),
    "from":{"kind":"revision","revision":published["base"]},"free_look":true
  });
  for message in [
    "free_look requires a panorama camera",
    "free_look cannot follow a person or heading",
  ] {
    let rejected = still.respond(&serde_json::to_vec(&preview)?);
    assert_eq!(rejected.error.unwrap()["message"], message);
    assert!(!root.join("inspect.png").exists());
    preview["panorama"] =
      json!({"projection":{"kind":"panorama","horizon":"locked","follow":"ahead"}});
  }
  assert_eq!(before, files()?);
  let proposal = ask(&session, request.clone())?;
  assert_eq!(proposal["releases_follow"], true);
  assert_eq!(proposal["source"], "hill");
  assert_eq!(proposal["keys"][1]["source_at"], json!(t(2)));
  assert_eq!(
    proposal["keys"][1]["subject"]["observed_at"],
    json!(Time::millis(2250))
  );
  assert_eq!(proposal["keys"][1]["yaw"], proposal["keys"][2]["yaw"]);
  assert_eq!(proposal["edits"][0]["op"], "set_camera");
  assert_eq!(proposal["edits"][1]["op"], "set_motion");
  let mut bad = request.clone();
  bad["keys"][0]["aim"]["person"] = json!(7);
  assert!(ask(&session, bad).is_err());
  assert_eq!(files()?, before);

  let frame = |at| ask(&session, json!({"op":"frame","sequence":"run","at":at}));
  let measurement = json!({"op":"panorama_framing","id":"pan","person":8,"times":[t(0),t(1)]});
  let saved = ask(&session, measurement.clone())?;
  let previous = frame(t(1))?;
  let changed = ask(
    &session,
    json!({"op":"apply","token":published["token"],"edits":proposal["edits"]}),
  )?;
  let files_before_read = files()?;
  let now = ask(&session, measurement.clone())?;
  assert_eq!(now["source"], "hill");
  assert_eq!(now["samples"][0]["source_at"], json!(t(1)));
  assert_eq!(now["samples"][0]["framing"]["state"], "inside");
  assert!((now["samples"][0]["framing"]["height"].as_f64().unwrap() - 0.24).abs() < 1e-7);
  assert_ne!(saved, now);
  let mut historical = measurement;
  historical["revision"] = published["base"].clone();
  assert_eq!(ask(&session, historical)?, saved);
  assert_eq!(files()?, files_before_read);
  let applied = frame(t(1))?;
  assert_ne!(previous["picture"]["camera"], applied["picture"]["camera"]);
  assert_eq!(
    previous["picture"]["content"],
    applied["picture"]["content"]
  );
  assert_eq!(previous["audio"], applied["audio"]);
  assert_eq!(
    applied["picture"]["camera"],
    frame(Time::millis(1650))?["picture"]["camera"]
  );
  assert!(
    applied["picture"]["camera"]["projection"]
      .get("follow")
      .is_none()
  );
  let mut earlier = request.clone();
  earlier["revision"] = published["base"].clone();
  assert_eq!(ask(&session, earlier)?, proposal);
  assert_eq!(ask(&session, request)?["edits"], json!([]));
  let restored = ask(&session, json!({"op":"undo","token":changed["token"]}))?;
  assert_eq!(previous, frame(t(1))?);

  // A saved response belongs to one camera. The original recording,
  // measurement on the earlier revision and restored frame stay intact.
  let quick = ask(
    &session,
    json!({"op":"apply","token":restored["token"],"edits":[
      {"op":"set_camera","id":"pan","camera":{"projection":{
        "kind":"panorama","horizon":"locked","follow":{"person":8},"auto_zoom":{"response":"quick"}
      }}}
    ]}),
  )?;
  let selected = frame(t(1))?;
  assert_eq!(
    selected["picture"]["camera"]["projection"]["auto_zoom"]["response"],
    "quick"
  );
  assert_eq!(
    selected["picture"]["content"],
    previous["picture"]["content"]
  );
  assert_eq!(selected["audio"], previous["audio"]);
  let old = ask(
    &session,
    json!({"op":"frame","sequence":"run","at":t(1),"revision":published["base"]}),
  )?;
  assert_eq!(old, previous);
  ask(&session, json!({"op":"undo","token":quick["token"]}))?;
  assert_eq!(previous, frame(t(1))?);
  Ok(())
}
