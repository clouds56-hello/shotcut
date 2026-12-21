//! Check the production workspace reader with a disposable handoff.
//! The hidden process has no authority over the installed application.
use super::*;

#[test]
fn relaunch_opens_the_same_two_panes_without_creating_an_edit() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("handoff")?;
  let project = dir.join("production");
  review_demo::create(&project)?;
  let history = review_store::History::open(project.join("first-light.review"))?;
  let work = review_store::WorkingCopy::open(project.join("take.changes"))?;
  let original = work.status()?;
  let revision = history.info()?.checkpoints[&"assembly".parse::<review_core::Id>().unwrap()];
  let state = work.apply(
    original.token,
    review_store::Actor::Agent,
    &[review_core::Edit::Rename {
      id: "film".parse().unwrap(),
      name: "Review cut".into(),
    }],
  )?;
  let token = state.status.token;
  let workspace = project.join("private.workspace");
  let at = json!({"ticks":5,"scale":1});
  let zoom = json!({"scale":"double","center":[0.25,0.625]});
  let saved = json!({
    "working":"take.changes","project":"first-light.review","media_root":".",
    "selection":{
      "working_id":original.id,"sequence":"film","placement":"valley",
      "local":{"ticks":5,"scale":2},"sequence_at":at,"source":null,"source_at":at,
      "scope":"clips","mode":"camera","observer":[29.0,8.0,1.3],"hide_guides":true,
      "viewport":[2.0,0.25],"panels":[true,true,true],"muted":false,"looping":false
    },
    "resume":{
      "token":token,"sequence":"film","sequence_at":at,
      "visibility":{"hidden":[],"unlit":[],"bypassed":[],"solo":null},
      "clip_view":"original","table_space":"srgb","alignment":"timeline",
      "reference":{"kind":"revision","revision":revision},"prior":null,"choices":[],
      "presentation":{"panel":"history","audition":"a","zoom":zoom,"proxies":false,
        "scopes":false,"warnings":false,"sound":null,"solo":null}
    }
  });
  fs::write(&workspace, serde_json::to_vec_pretty(&saved)?)?;
  let files = || {
    ["take.changes", "first-light.review", "private.workspace"]
      .map(|f| fs::read(project.join(f)).unwrap())
  };
  let before = files();
  let mut command = Command::new(env!("CARGO_BIN_EXE_clip-review-v2"));
  command.arg("--workspace").arg(&workspace);
  let app = Hidden::launch(command, &dir, 1400, 850, &out)?;
  let v = app.ready()?;
  assert_eq!(v["working_id"], json!(original.id));
  assert_eq!(v["token"], json!(token));
  assert_eq!(v["dirty"], true);
  assert_eq!(v["update_supported"], false);
  assert_eq!(v["placement"], "valley");
  assert_eq!(v["at"], at);
  assert_eq!(v["shown_at"], at);
  assert_eq!(v["shown_a_at"], at);
  assert_eq!(v["alignment"], "timeline");
  assert_eq!(v["scope"], "clips");
  assert_eq!(v["sides"], 2);
  assert_eq!(v["compare"], json!(revision));
  assert_eq!(v["history_panel"], true);
  assert_eq!(v["audition"], "a");
  assert_eq!(v["guides"], false);
  assert_eq!(v["zoom"], 2.0);
  assert_eq!(v["timeline_start"], 0.25);
  assert_eq!(v["monitor_zoom"], zoom);
  assert_eq!(v["proxy"]["enabled"], false);
  app.capture("reopened")?;
  let denied = call(
    &app.socket,
    &serde_json::to_vec(&json!({
      "op":"handoff_update","process_id":v["process_id"],"build":v["build"],
      "replacement":"fedcba654321","token":token
    }))?,
  )?;
  assert!(!denied.ok);
  assert_eq!(
    app.send(json!({"op":"focus"}))?["process_id"],
    v["process_id"]
  );
  app.send(json!({"op":"play"}))?;
  app.wait(|v| v["playing"] == true && v["at"] != at)?;
  let paused = app.send(json!({"op":"pause"}))?;
  assert_eq!(paused["sides"], 2);
  app.send(json!({"op":"compare","revision":null}))?;
  let single = app.ready()?;
  assert_eq!(single["sides"], 1);
  assert_eq!(single["token"], json!(token));
  app.capture("returned")?;
  app.quit()?;
  assert_eq!(before, files());
  Ok(())
}
