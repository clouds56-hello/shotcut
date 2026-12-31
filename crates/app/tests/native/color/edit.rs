use super::*;
use review_core::{Grade, GradeProperty};
use review_store::WorkingCopy;

fn change(app: &Hidden, key: &str) -> Result<Value> {
  let before = app.view()?["token"].clone();
  let after = app.click_inspector(key)?;
  ensure!(
    after["token"] != before,
    "{key} did not change the working file"
  );
  Ok(after)
}

fn grade(work: &WorkingCopy, owner: &str, pass: &str) -> Result<Grade> {
  work
    .state()?
    .project
    .get(&owner.parse().unwrap())?
    .object
    .grade(&pass.parse().unwrap())
    .cloned()
    .context("named grade")
}

/// Paint and crop using GPUI's actual device pixels on each display.
fn picture(app: &Hidden, label: &str, reference: bool) -> Result<image::RgbImage> {
  let image = app.capture(label)?;
  monitor(&image, &app.view()?, label, reference)
}

fn monitor(
  image: &image::RgbImage,
  view: &Value,
  label: &str,
  reference: bool,
) -> Result<image::RgbImage> {
  let [x, y, w, h]: [u32; 4] =
    serde_json::from_value(view["monitor_bounds"][usize::from(reference)].clone())
      .with_context(|| format!("monitor did not paint on {label}"))?;
  ensure!(w >= 100 && h >= 110 && x + w <= image.width() && y + h <= image.height());
  Ok(image::imageops::crop_imm(image, x, y, w, h).to_image())
}

#[test]
fn preview_a_drag_in_one_pane_then_cancel_or_commit_the_final_position_once() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let dir = fixture_path(&temp)?;
  let project = dir.join("sample");
  review_demo::create_color(&project)?;
  let out = capture_directory("color-drag")?;
  let work = WorkingCopy::open(project.join("take.changes"))?;
  let initial = documents(&project)?;
  let original = grade(&work, "wide", "valley-air")?;
  let app = Hidden::open(&dir, &project, 1400, 880, &out)?;
  app.send(seek(5, 1))?;
  app.ready()?;
  app.send(json!({"op":"color_panel","open":true,"focus":{"owner":"wide","pass":"valley-air"}}))?;
  app.send(json!({"op":"compare_grade","owner":"wide","pass":"valley-air"}))?;
  let key = "grade-exposure-rail";
  app.ready()?;
  app.reveal_inspector(key)?;
  let a = picture(&app, "reference", true)?;
  let saved = app.capture("saved")?;
  let before = app.view()?;
  let b = monitor(&saved, &before, "saved", false)?;
  let [x, y]: [f32; 2] = serde_json::from_value(before["inspector_rows"]["links"][key].clone())?;
  let pointer =
    |phase: &str, dx: f32| app.send(json!({"op":"pointer_test","phase":phase,"from":[x+dx,y]}));
  // Wait for an actual paint of the delayed hint. A fixed delay alone
  // can return an unchanged frame before the hint has appeared.
  let [left, _, width, _]: [u32; 4] = serde_json::from_value(before["monitor_bounds"][0].clone())?;
  pointer("hover", 50.)?;
  let deadline = Instant::now() + Duration::from_secs(12);
  loop {
    thread::sleep(Duration::from_millis(250));
    let hint = app.readback("exposure-hint")?;
    ensure!(hint.dimensions() == saved.dimensions());
    ensure!(
      b == monitor(&hint, &before, "exposure-hint", false)?,
      "Hover help covered the live comparison"
    );
    // Ignore small hover changes, such as a highlighted slider handle.
    let changed = hint
      .enumerate_pixels()
      .filter(|(x, y, pixel)| *x >= left + width && *pixel != saved.get_pixel(*x, *y))
      .count();
    if changed >= 1000 {
      ensure!(
        a == monitor(&hint, &before, "exposure-hint", true)?,
        "Hover help changed the reference"
      );
      break;
    }
    ensure!(Instant::now() < deadline, "Exposure hint never appeared");
  }
  assert_eq!(
    app.view()?["inspector_rows"]["links"][key],
    before["inspector_rows"]["links"][key]
  );
  let hold = || -> Result<()> {
    pointer("down", 0.)?;
    for dx in [-45., 30., -10., 48.] {
      pointer("move", dx)?;
    }
    let draft = app.ready()?;
    assert_eq!(draft["color_adjustment"]["control"], "Exposure");
    ensure!(draft["color_adjustment"]["value"].as_f64().unwrap() > 0.6);
    assert_eq!(draft["token"], before["token"]);
    assert!(documents(&project)? == initial);
    Ok(())
  };
  hold()?;
  ensure!(
    a == picture(&app, "reference-held", true)?,
    "A changed during a B drag"
  );
  ensure!(monitor_patch_delta(&b, &picture(&app, "held", false)?, 0.5) > 5.);
  app.send(json!({"op":"key_test","key":"escape"}))?;
  pointer("up", 50.)?;
  ensure!(b == picture(&app, "cancelled", false)?);
  assert_eq!(app.view()?["sides"], 2);
  hold()?;
  pointer("hover", 50.)?;
  ensure!(b == picture(&app, "lost-button", false)?);
  hold()?;
  app.send(seek(11, 2))?;
  pointer("up", 48.)?;
  assert!(app.ready()?["color_adjustment"].is_null());
  assert!(documents(&project)? == initial);
  app.send(seek(5, 1))?;
  app.ready()?;
  hold()?;
  // Windows may supply the last coordinate only on release.
  pointer("up", -50.)?;
  let committed = app.ready()?;
  assert!(committed["color_adjustment"].is_null());
  assert_ne!(committed["token"], before["token"]);
  assert_eq!(
    committed["generation"].as_u64(),
    before["generation"].as_u64().map(|g| g + 1)
  );
  ensure!(grade(&work, "wide", "valley-air")?.exposure < -0.6);
  ensure!(a == picture(&app, "reference-applied", true)?);
  ensure!(monitor_patch_delta(&b, &picture(&app, "applied", false)?, 0.5) > 3.);
  app.send(json!({"op":"compare","revision":null}))?;
  app.ready()?;
  app.send(json!({"op":"key_test","key":"cmd-z"}))?;
  app.ready()?;
  assert_eq!(grade(&work, "wide", "valley-air")?, original);
  // An agent can commit while the local editor has only a provisional
  // image. Its write wins even if the mouse is released much later.
  app.send(json!({"op":"color_panel","open":true,"focus":{"owner":"wide","pass":"valley-air"}}))?;
  app.ready()?;
  app.reveal_inspector(key)?;
  let held = app.view()?;
  let [x, y]: [f32; 2] = serde_json::from_value(held["inspector_rows"]["links"][key].clone())?;
  app.send(json!({"op":"pointer_test","phase":"down","from":[x+50.,y]}))?;
  let proposed = app.ready()?;
  assert_eq!(proposed["color_adjustment"]["control"], "Exposure");
  let remote = app.send(json!({"op":"apply","token":held["token"],"edits":[
    {"op":"set_grade_value","id":"wide","pass":"valley-air","property":"grain","value":0.48}
  ]}))?;
  app.wait(|v| v["token"] == remote["token"] && v["color_adjustment"].is_null())?;
  app.send(json!({"op":"pointer_test","phase":"up","from":[x+69.,y]}))?;
  assert_eq!(app.ready()?["token"], remote["token"]);
  let mut expected = original;
  expected.grain = 0.48;
  assert_eq!(grade(&work, "wide", "valley-air")?, expected);
  let saved = picture(&app, "agent-grade", false)?;
  app.send(seek(11, 2))?;
  app.ready()?;
  app.send(seek(5, 1))?;
  ensure!(saved == picture(&app, "agent-grade-fresh", false)?);
  app.quit()
}

