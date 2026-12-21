use anyhow::Result;
use review_agent::Session;
use review_store::{Actor, Encoding, History, Origin, RenderSource};
use serde_json::{Value, json};
use std::fs;

fn run(session: &Session, request: Value) -> Value {
  let result = session.respond(&serde_json::to_vec(&request).unwrap());
  result.data.unwrap_or_else(|| result.error.unwrap())
}

#[test]
fn find_a_renamed_movie_reopen_the_original_cut_and_recover_an_interrupted_write() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let root = temp.path();
  let path = root.join("project.review");
  let working = root.join("preview.changes");
  let history = History::create(&path)?;
  let base = history.head(&"main".parse().unwrap())?;
  let work = history.checkout(base, &working)?;
  let mut client = Session {
    project: Some(path.clone()),
    working: Some(working.clone()),
    media_root: Some(root.to_owned()),
    ..Default::default()
  };
  let raster = root.join("background.png");
  image::RgbaImage::from_pixel(128, 72, image::Rgba([230, 52, 64, 255])).save(&raster)?;
  let create = run(
    &client,
    json!({"op":"import","token":work.status()?.token,"items":[
      {"id":"still","name":"Sunrise","path":"background.png"}
    ]}),
  );
  let size = json!({"width":128,"height":72});
  let applied = run(
    &client,
    json!({"op":"apply","token":create["token"],"edits":[
      {"op":"create","id":"opener","name":"Opener","object":{
        "kind":"shot","source":"still","duration":{"ticks":1,"scale":4},"size":size}},
      {"op":"create","id":"film","name":"The road","object":{
        "kind":"sequence","size":size,"frame_duration":{"ticks":1,"scale":24},"shots":[{"id":"a","shot":"opener"}]}}
    ]}),
  );
  assert_eq!(applied["dirty"], true, "{applied}");
  let original = work.state()?;
  let from = json!({"kind":"working","token":original.status.token});
  let still = json!({"op":"render_frame","from":from,"sequence":"film","at":{"ticks":0,"scale":1}});
  let first = root.join("before.png");
  client.output = Some(first.clone());
  assert_eq!(run(&client, still.clone())["output"]["size"], size);
  let movie = root.join("movie.mp4");
  client.output = Some(movie.clone());
  let mut request = json!({"op":"export","sequence":"film","from":from,"full":true});
  let before = fs::read(&path)?;
  request["record"] = json!(false);
  assert_eq!(run(&client, request.clone())["delivery"], Value::Null);
  assert!(movie.exists());
  assert_eq!(fs::read(&path)?, before);
  client.project = None;
  client.output = Some(root.join("solo.mp4"));
  request["record"] = json!(true);
  assert_eq!(run(&client, request.clone())["code"], "invalid_request");
  assert!(!root.join("solo.mp4").exists());
  request.as_object_mut().unwrap().remove("record");
  let solo = run(&client, request.clone());
  assert_eq!(solo["output"]["frames"], 6, "{solo}");
  assert_eq!(solo["delivery"], Value::Null);
  assert_eq!(fs::read(&path)?, before);
  client.project = Some(path.clone());
  client.output = Some(movie.clone());
  let bytes = fs::read(&movie)?;
  assert_eq!(run(&client, request.clone())["code"], "media_error");
  assert_eq!(fs::read(&movie)?, bytes);
  assert_eq!(fs::read(&path)?, before);
  assert!(history.deliveries(false)?.is_empty());

  let tracked = root.join("tracked.mp4");
  client.output = Some(tracked.clone());
  let output = run(&client, request.clone());
  let id = &output["delivery"]["id"];
  assert!(id.is_string(), "{output}");
  assert_eq!(output["identity"]["sha256"].as_str().unwrap().len(), 64);
  assert_eq!(output["delivery"]["kind"], "working");
  assert_eq!(work.status()?, original.status);
  let renamed = root.join("screening.mp4");
  fs::rename(&tracked, &renamed)?;
  client.output = None;
  client.movie = Some(renamed.clone());
  let found = run(&client, json!({"op":"match_movie"}));
  assert_eq!(found["matches"][0]["delivery"]["id"], *id, "{found}");
  assert_eq!(found["matches"][0]["match"], "full");
  assert_eq!(found["matches"][0]["complete"], true);
  let mut partial = review_agent::MatchedMovie {
    project: original.status.project,
    identity: review_media::file_identity(&renamed, false)?,
    matches: vec![],
  };
  let mut observed = review_agent::identify_movie(&history, &renamed)?;
  let info = history.info()?;
  assert!(partial.refresh_completed(&info)?);
  assert!(partial.matches.is_empty());
  assert!(!observed.refresh_completed(&info)?);
  assert_eq!(observed.matches.len(), 1);
  let mut unrelated = info.clone();
  unrelated.project = uuid::Uuid::new_v4();
  assert!(observed.refresh_completed(&unrelated).is_err());
  assert_eq!(observed.matches.len(), 1);
  assert_eq!(
    run(&client, json!({"op":"deliveries","sequence":"cut"})),
    json!([])
  );
  assert_eq!(
    run(&client, json!({"op":"deliveries","sequence":"film"})),
    json!([output["delivery"]])
  );
  client.movie = None;

  let undone = work.undo(original.status.token, Actor::Agent)?;
  client.output = Some(tracked.clone());
  assert_eq!(run(&client, request.clone())["code"], "stale_working_copy");
  assert!(!tracked.exists());
  let saved = json!({"kind":"delivery","id":id});
  let diff = run(
    &client,
    json!({"op":"describe_changes","from":saved,
    "to":{"kind":"working","token":undone.status.token}}),
  );
  assert_eq!(diff["changes"].as_array().unwrap().len(), 2, "{diff}");
  fs::remove_file(&working)?;
  client.working = None;
  let snapshot = run(&client, json!({"op":"delivery","id":id}));
  assert_eq!(snapshot["project"], json!(original.project));
  assert_eq!(snapshot["from"], from);
  let second = root.join("after.png");
  client.output = Some(second.clone());
  let mut replay = still;
  replay["from"] = saved.clone();
  assert_eq!(run(&client, replay)["output"]["size"], size);
  assert_eq!(fs::read(first)?, fs::read(second)?);
  request["from"] = saved.clone();
  request["full"] = json!(false);
  client.output = Some(tracked.clone());
  fs::rename(&raster, root.join("away.png"))?;
  assert_eq!(run(&client, request.clone())["code"], "media_error");
  assert_eq!(history.info()?.deliveries.len(), 1);
  assert!(!tracked.exists());
  fs::rename(root.join("away.png"), raster)?;
  let rendered = run(&client, request);
  assert_eq!(rendered["delivery"]["kind"], "delivery", "{rendered}");
  assert_eq!(rendered["identity"]["sha256"], Value::Null);
  assert_eq!(history.info()?.deliveries.len(), 2);
  assert_eq!(history.head(&"main".parse().unwrap())?, base);
  assert!(history.deliveries(false)?.is_empty());
  client.output = None;
  let copy = root.join("from-movie.changes");
  client.working = Some(copy.clone());
  let checkout = run(&client, json!({"op":"checkout_delivery","id":id}));
  assert_eq!(checkout["base"], json!(base), "{checkout}");
  assert_eq!(
    review_store::WorkingCopy::open(&copy)?.state()?.project,
    original.project
  );
  client.working = None;
  let source = RenderSource {
    project_id: original.status.project,
    base,
    project: original.project,
  };
  let capture = history.prepare_delivery(
    &source,
    &Origin::Working {
      token: original.status.token,
    },
    &"film".parse().unwrap(),
  )?;
  let staged = history.stage_delivery(
    capture,
    Encoding {
      frames: 6,
      samples: 0,
      hardware_required: false,
      identity: review_media::file_identity(&tracked, false)?,
    },
  )?;
  assert_eq!(
    run(&client, json!({"op":"deliveries","pending":true})),
    json!([staged])
  );
  let changed = root.join("changed.mp4");
  let mut bytes = fs::read(&tracked)?;
  bytes[100] ^= 1;
  fs::write(&changed, bytes)?;
  client.movie = Some(changed);
  let recover = json!({"op":"recover_movie","id":staged.id});
  assert_eq!(run(&client, recover.clone())["code"], "invalid_request");
  assert_eq!(
    run(&client, json!({"op":"match_movie"}))["matches"],
    json!([])
  );
  client.movie = Some(tracked);
  let matches = run(&client, json!({"op":"match_movie"}));
  assert!(
    matches["matches"]
      .as_array()
      .unwrap()
      .iter()
      .any(|item| item["delivery"]["id"] == json!(staged.id)
        && item["complete"] == false
        && item["match"] == "sample")
  );
  assert_eq!(run(&client, recover.clone()), json!(staged));
  assert_eq!(run(&client, recover)["code"], "unknown_reference");
  assert!(history.deliveries(false)?.is_empty());
  assert_eq!(history.info()?.deliveries.len(), 3);
  assert_eq!(history.info()?.revisions.len(), 1);
  Ok(())
}
