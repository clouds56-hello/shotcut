//! Exercise the actual menus, inspector, worker and a second local client.
//! Each input, socket, preview file and working file belongs to the fixture.
use super::*;

fn click(app: &Hidden, key: &str) -> Result<Value> {
  let view = app.wait(|v| v["inspector_rows"]["links"][key].is_array())?;
  app.send(json!({"op":"pointer_test","from":view["inspector_rows"]["links"][key]}))?;
  app.ready()
}

fn dismiss(app: &Hidden) -> Result<()> {
  app.send(json!({"op":"key_test","key":"escape"}))?;
  app.wait(|v| v["proxy"]["open"] == false)?;
  Ok(())
}

fn client(dir: &Path, project: &Path) -> review_agent::Session {
  review_agent::Session {
    project: Some(project.join("first-light.review")),
    working: Some(project.join("take.changes")),
    media_root: Some(project.to_owned()),
    locations: Some(dir.join("locations")),
    ..Default::default()
  }
}

#[test]
fn local_previews_follow_the_painted_frame_and_keep_the_selection_intact() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let dir = temp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("proxies")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let docs = || {
    ["first-light.review", "take.changes", "ridge.mp4"]
      .map(|name| fs::read(project.join(name)).unwrap())
  };
  let before = docs();
  let app = Hidden::open(&dir, &project, 1400, 850, &out)?;
  app.send(seek(1, 2))?;
  let prior = app.ready()?;
  let token = &prior["token"];
  assert_eq!(prior["proxy"]["bytes"], 0);
  assert_eq!(prior["b_inputs"]["originals"], 1);
  let full = app.capture("original")?;
  let menu = click(&app, "proxy-menu")?;
  assert_eq!(menu["proxy"]["target"], "opening");
  assert_eq!(menu["proxy"]["coverage"], "empty");
  app.capture("prepare")?;
  // The target remains the named selection if the playhead moves.
  app.send(seek(4, 1))?;
  assert_eq!(app.ready()?["proxy"]["target"], "opening");
  click(&app, "proxy-prepare")?;
  let done = app.wait(|v| v["proxy"]["busy"] == false && v["proxy"]["phase"] == "done")?;
  assert!(done["proxy"]["bytes"].as_u64() > Some(0));
  assert_eq!(done["proxy"]["pieces"], 1);
  assert_eq!(done["b_inputs"]["proxies"], 0);
  assert_eq!(done["at"], seek(4, 1)["at"]);
  let generation = done["proxy"]["generation"].clone();
  assert_eq!(done["proxy"]["coverage"], "full");
  app.capture("ready")?;
  dismiss(&app)?;
  app.send(seek(1, 2))?;
  let reduced = app.ready()?;
  assert_eq!(reduced["b_inputs"]["proxies"], 1);
  assert_eq!(reduced["b_inputs"]["originals"], 0);
  assert_eq!(reduced["at"], prior["at"]);
  let preview = app.capture("local")?;
  let difference = monitor_distance(&full, &preview);
  ensure!(
    difference > 0.0 && difference < 8.0,
    "unexpected difference {difference}"
  );
  click(&app, "proxy-menu")?;
  let original = click(&app, "proxy-bypass")?;
  assert_eq!(original["proxy"]["enabled"], false);
  assert_eq!(original["b_inputs"]["originals"], 1);
  assert_eq!(original["at"], prior["at"]);
  dismiss(&app)?;
  let again = app.capture("bypass")?;
  assert_eq!(monitor_distance(&full, &again), 0.);
  click(&app, "proxy-menu")?;
  click(&app, "proxy-auto")?;
  dismiss(&app)?;
  app.send(json!({"op":"compare","revision":prior["base"]}))?;
  let pair = app.ready()?;
  assert_eq!(pair["a_inputs"]["proxies"], 1);
  assert_eq!(pair["b_inputs"]["proxies"], 1);
  app.capture("pair")?;
  app.send(json!({"op":"compare","revision":null}))?;
  app.send(json!({"op":"select_source","id":"ridge","at":seek(1,2)["at"]}))?;
  let recording = app.ready()?;
  assert_eq!(recording["b_inputs"]["originals"], 1);
  assert_eq!(recording["proxy"]["selection"], Value::Null);
  app.send(json!({"op":"select_source","id":"summit","at":seek(1,2)["at"]}))?;
  let clip = app.ready()?;
  assert_eq!(clip["b_inputs"]["proxies"], 1);
  assert_eq!(clip["proxy"]["selection"], "summit");
  app.capture("clip")?;
  let timed = app.send(json!({"op":"step","forward":true}))?;
  let at = app.ready()?;
  assert_ne!(at["sample_at"], clip["sample_at"]);
  assert_eq!(timed["source"], "summit");
  let shared = app.send(json!({"op":"start_proxies","token":token,"ids":["summit"]}))?;
  assert_eq!(shared["proxy"]["busy"], true);
  let linked = app.wait(|v| {
    v["proxy"]["busy"] == false && v["proxy"]["generation"] != generation && v["ready"] == true
  })?;
  assert_eq!(linked["proxy"]["bytes"], reduced["proxy"]["bytes"]);
  assert_eq!(linked["sample_at"], at["sample_at"]);
  assert_eq!(linked["at"], at["at"]);
  click(&app, "proxy-menu")?;
  app.capture("shared")?;
  click(&app, "proxy-clear")?;
  let remains = app.wait(|v| {
    v["proxy"]["busy"] == false && v["proxy"]["generation"] != linked["proxy"]["generation"]
  })?;
  assert_eq!(remains["proxy"]["pieces"], 1);
  assert_eq!(remains["source"], "summit");
  click(&app, "proxy-clear-all")?;
  app.capture("confirm")?;
  click(&app, "proxy-remove-all")?;
  let cleared =
    app.wait(|v| v["proxy"]["busy"] == false && v["proxy"]["bytes"] == 0 && v["ready"] == true)?;
  assert_eq!(cleared["b_inputs"]["originals"], 1);
  assert_eq!(cleared["sample_at"], at["sample_at"]);
  assert_eq!(cleared["token"], *token);
  assert_eq!(cleared["source"], "summit");
  assert!(docs() == before);
  app.quit()
}