#[test]
fn edit_one_shared_look_on_the_shot_clock_compare_and_reopen() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let dir = fixture_path(&temp)?;
  let project = dir.join("sample");
  review_demo::create_color(&project)?;
  let out = capture_directory("color-edit")?;
  let work = WorkingCopy::open(project.join("take.changes"))?;
  let initial = documents(&project)?;
  let app = Hidden::open(&dir, &project, 1280, 800, &out)?;
  app.send(seek(5, 1))?;
  let before = app.ready()?;
  // Only the camera picture is bypassed. The timeline thumbnails continue
  // to show the edited cut and the inspector shows the preview override.
  let original = picture(&app, "original", false)?;
  app.click_control("color-panel")?;
  let palette = app.click_control("add-shot")?;
  assert_eq!(palette["token"], before["token"]);
  app.capture("palette")?;
  assert!(documents(&project)? == initial);
  let added = change(&app, "look-mono")?;
  assert_eq!(added["shot"], "wide");
  assert_eq!(added["expanded_grade"], json!(["wide", "mono"]));
  assert_eq!(grade(&work, "wide", "mono")?.saturation, 0.);
  assert!(grade(&work, "wide", "valley-air")?.lut.is_some());
  let mono = picture(&app, "mono", false)?;
  ensure!(monitor_patch_delta(&original, &mono, 0.5) > 1.);
  let inspect = documents(&project)?;
  let off = app.click_inspector("bypass-wide-mono")?;
  assert_eq!(off["token"], added["token"]);
  ensure!(
    original == picture(&app, "off", false)?,
    "bypass changed the camera picture"
  );
  app.click_inspector("bypass-wide-mono")?;
  let pair = app.click_inspector("compare-wide-mono")?;
  assert_eq!(pair["sides"], 2);
  app.capture("pair")?;
  assert!(documents(&project)? == inspect);
  app.click_inspector("compare-wide-mono")?;
  app.click_inspector("grade-filters")?;
  app.capture("filters")?;
  change(&app, "grade-vignette-plus")?;
  assert_eq!(grade(&work, "wide", "mono")?.vignette, 0.05);
  change(&app, "grade-grain-rail")?;
  let fx = grade(&work, "wide", "mono")?;
  assert!((0.45..=0.55).contains(&fx.grain));
  change(&app, "grade-mix-key")?;
  let grade_at = grade(&work, "wide", "mono")?;
  let first = grade_at.mix_keys().unwrap()[0];
  let slot = app.view()?["grade_uses"]
    .as_array()
    .unwrap()
    .iter()
    .find(|g| g["pass"] == "mono")
    .unwrap()["at"]
    .clone();
  assert_eq!(json!(first.at), slot);
  app.send(seek(11, 2))?;
  app.ready()?;
  let corrected = change(&app, "grade-mix-minus")?;
  let saved = grade(&work, "wide", "mono")?;
  assert_eq!(saved.curves[0].property, GradeProperty::Amount);
  let keys = saved.mix_keys().unwrap();
  assert_eq!(keys.len(), 2);
  assert_eq!(keys[0], first);
  assert_eq!(keys[1].value, 0.95);
  let stale = json!({"op":"apply","token":before["token"],"edits":[
    {"op":"set_grade_value","id":"wide","pass":"mono","property":"grain","value":0.9}
  ]});
  assert!(app.send(stale).is_err());
  app.send(json!({"op":"key_test","key":"cmd-z"}))?;
  let undone = app.ready()?;
  assert_ne!(undone["token"], corrected["token"]);
  assert_eq!(grade(&work, "wide", "mono")?, grade_at);
  app.send(json!({"op":"key_test","key":"cmd-shift-z"}))?;
  app.ready()?;
  assert_eq!(grade(&work, "wide", "mono")?, saved);
  let corrected = picture(&app, "after-redo", false)?;
  let last = documents(&project)?;
  assert!(last[0] == initial[0] && last[1] != initial[1]);
  app.quit()?;
  let small = Hidden::open(&dir, &project, 990, 670, &out)?;
  small.send(seek(11, 2))?;
  small.ready()?;
  small.send(json!({"op":"color_panel","open":true,"focus":{"owner":"wide","pass":"mono"}}))?;
  let view = small.ready()?;
  assert_eq!(view["expanded_grade"], json!(["wide", "mono"]));
  small.capture("small-tone")?;
  small.click_control("grade-adjust")?;
  small.click_control("grade-list")?;
  small.click_control("grade-adjust")?;
  let page = small.click_control("grade-filters")?;
  assert_eq!(page["grade_page"], "filters");
  small.capture("small-filters")?;
  small.wait(|v| v["inspector_rows"]["links"]["grade-sharpen-plus"].is_array())?;
  // The pass identity stays in the fixed header even at the last rail.
  small.reveal_inspector("grade-grain-plus")?;
  small.click_control("grade-list")?;
  small.wait(|v| v["inspector_rows"]["links"]["expand-wide-mono"].is_array())?;
  assert!(last == documents(&project)?);
  small.quit()?;
  let reopened = Hidden::open(&dir, &project, 1280, 800, &out)?;
  reopened.send(seek(11, 2))?;
  ensure!(
    corrected == picture(&reopened, "reopened", false)?,
    "reopening changed the camera picture"
  );
  assert!(last == documents(&project)?);
  reopened.quit()
}

