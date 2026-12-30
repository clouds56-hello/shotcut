//! Exercise the actual menus, inspector, worker and a second local client.
//! Each input, socket, preview file and working file belongs to the fixture.
use super::*;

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
  let dir = fixture_path(&temp)?;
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
  let menu = app.click_control("proxy-menu")?;
  assert_eq!(menu["proxy"]["target"], "opening");
  assert_eq!(menu["proxy"]["coverage"], "empty");
  app.capture("prepare")?;
  // The target remains the named selection if the playhead moves.
  app.send(seek(4, 1))?;
  assert_eq!(app.ready()?["proxy"]["target"], "opening");
  app.click_control("proxy-prepare")?;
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
  app.click_control("proxy-menu")?;
  let original = app.click_control("proxy-bypass")?;
  assert_eq!(original["proxy"]["enabled"], false);
  assert_eq!(original["b_inputs"]["originals"], 1);
  assert_eq!(original["at"], prior["at"]);
  dismiss(&app)?;
  let again = app.capture("bypass")?;
  assert_eq!(monitor_distance(&full, &again), 0.);
  app.click_control("proxy-menu")?;
  app.click_control("proxy-auto")?;
  dismiss(&app)?;
  app.send(json!({"op":"compare","revision":prior["base"]}))?;
  let pair = app.ready()?;
  assert_eq!(pair["a_inputs"]["proxies"], 1);
  assert_eq!(pair["b_inputs"]["proxies"], 1);
  app.capture("pair")?;
  app.send(json!({"op":"compare","revision":null}))?;
  app.send(json!({"op":"compare_shot_original"}))?;
  let original_pair = app.ready()?;
  assert_eq!(original_pair["a_inputs"]["originals"], 1);
  assert_eq!(original_pair["a_inputs"]["proxies"], 0);
  assert_eq!(original_pair["b_inputs"]["proxies"], 1);
  assert_eq!(original_pair["shown_original"]["source"], "ridge");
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
  app.click_control("proxy-menu")?;
  app.capture("shared")?;
  app.click_control("proxy-clear")?;
  let remains = app.wait(|v| {
    v["proxy"]["busy"] == false && v["proxy"]["generation"] != linked["proxy"]["generation"]
  })?;
  assert_eq!(remains["proxy"]["pieces"], 1);
  assert_eq!(remains["source"], "summit");
  app.click_control("proxy-clear-all")?;
  app.capture("confirm")?;
  app.click_control("proxy-remove-all")?;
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
  let dir = fixture_path(&temp)?;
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
  app.click_control("proxy-menu")?;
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
  app.click_control("proxy-menu")?;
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

