use anyhow::{Result, ensure};
use review_agent::Session;
use serde_json::{Value, json};
use std::fs;

fn run(session: &Session, op: Value) -> Result<Value> {
  let reply = session.respond(&serde_json::to_vec(&op)?);
  ensure!(reply.ok, "{op} failed: {:?}", reply.error);
  Ok(reply.data.unwrap())
}

fn reject(session: &Session, op: Value, code: &str) -> Result<()> {
  let reply = session.respond(&serde_json::to_vec(&op)?);
  ensure!(
    !reply.ok && reply.error.as_ref().is_some_and(|e| e["code"] == code),
    "{op} returned {reply:?}"
  );
  Ok(())
}

#[test]
fn inspect_and_render_the_combined_picture_before_advancing_a_working_file() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let root = dir.path().canonicalize()?;
  let working = root.join("take.changes");
  let project = root.join("film.review");
  let mut a = Session {
    project: Some(project.clone()),
    working: Some(working.clone()),
    media_root: Some(root.clone()),
    ..Default::default()
  };
  let b = Session {
    working: Some(root.join("agent.changes")),
    ..a.clone()
  };
  let log = run(&a, json!({"op":"init"}))?;
  let start = run(
    &a,
    json!({"op":"checkout","revision":log["branches"]["main"]}),
  )?;
  let size = json!({"width":240,"height":120});
  let d = json!({"ticks":2,"scale":1});
  let at = json!({"ticks":1,"scale":2});
  image::RgbImage::from_fn(240, 120, |x, y| image::Rgb([x as u8, 100, (y * 2) as u8]))
    .save(root.join("ride.png"))?;
  let first = run(
    &a,
    json!({"op":"apply","token":start["token"],"edits":[
      {"op":"create","id":"plate","name":"Artwork","object":{"kind":"media","path":"ride.png","media":{"kind":"image","size":size}}},
      {"op":"create","id":"take","name":"Lift","object":{"kind":"shot","source":"plate","size":size,"duration":d}},
      {"op":"create","id":"film","name":"Snow","object":{"kind":"sequence","size":size,"frame_duration":{"ticks":1,"scale":24},"shots":[{"id":"a","shot":"take"},{"id":"b","shot":"take"}]}}
    ]}),
  )?;
  let original = run(
    &a,
    json!({"op":"publish","token":first["token"],"branch":"main","message":"Assembly"}),
  )?;
  let other = run(&b, json!({"op":"checkout","revision":original["base"]}))?;
  let local = run(
    &a,
    json!({"op":"apply","token":original["token"],"edits":[
      {"op":"set_camera","id":"take","camera":{"zoom":1.9}},
      {"op":"set_post","id":"take","post":[{"kind":"saturation","amount":0.1}]}
    ]}),
  )?;
  let edited = run(
    &b,
    json!({"op":"apply","token":other["token"],"edits":[
      {"op":"set_camera","id":"take","camera":{"zoom":1.3}},
      {"op":"rename","id":"plate","name":"Main plate"},
      {"op":"set_post","id":"film","post":[{"kind":"exposure","stops":-0.5}]}
    ]}),
  )?;
  let head = run(
    &b,
    json!({"op":"publish","branch":"main","token":edited["token"],"message":"Zoom in"}),
  )?;
  let bytes = || [&project, &working].map(|path| fs::read(path).unwrap());
  let initial = bytes();
  let old = json!({"kind":"base","token":local["token"]});
  let work = json!({"kind":"working","token":local["token"]});
  let detached = Session {
    project: None,
    ..a.clone()
  };
  let focus = json!({"object":"take","part":"camera"});
  let diff = run(
    &detached,
    json!({"op":"describe_changes","from":old,"to":work,"focus":focus,"sequence":"film"}),
  )?;
  assert_eq!(diff["changes"].as_array().unwrap().len(), 2);
  assert_eq!(diff["uses"]["after"][1]["placement"], "b");
  assert_eq!(diff["sequence"], "film");
  assert_eq!(diff["shots"].as_array().unwrap().len(), 2);
  assert_eq!(diff["shots"][1]["placement"], "b");
  assert_eq!(diff["shots"][1]["components"], json!([0, 1]));
  assert_eq!(diff["shots"][1]["before"]["number"], 2);
  assert_eq!(
    diff["shots"][1]["after"]["at"],
    json!({"ticks":3,"scale":1})
  );
  assert_eq!(initial, bytes());
  let target = json!({"token":local["token"],"branch":"main","head":head["base"]});
  let report = run(
    &a,
    json!({"op":"plan_rebase","target":target,"focus":focus}),
  )?;
  assert_eq!(report["ready"], false);
  assert_eq!(report["unresolved"], 1);
  assert!(report["uses"]["combined"].is_null());
  assert_eq!(report["changes"].as_array().unwrap().len(), 4);
  let conflict = report["changes"]
    .as_array()
    .unwrap()
    .iter()
    .find(|v| v["source"] == "conflict")
    .unwrap();
  assert_eq!(conflict["at"], focus);
  let choices = json!([{"at":conflict["at"],"take":"working"}]);
  reject(
    &a,
    json!({"op":"rebase","target":target}),
    "unresolved_conflicts",
  )?;
  reject(
    &a,
    json!({"op":"plan_rebase","target":target,"resolutions":[{"at":{"object":"take","part":"name"},"take":"working"}]}),
    "invalid_edit",
  )?;
  let preview = run(
    &a,
    json!({"op":"plan_rebase","target":target,"resolutions":choices,"focus":focus}),
  )?;
  assert_eq!(preview["ready"], true);
  assert_eq!(preview["uses"]["combined"][1]["placement"], "b");
  let combined = json!({"kind":"rebase","target":target,"resolutions":choices});
  let pair = run(
    &a,
    json!({"op":"describe_changes","from":work,"to":combined}),
  )?;
  assert_eq!(pair["changes"].as_array().unwrap().len(), 2);
  let render = |s: &mut Session, from: &Value, label: &str| -> Result<_> {
    let path = root.join(format!("{label}.png"));
    s.output = Some(path.clone());
    run(
      s,
      json!({"op":"render_frame","from":from,"sequence":"film","at":at}),
    )?;
    Ok(image::open(path)?.to_rgb8())
  };
  let expected = render(&mut a, &combined, "combined")?;
  let live = render(&mut a, &work, "live")?;
  let remote = render(
    &mut a,
    &json!({"kind":"revision","revision":head["base"]}),
    "head",
  )?;
  assert!(live != expected && remote != expected);
  assert_eq!(initial, bytes());
  a.output = Some(root.join("screening.mp4"));
  let movie = run(&a, json!({"op":"export","from":combined,"sequence":"film"}))?;
  assert_eq!(movie["delivery"]["kind"], "rebase");
  assert_eq!(movie["base"], head["base"]);
  assert_eq!(bytes()[1], initial[1]);
  let recorded = bytes();
  let take = json!({"kind":"delivery","id":movie["delivery"]["id"]});
  let accepted = run(
    &a,
    json!({"op":"rebase","target":target,"resolutions":choices}),
  )?;
  assert_eq!(accepted["base"], head["base"]);
  assert_eq!(accepted["dirty"], true);
  let current = json!({"kind":"working","token":accepted["token"]});
  assert_eq!(render(&mut a, &current, "accepted")?, expected);
  assert_eq!(recorded[0], bytes()[0]);
  let log = run(&a, json!({"op":"events","after":local["generation"]}))?;
  assert_eq!(log[0]["action"], "rebase");
  assert_eq!(log[0]["actor"], "agent");
  reject(
    &a,
    json!({"op":"rebase","target":target,"resolutions":choices}),
    "stale_working_copy",
  )?;
  let back = run(&detached, json!({"op":"undo","token":accepted["token"]}))?;
  assert_eq!(back["base"], original["base"]);
  assert_eq!(
    render(
      &mut a,
      &json!({"kind":"working","token":back["token"]}),
      "back"
    )?,
    live
  );
  a.working = None;
  assert_eq!(render(&mut a, &take, "screening")?, expected);
  let snapshot = run(&a, json!({"op":"delivery","id":movie["delivery"]["id"]}))?;
  assert_eq!(snapshot["from"], combined);
  let color = run(
    &a,
    json!({"op":"measure_color","from":take,"sequence":"film","at":at}),
  )?;
  assert_eq!(color["from"], take);
  let audio = run(
    &a,
    json!({"op":"measure_audio","from":take,"sequence":"film"}),
  )?;
  assert_eq!(audio["from"], take);
  assert_eq!(recorded[0], bytes()[0]);
  Ok(())
}

