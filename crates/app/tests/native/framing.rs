use super::*;

fn click(app: &Hidden, key: &str) -> Result<Value> {
  let view = app
    .wait(|v| v["inspector_rows"]["links"][key].is_array())
    .with_context(|| format!("missing {key}"))?;
  app.send(json!({"op":"pointer_test","from":view["inspector_rows"]["links"][key]}))?;
  app.ready()
}
fn key(app: &Hidden, key: &str) -> Result<Value> {
  app.send(json!({"op":"key_test","key":key}))?;
  app.ready()
}

#[test]
fn follow_a_proposal_then_film_a_copy_without_altering_the_source() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let out = capture_directory("framing")?;
  let docs = || -> Result<_> {
    Ok((
      fs::read(project.join("take.changes"))?,
      fs::read(project.join("first-light.review"))?,
    ))
  };
  let before = docs()?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let start = app.ready()?;
  let select = json!({"op":"select_source","id":"summit"});
  app.send(select.clone())?;
  let selected = app.ready()?;
  assert_eq!(selected["clip_view"], "original");
  assert_eq!(selected["suggested_frame"]["source"], "ridge");
  assert_eq!(
    selected["suggested_frame"]["source_at"],
    json!({"ticks":1,"scale":4})
  );
  let original = app.capture("original")?;
  let gate = click(&app, "clip-gate")?;
  assert_eq!(gate["clip_view"], "gate");
  assert_eq!(gate["at"], selected["at"]);
  let overlay = app.capture("gate")?;
  ensure!(monitor_distance(&original, &overlay) > 8.);
  let framed = click(&app, "clip-framed")?;
  assert_eq!(framed["clip_view"], "framed");
  let moved = app.capture("proposed")?;
  ensure!(monitor_distance(&original, &moved) > 16.);
  let pair = click(&app, "compare-framing")?;
  assert_eq!(pair["sides"], 2);
  assert_eq!(
    pair["reference"],
    json!({"kind":"clip_framing","clip":"summit"})
  );
  assert_eq!(pair["a_at"], pair["at"]);
  assert_eq!(pair["a_duration"], pair["duration"]);
  assert_eq!(pair["b_duration"], pair["duration"]);
  assert_ne!(pair["a_duration"], start["duration"]);
  app.capture("pair")?;
  let middle = click(&app, "framing-key-1")?;
  assert_eq!(middle["at"], json!({"ticks":19,"scale":20}));
  assert_eq!(middle["a_at"], middle["at"]);
  assert_eq!(middle["suggested_frame"]["camera"]["zoom"], 1.46);
  app.capture("middle")?;
  assert_eq!(key(&app, "2")?["clip_view"], "gate");
  app.capture("gate-pair")?;
  assert_eq!(key(&app, "1")?["sides"], 1);
  assert_eq!(key(&app, "3")?["clip_view"], "framed");
  assert_eq!(key(&app, "b")?["sides"], 2);
  app.send(json!({"op":"inspect_input","id":"ridge","at":{"ticks":6,"scale":5}}))?;
  let raw = app.ready()?;
  assert!(raw["reference"].is_null() && raw["clip_view"].is_null());
  app.send(json!({"op":"source_back"}))?;
  let restored = app.ready()?;
  assert_eq!(restored["source"], "summit");
  assert_eq!(restored["at"], middle["at"]);
  assert_eq!(restored["clip_view"], "framed");
  assert!(restored["reference"].is_null());
  app.send(json!({"op":"source_back"}))?;
  let back = app.ready()?;
  assert_eq!(back["at"], start["at"]);
  assert!(back["source"].is_null());
  ensure!(before == docs()?, "inspection wrote a document");

  app.send(select.clone())?;
  app.send(json!({"op":"play"}))?;
  let running = app.wait(|v| v["playing"] == true && v["at"] != selected["at"])?;
  app.send(json!({"op":"clip_view","mode":"gate"}))?;
  let viewing = app.wait(|v| v["clip_view"] == "gate" && v["ready"] == true)?;
  assert_eq!(running["clock_generation"], viewing["clock_generation"]);
  assert_eq!(viewing["playing"], true);
  app.send(json!({"op":"compare_framing"}))?;
  let active = app.wait(|v| v["sides"] == 2 && v["ready"] == true)?;
  assert_eq!(active["playing"], true);
  let edit = app.send(json!({"op":"apply","token":selected["token"],"edits":[
    {"op":"set_suggested_camera","id":"summit","suggestion":{"note":"Look beyond the right edge.",
      "keys":[{"at":{"ticks":0,"scale":1},"zoom":1.4,"center":[0.81,0.5],"roll":-6.}]}}
  ]}))?;
  let live = app.wait(|v| v["token"] == edit["token"] && v["ready"] == true)?;
  assert_eq!(active["clock_generation"], live["clock_generation"]);
  assert_eq!(live["playing"], true);
  assert_eq!(live["suggested_frame"]["outside"], true);
  assert_eq!(live["a_at"], live["at"]);
  assert_eq!(live["reference"], pair["reference"]);
  app.send(json!({"op":"pause"}))?;
  app.send(seek(0, 1))?;
  app.capture("edge")?;
  let remove=app.send(json!({"op":"apply","token":edit["token"],"edits":[{"op":"set_suggested_camera","id":"summit","suggestion":null}]}))?;
  let single = app.wait(|v| v["token"] == remove["token"] && v["ready"] == true)?;
  assert!(
    single["reference"].is_null()
      && single["suggested_frame"].is_null()
      && single["clip_view"].is_null()
  );
  assert_eq!(single["sides"], 1);
  ensure!(monitor_distance(&original, &app.capture("removed")?) < 0.5);
  let undo = app.send(json!({"op":"undo","token":remove["token"]}))?;
  app.wait(|v| v["token"] == undo["token"] && v["clip_view"] == "original")?;
  app.send(json!({"op":"clip_view","mode":"framed"}))?;
  app.send(json!({"op":"compare","revision":selected["base"]}))?;
  let revision = app.ready()?;
  assert_eq!(revision["sides"], 2);
  app.capture("revision")?;
  app.send(json!({"op":"compare","revision":null}))?;
  let again = app.send(json!({"op":"undo","token":undo["token"]}))?;
  app.wait(|v| v["token"] == again["token"] && v["clip_view"] == "framed")?;
  ensure!(monitor_distance(&moved, &app.capture("restored")?) < 0.5);
  app.send(json!({"op":"source_back"}))?;
  app.send(seek(0, 1))?;
  let clean = app.capture("film")?;
  let apply = app.send(json!({"op":"apply","token":again["token"],"edits":[
    {"op":"apply_suggested_camera","id":"opening","clip":"summit"},
    {"op":"set_suggested_camera","id":"summit","suggestion":null}
  ]}))?;
  app.wait(|v| v["token"] == apply["token"] && v["ready"] == true)?;
  let adopted = app.capture("copy")?;
  ensure!(monitor_distance(&clean, &adopted) > 13.);
  let undone = app.send(json!({"op":"undo","token":apply["token"]}))?;
  app.wait(|v| v["token"] == undone["token"] && v["ready"] == true)?;
  ensure!(monitor_distance(&clean, &app.capture("unchanged")?) < 0.5);
  assert!(docs()?.1 == before.1);
  app.quit()?;

  let small = Hidden::open(&dir, &project, 930, 630, &out)?;
  let current = docs()?;
  small.send(select)?;
  click(&small, "clip-gate")?;
  let comparing = click(&small, "compare-framing")?;
  assert_eq!(comparing["sides"], 2);
  small.capture("small")?;
  click(&small, "clip-view-original")?;
  small.capture("single")?;
  ensure!(docs()? == current);
  small.quit()
}
