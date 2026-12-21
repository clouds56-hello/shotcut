use anyhow::{Result, ensure};
use review_agent::Session;
use review_core::Time;
use serde_json::{Value, json};

#[test]
fn shortlist_work_and_search_the_published_take_independently() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let root = temp.path();
  let session = Session {
    project: Some(root.join("trial.review")),
    working: Some(root.join("cut.changes")),
    ..Default::default()
  };
  let run = |op: Value| -> Result<Value> {
    let r = session.respond(&serde_json::to_vec(&op)?);
    ensure!(r.ok, "{:?}", r.error);
    Ok(r.data.unwrap())
  };
  let head = run(json!({"op":"init"}))?;
  let start = run(json!({"op":"checkout","revision":head["branches"]["main"]}))?;
  let t = Time::seconds;
  let size = json!({"width":320,"height":180});
  let selection = |id: &str, at: u64, len: u64| json!({"op":"create","id":id,"name":"Approach","object":{"kind":"clip","source":"rush","span":{"start":t(at),"duration":t(len)}}});
  let add = run(json!({"op":"apply","token":start["token"],"edits":[
    {"op":"create","id":"rush","name":"Card","object":{"kind":"media","path":"hill.mp4","media":{"kind":"video","size":size,"duration":t(40)}}},
    selection("used",10,4),selection("first",4,5),selection("low",23,6),selection("blank",33,7),
    {"op":"set_clip_quality","id":"low","image_quality":0},
    {"op":"set_clip_quality","id":"used","image_quality":91},
    {"op":"set_clip_quality","id":"first","image_quality":88},
    {"op":"set_clip_notes","id":"first","description":"Finish line","moments":[{"at":t(1),"text":"Spray"}]},
    {"op":"set_suggested_camera","id":"first","suggestion":{"gate":size,"note":"Track","keys":[{"at":t(0),"center":[0.5,0.5],"zoom":1.5},{"at":t(5),"center":[0.5,0.5],"zoom":1.7}]}},
    {"op":"create","id":"turn","name":"Turn","object":{"kind":"shot","source":"used","size":size,"duration":t(4)}},
    {"op":"create","id":"film","name":"Day","object":{"kind":"sequence","size":size,"frame_duration":Time::millis(40),"shots":[{"id":"open","shot":"turn"},{"id":"close","shot":"turn"}]}}
  ]}))?;
  let saved =
    run(json!({"op":"publish","token":add["token"],"branch":"main","message":"Select a line"}))?;
  let snapshot = || -> Result<_> {
    Ok((
      std::fs::read(root.join("trial.review"))?,
      std::fs::read(root.join("cut.changes"))?,
    ))
  };
  let before = snapshot()?;
  let items = |v: &Value| {
    v["items"]
      .as_array()
      .unwrap()
      .iter()
      .map(|x| x["id"].as_str().unwrap().to_owned())
      .collect::<Vec<_>>()
  };
  let mut request = json!({"op":"find_sources","order":"quality","filter":{"scope":"clips","usage":"unused","content":"video","sequence":"film"},"limit":2});
  let a = run(request.clone())?;
  assert_eq!(a["total"], 3);
  assert_eq!(a["next"], 2);
  assert_eq!(items(&a), ["first", "low"]);
  assert_eq!(a["items"][0]["source_start"], json!(t(4)));
  assert_eq!(a["items"][0]["duration"], json!(t(5)));
  assert_eq!(a["items"][0]["suggested_camera"], true);
  assert_eq!(a["items"][1]["image_quality"], 0);
  request["offset"] = a["next"].clone();
  let b = run(request.clone())?;
  assert_eq!(items(&b), ["blank"]);
  assert!(b["items"][0]["image_quality"].is_null() && b["next"].is_null());
  request["offset"] = json!(usize::MAX);
  assert_eq!(items(&run(request)?).len(), 0);
  let used = run(json!({"op":"find_sources","filter":{"usage":"repeated"}}))?;
  assert_eq!(items(&used), ["rush", "used", "turn"]);
  let shots = run(
    json!({"op":"find_sources","filter":{"scope":"shots","source":"used"},"include_usage":true}),
  )?;
  assert_eq!(items(&shots), ["turn"]);
  assert_eq!(shots["items"][0]["scope"], "shots");
  assert_eq!(shots["items"][0]["kind"], "shot");
  assert_eq!(shots["items"][0]["duration"], json!(t(4)));
  assert_eq!(shots["items"][0]["uses"], 2);
  assert!(
    used["items"]
      .as_array()
      .unwrap()
      .iter()
      .all(|r| r["uses"] == 2)
  );
  let all = run(json!({"op":"find_sources","filter":{"source":"rush"},"order":"source_time"}))?;
  assert_eq!(items(&all), ["first", "used", "low", "blank"]);
  assert!(all["items"][0].get("uses").is_none());
  assert_eq!(
    items(&run(
      json!({"op":"find_sources","filter":{"scored":false}})
    )?),
    ["blank"]
  );
  assert_eq!(
    items(&run(
      json!({"op":"find_sources","filter":{"min_image_quality":0,"suggested_camera":false},"order":"duration"})
    )?),
    ["low", "used"]
  );
  for bad in [
    json!({"sequence":"turn"}),
    json!({"min_image_quality":101}),
    json!({"scored":false,"min_image_quality":0}),
    json!({"scope":"assets","scored":true}),
    json!({"scope":"scenes","min_image_quality":18}),
    json!({"scope":"shots","suggested_camera":false}),
    json!({"speling":0}),
  ] {
    assert!(run(json!({"op":"find_sources","filter":bad})).is_err());
  }
  assert!(run(json!({"op":"find_sources","limit":0})).is_err());
  for bad in [
    json!({"op":"set_clip_quality","id":"first"}),
    json!({"op":"set_clip_quality","id":"first","image_quality":101}),
    json!({"op":"set_clip_quality","id":"rush","image_quality":21}),
    json!({"op":"set_clip_notes","id":"first","description":"Bad","moments":[{"at":t(5),"text":"Past end"}]}),
  ] {
    assert!(run(json!({"op":"apply","token":saved["token"],"edits":[{"op":"set_clip_quality","id":"used","image_quality":8},bad]})).is_err());
  }
  ensure!(snapshot()? == before);
  let lowered = run(
    json!({"op":"apply","token":saved["token"],"edits":[{"op":"set_clip_quality","id":"first","image_quality":null}]}),
  )?;
  let q = json!({"op":"find_sources","query":"spray finish","include_usage":true});
  let cleared = run(q.clone())?;
  assert_eq!(items(&cleared), ["first"]);
  assert!(cleared["items"][0]["image_quality"].is_null());
  assert_eq!(cleared["items"][0]["at"], json!(t(1)));
  assert_eq!(cleared["items"][0]["uses"], 0);
  assert_eq!(cleared["items"][0]["suggested_camera"], true);
  let notes = json!([{"op":"set_clip_notes","id":"first","description":"Landing","moments":[]}]);
  assert!(run(json!({"op":"apply","token":saved["token"],"edits":notes})).is_err());
  let revised = run(json!({"op":"apply","token":lowered["token"],"edits":notes}))?;
  assert!(items(&run(q.clone())?).is_empty());
  let mut old = q.clone();
  old["revision"] = saved["base"].clone();
  assert_eq!(run(old)?["items"][0]["image_quality"], 88);
  let undo = run(json!({"op":"undo","token":revised["token"]}))?;
  assert_eq!(run(q.clone())?["items"], cleared["items"]);
  run(json!({"op":"undo","token":undo["token"]}))?;
  assert_eq!(run(q)?["items"][0]["image_quality"], 88);
  Ok(())
}