#[test]
fn a_new_dependency_on_a_removed_input_blocks_the_update_without_a_partial_write() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let root = dir.path();
  let p = root.join("film.review");
  let w = root.join("cut.changes");
  let a = Session {
    project: Some(p.clone()),
    working: Some(w.clone()),
    ..Default::default()
  };
  let b = Session {
    working: Some(root.join("other.changes")),
    ..a.clone()
  };
  let info = run(&a, json!({"op":"init"}))?;
  let start = run(
    &a,
    json!({"op":"checkout","revision":info["branches"]["main"]}),
  )?;
  let size = json!({"width":100,"height":70});
  let created = run(
    &a,
    json!({"op":"apply","token":start["token"],"edits":[
      {"op":"create","id":"image","name":"Artwork","object":{"kind":"media","path":"plate.png","media":{"kind":"image","size":size}}}
    ]}),
  )?;
  let base = run(
    &a,
    json!({"op":"publish","branch":"main","token":created["token"],"message":"Artwork"}),
  )?;
  let alt = run(&b, json!({"op":"checkout","revision":base["base"]}))?;
  let local = run(
    &a,
    json!({"op":"apply","token":base["token"],"edits":[
      {"op":"create","id":"take","name":"New shot","object":{"kind":"shot","source":"image","size":size,"duration":{"ticks":1,"scale":1}}}
    ]}),
  )?;
  let removed = run(
    &b,
    json!({"op":"apply","token":alt["token"],"edits":[{"op":"remove","id":"image"}]}),
  )?;
  let head = run(
    &b,
    json!({"op":"publish","token":removed["token"],"branch":"main","message":"Replace artwork"}),
  )?;
  let before = [&p, &w].map(|path| fs::read(path).unwrap());
  let target = json!({"branch":"main","token":local["token"],"head":head["base"]});
  let proposal = run(&a, json!({"op":"plan_rebase","target":target}))?;
  assert_eq!(proposal["ready"], false);
  assert_eq!(proposal["unresolved"], 0);
  assert!(proposal["problem"].as_str().unwrap().contains("image"));
  reject(
    &a,
    json!({"op":"rebase","target":target}),
    "incompatible_changes",
  )?;
  assert_eq!(before, [&p, &w].map(|path| fs::read(path).unwrap()));
  Ok(())
}