#[test]
fn an_interrupted_process_leaves_only_its_own_unpublished_pictures_to_reclaim() -> Result<()> {
  #[cfg(unix)]
  use std::{
    fs::File,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
  };
  let tmp = tempfile::tempdir()?;
  let dir = fixture_path(&tmp)?;
  let out = capture_directory("proxy-recovery")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let docs =
    || ["first-light.review", "take.changes"].map(|name| fs::read(project.join(name)).unwrap());
  let before = docs();
  let app = Hidden::open(&dir, &project, 934, 654, &out)?;
  let base = app.ready()?;
  let home = dir
    .join("locations")
    .join("Previews")
    .join(base["project_id"].as_str().unwrap());
  #[cfg(unix)]
  let lock = {
    fs::DirBuilder::new()
      .recursive(true)
      .mode(0o700)
      .create(&home)?;
    File::options()
      .mode(0o600)
      .write(true)
      .create_new(true)
      .open(home.join("index.lock"))?
  };
  #[cfg(windows)]
  let lock = {
    let previews = home.parent().unwrap();
    for path in [previews.parent().unwrap(), previews, &home] {
      review_agent::windows::create_private_dir(path)?;
    }
    review_agent::windows::lock_file(&home.join("index.lock"))?
  };
  lock.lock()?;
  // Block just the last step so even a fast machine exits after
  // encoding but before publishing. Nothing other than this fixture
  // is connected to the disposable process.
  app.send(json!({"op":"start_proxies","token":base["token"],"ids":["opening"]}))?;
  app.wait(|v| {
    let progress = &v["proxy"]["progress"];
    progress["frames"].as_u64() > Some(0)
      && progress["at"] == progress["window"]["end"]
      && fs::read_dir(&home)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .flat_map(|e| fs::read_dir(e.path()).into_iter().flatten().flatten())
        .any(|f| {
          f.path().extension().is_some_and(|s| s == "mp4")
            && f.metadata().is_ok_and(|m| m.len() > 0)
        })
  })?;
  assert_eq!(app.send(json!({"op":"proxies"}))?["interrupted"], json!([]));
  drop(app);
  drop(lock);
  let app = Hidden::open(&dir, &project, 938, 654, &out)?;
  app.click_control("proxy-menu")?;
  let view = app.wait(|v| v["proxy"]["interrupted"][0]["movies"] == 1)?;
  assert_eq!(view["proxy"]["pieces"], 0);
  assert!(view["proxy"]["interrupted"][0]["bytes"].as_u64() > Some(0));
  assert_eq!(
    view["proxy"]["interrupted_bytes"],
    view["proxy"]["interrupted"][0]["bytes"]
  );
  assert_eq!(view["proxy"]["generation"], base["proxy"]["generation"]);
  app.capture("interrupted")?;
  // A different process can prepare this same original while the
  // interrupted job awaits a decision. Only its indexed copy is shared.
  let published = client(&dir, &project).prepare_proxies(
    serde_json::from_value(base["token"].clone())?,
    &["opening".parse().unwrap(), "summit".parse().unwrap()],
    |_| true,
  )?;
  let combined = app.wait(|v| {
    v["proxy"]["generation"] == json!(published.local.generation)
      && v["ready"] == true
      && v["b_inputs"]["proxies"] == 1
  })?;
  assert_eq!(combined["proxy"]["bytes"], published.local.bytes);
  assert_eq!(combined["proxy"]["selections"], 2);
  assert_eq!(
    combined["proxy"]["interrupted"],
    view["proxy"]["interrupted"]
  );
  app.capture("both")?;
  app.click_control("proxy-storage")?;
  app.capture("shared")?;
  app.click_control("proxy-storage-back")?;
  app.click_control("proxy-recover")?;
  let cleaned =
    app.wait(|v| v["proxy"]["phase"] == "done" && v["proxy"]["interrupted"] == json!([]))?;
  assert_eq!(cleaned["proxy"]["interrupted_bytes"], 0);
  assert_eq!(cleaned["token"], base["token"]);
  assert_eq!(cleaned["at"], base["at"]);
  assert_eq!(cleaned["b_inputs"]["proxies"], 1);
  assert_eq!(cleaned["proxy"]["bytes"], published.local.bytes);
  assert_eq!(
    cleaned["proxy"]["generation"],
    combined["proxy"]["generation"]
  );
  assert_eq!(cleaned["presented"], combined["presented"]);
  assert_eq!(docs(), before);
  assert_eq!(fs::read_dir(home)?.count(), 3);
  app.capture("clean")?;
  app.quit()
}