#[test]
fn another_client_can_prepare_damage_and_clear_during_review() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let dir = temp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("proxy-sync")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let docs =
    || ["first-light.review", "take.changes"].map(|name| fs::read(project.join(name)).unwrap());
  let before = docs();
  let app = Hidden::open(&dir, &project, 936, 654, &out)?;
  app.send(seek(1, 2))?;
  let old = app.ready()?;
  let token = &old["token"];
  let wrong = json!({"op":"start_proxies","token":token,"ids":["ridge"]});
  assert!(app.send(wrong).is_err());
  assert!(
    app
      .send(json!({"op":"prepare_proxies","token":token,"ids":["opening"]}))
      .is_err()
  );
  let start = app.send(json!({"op":"start_proxies","token":token,"ids":["opening"]}))?;
  let cancelled = app.send(json!({"op":"cancel_proxies","job":start["proxy"]["job"]}))?;
  assert_eq!(cancelled["proxy"]["phase"], "cancelling");
  app.wait(|v| v["proxy"]["phase"] == "cancelled" && v["proxy"]["bytes"] == 0)?;
  let session = client(&dir, &project);
  let selection = ["opening".parse().unwrap()];
  let result =
    session.prepare_proxies(serde_json::from_value(token.clone())?, &selection, |_| true)?;
  let current = app
    .wait(|v| v["proxy"]["generation"] == json!(result.local.generation) && v["ready"] == true)?;
  assert_eq!(current["b_inputs"]["proxies"], 1);
  assert_eq!(current["at"], old["at"]);
  assert_eq!(current["clock_generation"], old["clock_generation"]);
  assert!(
    app
      .send(json!({"op":"cancel_proxies","job":start["proxy"]["job"]}))
      .is_err()
  );
  app.capture("narrow")?;
  click(&app, "proxy-menu")?;
  app.capture("menu")?;
  dismiss(&app)?;
  let storage = dir.join("locations").join("Previews");
  let movie = fs::read_dir(fs::read_dir(storage)?.next().unwrap()?.path())?
    .map(|f| f.unwrap().path())
    .find(|p| p.extension().is_some_and(|s| s == "mp4"))
    .unwrap();
  fs::write(movie, b"damaged")?;
  app.send(seek(3, 4))?;
  let fallback = app.ready()?;
  assert_eq!(fallback["b_inputs"]["fallbacks"], 1);
  assert_eq!(fallback["b_inputs"]["originals"], 1);
  click(&app, "proxy-menu")?;
  app.wait(|v| v["proxy"]["bytes"] == 7 && v["proxy"]["coverage"] == "empty")?;
  app.capture("fallback")?;
  dismiss(&app)?;
  let repaired =
    session.prepare_proxies(serde_json::from_value(token.clone())?, &selection, |_| true)?;
  app.wait(|v| {
    v["proxy"]["generation"] == json!(repaired.local.generation)
      && v["b_inputs"]["proxies"] == 1
      && v["ready"] == true
  })?;
  let clock = app.send(json!({"op":"play"}))?;
  app.wait(|v| v["playing"] == true && v["presented"].as_u64() > clock["presented"].as_u64())?;
  app
    .send(json!({"op":"clear_proxies","generation":repaired.local.generation,"ids":["opening"]}))?;
  let resumed = app.wait(|v| {
    v["playing"] == true && v["proxy"]["bytes"] == 0 && v["b_inputs"]["originals"] == 1
  })?;
  assert_eq!(resumed["clock_generation"], clock["clock_generation"]);
  app.send(json!({"op":"pause"}))?;
  assert_eq!(app.ready()?["token"], *token);
  assert!(docs() == before);
  app.quit()
}