#[test]
fn share_a_shot_comment_without_publishing_and_replay_the_unpublished_picture() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let root = dir.path().canonicalize()?;
  let file = root.join("take.changes");
  let mut a = Session {
    project: Some(root.join("main.review")),
    working: Some(file.clone()),
    media_root: Some(root.clone()),
    ..Default::default()
  };
  let mut b = Session {
    working: Some(root.join("alternative.changes")),
    ..a.clone()
  };
  let init = run(&a, json!({"op":"init"}))?;
  let old = run(
    &a,
    json!({"op":"checkout","revision":init["branches"]["main"]}),
  )?;
  let size = json!({"width":320,"height":180});
  let frame = json!({"ticks":1,"scale":24});
  let at = json!({"ticks":31,"scale":24});
  let d = json!({"ticks":2,"scale":1});
  let edit = run(
    &a,
    json!({"op":"apply","token":old["token"],"edits":[
      {"op":"create","id":"sun","name":"A caption","object":{"kind":"title","font_size":44,"text":"East","size":size}},
      {"op":"create","id":"opening","name":"On the path","object":{"kind":"shot","source":"sun","duration":d,"size":size}},
      {"op":"create","id":"day","name":"Early","object":{"kind":"sequence","size":size,"frame_duration":frame,
        "shots":[{"id":"first","shot":"opening"},{"id":"last","shot":"opening"}]}}
    ]}),
  )?;
  let base = run(
    &a,
    json!({"op":"publish","token":edit["token"],"branch":"main","message":"First two shots"}),
  )?;
  let other = run(&b, json!({"op":"checkout","revision":base["base"]}))?;
  let changed = run(
    &a,
    json!({"op":"apply","token":base["token"],"edits":[
      {"op":"set_text","id":"sun","text":"West"}
    ]}),
  )?;
  let from = json!({"kind":"working","token":changed["token"]});
  let target = json!({"sequence":"day","at":at,"placement":"first"});
  let draw = |session: &mut Session, name: &str, from: &Value| -> Result<image::RgbaImage> {
    let path = root.join(format!("{name}.png"));
    session.output = Some(path.clone());
    run(
      session,
      json!({"op":"render_frame","sequence":"day","at":at,"from":from}),
    )?;
    Ok(image::open(path)?.into_rgba8())
  };
  let image = draw(&mut a, "before", &from)?;
  let a_file = fs::read(&file)?;
  let check = run(&a, json!({"op":"review_point","from":from,"target":target}))?;
  assert_eq!(check["shot"], "opening");
  assert_eq!(check["local"], at);
  reject(
    &a,
    json!({"op":"comment","from":{"kind":"working","token":base["token"]},"target":target,"text":"Old version"}),
    "stale_working_copy",
  )?;
  let first = run(
    &a,
    json!({"op":"comment","from":from,"target":target,"text":"Check the direction."}),
  )?;
  assert_eq!(first["point"], check);
  assert_eq!(first["author"], "agent");
  assert_eq!(first["changed"], 1);
  assert_eq!(fs::read(&file)?, a_file);
  let id = &first["id"];
  let saved = json!({"kind":"thread","id":id});
  let inbox = run(
    &b,
    json!({"op":"threads","sequence":"day","resolved":false}),
  )?;
  assert_eq!(inbox["threads"], json!([first]));
  let reply = run(
    &b,
    json!({"op":"reply","id":id,"version":1,"text":"Moved the opening."}),
  )?;
  assert_eq!(reply["version"], 2);
  reject(
    &a,
    json!({"op":"resolve_thread","id":id,"version":1}),
    "stale_thread",
  )?;
  assert_eq!(
    run(&a, json!({"op":"resolve_thread","id":id,"version":2}))?["resolved"],
    true
  );
  let reopened = run(&b, json!({"op":"reopen_thread","id":id,"version":3}))?;
  assert_eq!(reopened["resolved"], false);
  assert_eq!(
    run(&a, json!({"op":"thread","id":id}))?["messages"][2]["kind"],
    "resolve"
  );
  let shuffled = run(
    &b,
    json!({"op":"apply","token":other["token"],"edits":[
      {"op":"replace","id":"day","object":{"kind":"sequence","size":size,"frame_duration":frame,"shots":[
        {"id":"last","shot":"opening"},{"id":"first","shot":"opening"}]}}
    ]}),
  )?;
  let live = json!({"kind":"working","token":shuffled["token"]});
  let b_file = fs::read(root.join("alternative.changes"))?;
  assert_eq!(
    run(&b, json!({"op":"locate_thread","id":id,"from":live}))?["at"],
    json!({"ticks":79,"scale":24})
  );
  assert_eq!(fs::read(&file)?, a_file);
  fs::remove_file(&file)?;
  let current = draw(&mut b, "published", &live)?;
  assert!(current != image);
  let copy = draw(&mut b, "saved", &saved)?;
  assert!(copy == image);
  let changes = run(&b, json!({"op":"describe_changes","from":saved,"to":live}))?;
  assert!(changes.to_string().contains("sun"));
  assert_eq!(fs::read(root.join("alternative.changes"))?, b_file);
  assert_eq!(
    run(&b, json!({"op":"history"}))?["branches"]["main"],
    base["base"]
  );
  Ok(())
}
