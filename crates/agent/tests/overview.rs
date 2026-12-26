use anyhow::{Result, ensure};
use review_agent::Session;
use review_core::Time;
use serde_json::{Value, json};

#[test]
fn page_an_order_by_camera_across_two_versions_without_reading_media() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let path = dir.path().join("sample.review");
  let file = dir.path().join("take.changes");
  let session = Session {
    project: Some(path.clone()),
    working: Some(file.clone()),
    ..Default::default()
  };
  let read = |op: Value| -> Result<Value> {
    let response = session.respond(&serde_json::to_vec(&op)?);
    ensure!(response.ok, "{:?}", response.error);
    Ok(response.data.unwrap())
  };
  let head = read(json!({"op":"init"}))?;
  let first = read(json!({"op":"checkout","revision":head["branches"]["main"]}))?;
  let size = json!({"width":640,"height":360});
  let duration = Time::seconds(3);
  let applied = read(json!({"op":"apply","token":first["token"],"edits":[
    {"op":"create","id":"art","name":"Card","object":{"kind":"media","path":"missing.png","media":{"kind":"image","size":size}}},
    {"op":"create","id":"title","name":"Title","object":{"kind":"shot","size":size,"source":"art","duration":duration}},
    {"op":"create","id":"photo","name":"Photo","object":{"kind":"shot","size":size,"source":"art","duration":duration}},
    {"op":"create","id":"film","name":"Edit","object":{"kind":"sequence","size":size,"frame_duration":Time::millis(40),"shots":[
      {"id":"start","shot":"photo"},{"id":"mid","shot":"title"},{"id":"end","shot":"photo"}
    ]}}
  ]}))?;
  let saved =
    read(json!({"op":"publish","branch":"main","token":applied["token"],"message":"Place shots"}))?;
  read(json!({"op":"apply","token":saved["token"],"edits":[
    {"op":"set_camera","id":"photo","camera":{"projection":{"kind":"perspective","distance":720}}}
  ]}))?;
  let bytes = || -> Result<_> { Ok((std::fs::read(&path)?, std::fs::read(&file)?)) };
  let initial = bytes()?;
  let mut op = json!({"op":"describe_shots","sequence":"film","feature":"perspective","limit":1});
  let first = read(op.clone())?;
  assert_eq!(first["count"], 3);
  assert_eq!(
    first["counts"],
    json!({"scene_3d":0,"multiple_z":0,"perspective":2,"lens":0,"video":0,"frames":0,"artwork":3})
  );
  assert_eq!(first["total"], 2);
  assert_eq!(first["items"][0]["placement"], "start");
  assert_eq!(first["items"][0]["source"], "art");
  let summary = read(json!({"op":"picture_inputs","id":"photo"}))?;
  assert_eq!(first["items"][0]["setup"]["inputs"], summary["counts"]);
  assert_eq!(
    summary["items"],
    json!([{"id":"art","name":"Card","kind":"image"}])
  );
  assert_eq!(summary["from"], first["from"]);
  let art = read(
    json!({"op":"describe_shots","sequence":"film","feature":"artwork","revision":saved["base"]}),
  )?;
  assert_eq!(art["total"], 3);
  op["offset"] = first["next"].clone();
  let last = read(op.clone())?;
  assert_eq!(last["items"][0]["number"], 3);
  assert_eq!(last["items"][0]["placement"], "end");
  assert_eq!(last["items"][0]["setup"]["perspective"], true);
  assert!(last["next"].is_null());
  op["revision"] = saved["base"].clone();
  let earlier = read(op.clone())?;
  assert_eq!(earlier["total"], 0);
  assert_eq!(earlier["items"], json!([]));
  op["limit"] = json!(0);
  assert!(read(op).is_err());
  assert_eq!(initial, bytes()?);
  let status = read(json!({"op":"status"}))?;
  read(json!({"op":"apply","token":status["token"],"edits":[
    {"op":"replace","id":"art","object":{"kind":"media","path":"missing.mp4",
      "media":{"kind":"video","size":size,"duration":duration,"has_audio":false}}}
  ]}))?;
  let now = read(json!({"op":"describe_shots","sequence":"film","feature":"video"}))?;
  assert_eq!(now["total"], 3);
  assert_eq!(now["counts"]["artwork"], 0);
  assert_eq!(now["items"][2]["setup"]["inputs"]["video"], 1);
  let old = read(json!({"op":"picture_inputs","id":"photo","revision":saved["base"]}))?;
  assert_eq!(old["items"], summary["items"]);
  assert_eq!(old["counts"], summary["counts"]);
  Ok(())
}