#[test]
fn order_a_sequence_filter_around_an_overlay_and_attach_a_lut() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let dir = fixture_path(&temp)?;
  let project = dir.join("sample");
  review_demo::create_color(&project)?;
  let out = capture_directory("color-order")?;
  let work = WorkingCopy::open(project.join("take.changes"))?;
  let app = Hidden::open(&dir, &project, 1340, 900, &out)?;
  app.send(seek(1, 1))?;
  app.ready()?;
  app.click_control("color-panel")?;
  app.click_control("add-sequence")?;
  change(&app, "look-warm")?;
  let index = || -> Result<usize> {
    work
      .state()?
      .project
      .sequence(&"film".parse().unwrap())?
      .post
      .iter()
      .position(|p| p.grade().is_some_and(|(id, _)| id.as_str() == "warm"))
      .context("expected a sequence filter")
  };
  let later = index()?;
  change(&app, "grade-earlier")?;
  assert_eq!(index()?, later - 1);
  change(&app, "grade-later")?;
  assert_eq!(index()?, later);
  app.click_inspector("grade-lut")?;
  change(&app, "lut-sunrise")?;
  change(&app, "lut-Linear")?;
  change(&app, "grade-strength-minus")?;
  let look = grade(&work, "film", "warm")?;
  assert_eq!(look.lut.as_ref().unwrap().amount, 0.95);
  assert_eq!(
    look.lut.as_ref().unwrap().space,
    review_core::TableSpace::Linear
  );
  app.capture("lut")?;
  change(&app, "grade-remove")?;
  assert!(grade(&work, "film", "warm").is_err());
  change(&app, "history-undo")?;
  assert_eq!(grade(&work, "film", "warm")?, look);
  app.quit()
}