#[test]
fn stored_clips_are_scrollable_and_can_be_cleared_from_an_unrelated_view() -> Result<()> {
  use review_core::{Edit, Id};
  use review_store::{Actor, WorkingCopy};
  let tmp = tempfile::tempdir()?;
  let dir = fixture_path(&tmp)?;
  let out = capture_directory("proxy-storage")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let work = WorkingCopy::open(project.join("take.changes"))?;
  let state = work.state()?;
  let source = state
    .project
    .get(&"summit".parse().unwrap())?
    .object
    .clone();
  let ids = (0..12)
    .map(|i| format!("angle-{i:02}").parse::<Id>().unwrap())
    .collect::<Vec<_>>();
  let copies = ids
    .iter()
    .enumerate()
    .map(|(i, id)| Edit::Create {
      id: id.clone(),
      name: format!("Sunrise over the valley · View {:02}", i + 1),
      object: source.clone(),
    })
    .collect::<Vec<_>>();
  let changed = work.apply(state.status.token, Actor::Agent, &copies)?;
  let session = client(&dir, &project);
  let prepared = session.prepare_proxies(changed.status.token, &ids, |_| true)?;
  let bytes = prepared.local.bytes;
  assert!(bytes > 0);
  assert_eq!(prepared.local.pieces.len(), 1);
  for u in prepared.local.selections.values() {
    assert_eq!(u.exclusive_bytes, 0);
    assert_eq!(u.shared_bytes, bytes);
    assert_eq!(u.pieces, 1);
  }
  let last = work.apply(
    changed.status.token,
    Actor::Agent,
    &[Edit::Remove { id: ids[0].clone() }],
  )?;
  let files = || {
    ["first-light.review", "take.changes", "ridge.mp4"].map(|f| fs::read(project.join(f)).unwrap())
  };
  let before = files();
  let app = Hidden::open(&dir, &project, 880, 568, &out)?;
  app.send(json!({"op":"select_source","id":"ridge","at":seek(1,2)["at"]}))?;
  let original = app.ready()?;
  let untouched = |v: &Value| {
    assert_eq!(v["source"], "ridge");
    assert_eq!(v["at"], original["at"]);
    assert_eq!(v["sequence_at"], original["sequence_at"]);
    if v["proxy"]["pieces"] == 1 {
      assert_eq!(
        v["presented"], original["presented"],
        "Changing ownership must not restart the decoder"
      );
    }
    assert_eq!(v["token"], json!(last.status.token));
    assert_eq!(v["b_inputs"]["originals"], 1);
  };
  app.click_control("proxy-menu")?;
  let opened = app.click_control("proxy-storage")?;
  untouched(&opened);
  assert_eq!(opened["proxy"]["browsing"], true);
  assert_eq!(opened["proxy"]["selections"], 12);
  app.capture("removed")?;
  app.click_control("proxy-drop-angle-00")?;
  let left = app.wait(|v| v["proxy"]["selections"] == 11 && v["proxy"]["busy"] == false)?;
  untouched(&left);
  assert_eq!(left["proxy"]["bytes"], bytes);
  assert_eq!(
    left["proxy"]["message"],
    "Selection removed · Shared video kept"
  );
  let first = app.wait(|v| v["inspector_rows"]["links"]["proxy-drop-angle-01"].is_array())?;
  let at = &first["inspector_rows"]["links"]["proxy-drop-angle-01"];
  app.send(json!({"op":"scroll_test","at":at,"delta":-1200.0}))?;
  app.wait(|v| v["inspector_rows"]["links"]["proxy-drop-angle-11"].is_array())?;
  app.capture("scrolled")?;
  app.click_control("proxy-drop-angle-11")?;
  let after = app.wait(|v| v["proxy"]["selections"] == 10 && v["proxy"]["busy"] == false)?;
  untouched(&after);
  let keep = &ids[1];
  let current = session.proxy_store(last.status.project);
  let cleared = current.clear(
    serde_json::from_value(after["proxy"]["generation"].clone())?,
    &ids[2..11],
  )?;
  assert_eq!(cleared.shared_kept, 1);
  assert_eq!(cleared.removed_bytes, 0);
  let cleared = cleared.local;
  assert_eq!(cleared.selections.len(), 1);
  assert_eq!(cleared.selections[keep].exclusive_bytes, bytes);
  assert_eq!(cleared.selections[keep].shared_bytes, 0);
  let only = app.wait(|v| v["proxy"]["selections"] == 1)?;
  untouched(&only);
  app.capture("exclusive")?;
  app.click_control("proxy-drop-angle-01")?;
  let empty = app.wait(|v| v["proxy"]["bytes"] == 0 && v["proxy"]["busy"] == false)?;
  untouched(&empty);
  assert!(
    empty["proxy"]["message"]
      .as_str()
      .unwrap()
      .starts_with("Released ")
  );
  app.capture("empty")?;
  app.click_control("proxy-storage-back")?;
  dismiss(&app)?;
  assert!(files() == before);
  app.quit()
}
