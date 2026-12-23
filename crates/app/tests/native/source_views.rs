use super::*;
use review_core::Time;

#[path = "source_views/paired.rs"]
mod paired;
#[path = "source_views/uses.rs"]
mod uses;

fn path_ready(v: &Value) -> bool {
  let path = &v["motion_trails"]["b"];
  v["ready"] == true && path["pending"] == false && path["exact"]["at"] == v["at"]
}

#[test]
fn inspect_the_lens_inside_a_saved_range_and_return_to_the_parked_orbit() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_composition(&project)?;
  let out = capture_directory("filmed-views")?;
  let documents = || -> Result<_> {
    Ok((
      fs::read(project.join("first-light.review"))?,
      fs::read(project.join("take.changes"))?,
    ))
  };
  let before = documents()?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  let t = Time::millis;
  app.send(seek(3, 1))?;
  key("3")?;
  app.send(json!({"op":"orbit","yaw":19.,"pitch":-13.,"zoom":0.91}))?;
  let parked = app.ready()?;
  let whole = app.capture("outer")?;
  app.send(json!({"op":"inspect_input","id":"near-view","at":t(500)}))?;
  let clip = app.ready()?;
  assert_eq!(clip["mode"], "camera");
  assert_eq!(clip["sequence_mode"], "scene");
  assert_eq!(clip["view_modes"], json!(["camera", "canvas", "scene"]));
  assert_eq!(clip["input_timing"]["input"], json!(t(4250)));
  let output = app.capture("clip-output")?;
  let canvas = app.click_control("view-2")?;
  assert_eq!(canvas["mode"], "canvas");
  let gate = app.capture("clip-gate")?;
  ensure!(monitor_distance(&output, &gate) > 9.);
  app.click_control("view-3")?;
  app.send(json!({"op":"layer_details","scene":"crossing","layer":"cabin"}))?;
  key("p")?;
  let view = app.wait(path_ready)?;
  let path = &view["motion_trails"]["b"];
  assert_eq!(path["scope"]["id"], "near-view");
  assert_eq!(path["target"]["layer"], "cabin");
  let exact = &path["exact"];
  assert_eq!(exact["shot_at"], json!(t(750)));
  assert_eq!(exact["timing"]["input"], json!(t(4250)));
  assert!(exact["camera"].is_object() && exact["point"]["gate"].is_array());
  let from_agent=app.send(json!({"op":"motion_path","scope":path["scope"],"at":t(500),"samples":2,"target":path["target"]}))?;
  assert_eq!(from_agent["path"]["samples"][1], *exact);
  let scene = app.capture("clip-scene")?;
  ensure!(monitor_distance(&gate, &scene) > 9.);
  app.send(json!({"op":"orbit","yaw":-46.,"pitch":17.,"zoom":1.23}))?;
  key("f")?;
  let focused = app.wait(|v| path_ready(v) && v["frame_layer"] == true)?;
  app.capture("clip-focused")?;
  assert_eq!(
    focused["shown_filming"]["b"],
    json!({"shot":"detail","at":t(750)})
  );
  app.click_control("open-filming")?;
  let shot = app.ready()?;
  assert_eq!(shot["mode"], "camera");
  assert_eq!(shot["input_timing"], clip["input_timing"]);
  let similar = app.capture("shot-output")?;
  ensure!(
    monitor_distance(&output, &similar) < 1.5,
    "clip differs from the shot at its own time"
  );
  key("3")?;
  let inner = app.wait(path_ready)?;
  assert_eq!(
    inner["motion_trails"]["b"]["exact"]["camera"],
    exact["camera"]
  );
  assert_ne!(inner["observer"], focused["observer"]);
  app.send(json!({"op":"inspect_input","id":"crossing","at":t(4250)}))?;
  let room = app.ready()?;
  assert_eq!(room["mode"], "canvas");
  assert_eq!(room["view_modes"], json!(["canvas", "scene"]));
  assert!(app.send(json!({"op":"mode","mode":"camera"})).is_err());
  app.capture("room")?;
  key("3")?;
  app.send(json!({"op":"layer_details","scene":"crossing","layer":"cabin"}))?;
  let stage = app.wait(path_ready)?;
  assert_eq!(stage["observer"]["include_camera"], false);
  assert!(stage["motion_trails"]["b"]["exact"]["camera"].is_null());
  assert_eq!(
    stage["motion_trails"]["b"]["exact"]["point"]["world"],
    exact["point"]["world"]
  );
  app.capture("stage")?;
  key("g")?;
  key("escape")?;
  let original = app.wait(path_ready)?;
  assert_eq!(original["source"], "detail");
  assert_eq!(original["guides"], true);
  assert_eq!(original["at"], json!(t(750)));
  key("escape")?;
  let restored = app.wait(path_ready)?;
  for field in [
    "source",
    "at",
    "mode",
    "observer",
    "expanded_layer",
    "frame_layer",
  ] {
    assert_eq!(restored[field], focused[field], "{field}");
  }
  key("escape")?;
  let back = app.ready()?;
  for field in [
    "source",
    "at",
    "mode",
    "observer",
    "placement",
    "token",
    "expanded_layer",
    "frame_layer",
    "guides",
  ] {
    assert_eq!(back[field], parked[field], "{field}");
  }
  assert_eq!(back["motion_trails"]["enabled"], false);
  ensure!(monitor_distance(&whole, &app.capture("parked")?) < 0.1);
  ensure!(documents()? == before);
  app.quit()
}

#[test]
fn compare_trimmed_films_while_changing_view_and_previewing_a_suggested_crop() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_composition(&project)?;
  let out = capture_directory("view-compare")?;
  let app = Hidden::open(&dir, &project, 960, 680, &out)?;
  let t = Time::millis;
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  let read =
    |id: &str| -> Result<Value> { Ok(app.send(json!({"op":"object","id":id}))?["object"].clone()) };
  let reference = app.ready()?;
  app.send(json!({"op":"select_source","id":"near-view","at":t(500),"layer":"cabin"}))?;
  app.send(json!({"op":"compare","revision":reference["base"]}))?;
  key("3")?;
  key("p")?;
  let paired = |v: &Value| {
    path_ready(v) && v["sides"] == 2 && v["motion_trails"]["a"]["exact"]["at"] == v["at"]
  };
  let initial = app.wait(paired)?;
  assert_eq!(
    initial["motion_trails"]["a"]["exact"],
    initial["motion_trails"]["b"]["exact"]
  );
  let selected = |v: &Value| v["inspector_rows"]["links"]["selected-input"].is_array();
  app.wait(selected)?;
  let mut clip = read("near-view")?;
  clip["span"]["start"] = json!(t(500));
  clip["suggested_camera"] = read("summit")?["suggested_camera"].clone();
  let changed=app.send(json!({"op":"apply","token":reference["token"],"edits":[{"op":"replace","id":"near-view","object":clip}]}))?;
  let both = app.wait(|v| v["token"] == changed["token"] && paired(v))?;
  assert_eq!(
    both["shown_filming"],
    json!({"a":{"shot":"detail","at":t(750)},"b":{"shot":"detail","at":t(1000)}})
  );
  let traces = &both["motion_trails"];
  assert_eq!(traces["a"]["exact"]["shot_at"], json!(t(750)));
  assert_eq!(traces["b"]["exact"]["shot_at"], json!(t(1000)));
  assert_ne!(
    traces["a"]["exact"]["camera"],
    traces["b"]["exact"]["camera"]
  );
  assert_eq!(both["mode"], "scene");
  app.wait(selected)?;
  app.capture("unequal-trims")?;
  app.send(json!({"op":"compare","revision":null}))?;
  app.send(json!({"op":"clip_view","mode":"framed"}))?;
  let output = app.ready()?;
  assert_eq!(output["mode"], "camera");
  assert_eq!(output["clip_view"], "framed");
  assert_eq!(output["suggested_frame"]["source_at"], json!(t(1000)));
  app.capture("crop")?;
  let clear = app.click_control("clear-clip-view")?;
  assert_eq!(clear["clip_view"], "original");
  app.send(json!({"op":"clip_view","mode":"framed"}))?;
  key("b")?;
  assert_eq!(app.ready()?["sides"], 2);
  key("2")?;
  let inside = app.ready()?;
  assert_eq!(inside["sides"], 1);
  assert_eq!(inside["mode"], "canvas");
  app.capture("gate")?;
  let files = || -> Result<_> {
    Ok((
      fs::read(project.join("take.changes"))?,
      fs::read(project.join("first-light.review"))?,
    ))
  };
  let saved = files()?;
  app.send(json!({"op":"loop","enabled":true}))?;
  app.send(seek(0, 1))?;
  let started = app.send(json!({"op":"play"}))?;
  let mut count = started["presented"].as_u64().unwrap();
  for (k, mode) in [
    ("3", "scene"),
    ("1", "camera"),
    ("2", "canvas"),
    ("3", "scene"),
  ] {
    key(k)?;
    let active = app.wait(|v| {
      v["playing"] == true && v["presented"].as_u64().unwrap() > count + 2 && v["mode"] == mode
    })?;
    assert_eq!(active["clock_generation"], started["clock_generation"]);
    count = active["presented"].as_u64().unwrap();
  }
  app.send(json!({"op":"pause"}))?;
  let paused = app.wait(path_ready)?;
  assert_eq!(paused["sequence_at"], reference["sequence_at"]);
  app.capture("playing")?;
  ensure!(files()? == saved);
  app.quit()
}

#[test]
fn keep_an_earlier_recording_flat_beside_a_retimed_filming() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_composition(&project)?;
  let out = capture_directory("view-replaced")?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let t = Time::millis;
  let start = app.ready()?;
  let id = "summit";
  app.send(json!({"op":"select_source","id":id,"at":t(875)}))?;
  app.send(json!({"op":"compare","revision":start["base"]}))?;
  let original = app.capture("before")?;
  let edit=app.send(json!({"op":"apply","token":start["token"],"edits":[
    {"op":"replace","id":id,"object":{"kind":"clip","source":"wide","span":{"start":t(500),"duration":t(2500)}}},
    {"op":"set_time_map","id":"wide","time_map":[
      {"at":t(0),"input":t(0),"speed":0.5},{"at":t(1250),"input":t(2000),"speed":0.},
      {"at":t(1750),"input":t(2000),"speed":0.},{"at":t(3500),"input":t(3500)}
    ]}
  ]}))?;
  app.wait(|v| v["token"] == edit["token"] && v["ready"] == true)?;
  let files = || -> Result<_> {
    Ok((
      fs::read(project.join("take.changes"))?,
      fs::read(project.join("first-light.review"))?,
    ))
  };
  let saved = files()?;
  let taking = app.send(json!({"op":"picture","shot":"wide","at":t(1375)}))?;
  let expected_lens = json!({"a":[],"b":[taking["camera"]["zoom"]]});
  assert_eq!(app.ready()?["shown_zoom"], expected_lens);
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.send(json!({"op":"motion_trails","enabled":true}))?;
  let held = app.wait(path_ready)?;
  assert_eq!(held["source"], id);
  assert_eq!(held["at"], json!(t(875)));
  assert!(held["shown_filming"]["a"].is_null() && held["motion_trails"]["a"].is_null());
  assert_eq!(held["shown_filming"]["b"]["at"], json!(t(1375)));
  assert_eq!(held["shown_zoom"], expected_lens);
  assert_eq!(held["input_timing"]["holding"], true);
  assert_eq!(held["input_timing"]["input"], json!(t(2000)));
  let live = app.capture("comparison")?;
  // The speed lane and the path legend move both centered pictures.
  // Locate the top edge of the bright sky and compare at the same
  // image coordinates. No horizontal adjustment or scaling is allowed.
  let top = |image: &image::RgbImage| {
    // The camera lane can move the sky above the first old sample.
    // Look for a continuous bright band across the fixture, excluding
    // short highlights from the controls and the version labels.
    (0..image.height() / 2)
      .find(|&y| {
        (275..645)
          .step_by(10)
          .all(|x| image.get_pixel(x, y)[0] > 110)
      })
      .context("missing sky in A")
  };
  let (base, line) = (top(&original)?, top(&live)?);
  let distance = |x0| {
    let mut sum = 0.;
    let mut n = 0.;
    for y in (4..228).step_by(3) {
      for x in (x0..x0 + 370).step_by(3) {
        for c in 0..3 {
          sum +=
            f64::from(original.get_pixel(x, base + y)[c].abs_diff(live.get_pixel(x, line + y)[c]));
          n += 1.;
        }
      }
    }
    sum / n
  };
  let (a, b) = (distance(275), distance(708));
  ensure!(
    a < 4. && b > 10.,
    "unexpected differences in A {a} or B {b}"
  );
  // Hiding motion on B must not move or rescale the recording on A.
  app.send(json!({"op":"guides","visible":false}))?;
  let plain = app.capture("plain")?;
  assert_eq!(top(&plain)?, line);
  assert!(app.ready()?["inspector_rows"]["links"]["monitor-zoom-b"].is_array());
  for y in line + 3..line + 227 {
    for x in 275..645 {
      assert_eq!(
        live.get_pixel(x, y),
        plain.get_pixel(x, y),
        "reference shifted at {x}, {y}"
      );
    }
  }
  app.send(json!({"op":"guides","visible":true}))?;
  app.wait(path_ready)?;
  let prev = app.click_control("prev-key")?;
  assert_eq!(prev["at"], json!(t(750)));
  let next = app.click_control("next-key")?;
  assert_eq!(next["at"], json!(t(1250)));
  let read = app.wait(path_ready)?;
  assert_eq!(read["shown_filming"]["b"]["at"], json!(t(1750)));
  app.send(json!({"op":"guides","visible":false}))?;
  app.capture("no-guides")?;
  app.send(json!({"op":"guides","visible":true}))?;
  app.wait(path_ready)?;
  ensure!(files()? == saved);
  let undo = app.send(json!({"op":"undo","token":edit["token"]}))?;
  let back = app.wait(|v| v["token"] == undo["token"] && v["ready"] == true)?;
  assert_eq!(back["source"], id);
  assert_eq!(back["mode"], "camera");
  assert_eq!(back["observing"], false);
  assert!(back["shown_filming"]["b"].is_null());
  app.capture("restored")?;
  app.quit()
}

/// Two edited ranges can be adjacent in the cut and far apart on the
/// recording. Source navigation must keep that gap and the parked cut.
#[test]
fn step_between_retained_inputs_and_visit_the_right_placement() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let out = capture_directory("retained-input")?;
  let app = Hidden::open(&dir, &project, 1360, 804, &out)?;
  let start = app.ready()?;
  let t = Time::millis;
  let size = json!({"width":320,"height":180});
  let edits = json!([
    {"op":"create","id":"view","name":"Ridge trim","object":{"kind":"clip","source":"ridge",
      "span":{"start":t(125),"duration":t(2500)}}},
    {"op":"create","id":"early","name":"Approach","object":{"kind":"shot","source":"view",
      "size":size,"offset":t(175),"duration":t(600),
      "time_map":[{"at":t(0),"input":t(0)},{"at":t(600),"input":t(300)}]}},
    {"op":"create","id":"late","name":"Hold","object":{"kind":"shot","source":"view",
      "size":size,"offset":t(1225),"duration":t(700),
      "time_map":[{"at":t(0),"input":t(0)},{"at":t(300),"input":t(300)},{"at":t(700),"input":t(300)}]}},
    {"op":"create","id":"cut","name":"Teaser","object":{"kind":"sequence","size":size,
      "frame_duration":t(40),"shots":[{"id":"one","shot":"early"},{"id":"two","shot":"late"}]}}
  ]);
  let edit = app.send(json!({"op":"apply","token":start["token"],"edits":edits}))?;
  app.wait(|v| v["token"] == edit["token"])?;
  let snapshot = documents(&project)?;
  app.send(json!({"op":"select_sequence","id":"cut"}))?;
  app.send(seek(1, 5))?;
  app.send(json!({"op":"select_source","id":"view"}))?;
  let source = app.ready()?;
  assert_eq!(source["source_context"]["matches"], 0);
  assert!(source["source_context"]["target"].is_null());
  let list = app.send(json!({"op":"occurrences","id":"view"}))?;
  assert_eq!(
    list[0]["input_window"],
    json!({"start":t(175),"end":t(475),"includes_end":false})
  );
  assert_eq!(
    list[1]["input_window"],
    json!({"start":t(1225),"end":t(1525),"includes_end":true})
  );
  let hits = |n| app.send(json!({"op":"locate_source","id":"view","at":t(n)}));
  assert!(hits(475)?.as_array().unwrap().is_empty());
  assert!(hits(1100)?.as_array().unwrap().is_empty());
  assert_eq!(hits(1525)?[0]["placement"], "two");
  let click = |name: &str| app.click_control(name);
  assert_eq!(click("next-use-start")?["at"], json!(t(175)));
  let second = click("next-use-start")?;
  assert_eq!(second["at"], json!(t(1225)));
  assert_eq!(second["sequence_at"], source["sequence_at"]);
  assert_eq!(second["source"], "view");
  app.capture("separate")?;
  assert_eq!(click("previous-use-start")?["at"], json!(t(175)));
  click("jump-uses")?;
  let line = click("used-input-1")?;
  assert_eq!(line["source"], "view");
  assert_eq!(line["at"], second["at"]);
  assert_eq!(line["sequence_at"], source["sequence_at"]);
  let visit = click("occurrence-1")?;
  assert_eq!(visit["sequence"], "cut");
  assert_eq!(visit["placement"], "two");
  assert_eq!(visit["at"], json!(t(600)));
  let sample = |n| -> Result<Value> {
    app.send(json!({"op":"select_source","id":"view","at":t(n)}))?;
    app.ready()
  };
  let edge = sample(475)?;
  assert_eq!(edge["source_context"]["matches"], 0);
  let slowed = sample(325)?;
  let target = &slowed["source_context"]["target"];
  assert_eq!(target["timing"], "match");
  assert_eq!(target["at"], json!(t(300)));
  assert_eq!(target["placement"], "one");
  assert_eq!(click("matching-shot")?["at"], json!(t(300)));
  let held = sample(1525)?;
  assert_eq!(held["source_context"]["target"]["at"], json!(t(900)));
  assert_eq!(click("matching-shot")?["at"], json!(t(900)));
  app.send(seek(6, 5))?;
  let here = sample(1525)?;
  assert_eq!(here["source_context"]["target"]["timing"], "here");
  assert_eq!(click("matching-shot")?["at"], json!(t(1200)));
  app.send(json!({"op":"select_source","id":"ridge"}))?;
  app.ready()?;
  let raw = click("next-use-start")?;
  assert_eq!(raw["at"], json!(t(250)));
  assert_eq!(click("next-use-start")?["at"], json!(t(300)));
  assert_eq!(click("next-use-start")?["at"], json!(t(1350)));
  app.capture("overlap")?;
  app.send(json!({"op":"select_source","id":"bells"}))?;
  app.ready()?;
  app.capture("audio")?;
  app.send(json!({"op":"select_source","id":"cabin"}))?;
  app.wait(|v| v["ready"] == true && v["inspector_rows"]["links"]["next-use-start"].is_null())?;
  assert_eq!(documents(&project)?, snapshot);
  app.quit()
}

#[test]
fn an_open_seek_hint_retires_when_the_destination_changes() -> Result<()> {
  let (_tmp, project, app) = fixture("range-help", 1400, 803)?;
  let before = documents(&project)?;
  app.send(json!({"op":"select_source","id":"ridge"}))?;
  let first = app.ready()?;
  let target = "next-use-start";
  let from = &first["inspector_rows"]["links"][target];
  let x = from[0].as_f64().context("missing jump")?.round() as u32;
  let y = from[1].as_f64().context("missing jump")?.round() as u32;
  let band = |name: &str| -> Result<_> {
    let image = app.capture(name)?;
    // The time at the end of the tip extends beyond shorter help on a
    // disabled button. Exclude the pointer and changing monitor clock.
    Ok(image::imageops::crop_imm(&image, x + 173, y + 3, 102, 21).to_image())
  };
  let hover = || -> Result<()> {
    app.send(json!({"op":"pointer_test","phase":"hover","from":from}))?;
    thread::sleep(Duration::from_millis(700));
    Ok(())
  };
  let clean = band("before")?;
  hover()?;
  ensure!(band("hint")? != clean, "timed hint missing");
  // The pointer stays in place while a different client seeks.
  app.send(seek(1, 1))?;
  let after = app.ready()?;
  assert_eq!(&after["inspector_rows"]["links"][target], from);
  ensure!(band("retired")? == clean, "stale destination still visible");
  hover()?;
  ensure!(
    band("disabled")? == clean,
    "idle button retained a timestamp"
  );
  let beginning = app.click_control("previous-use-start")?;
  assert_eq!(beginning["at"], json!(Time::millis(250)));
  assert!(before == documents(&project)?);
  app.quit()
}

#[test]
fn a_changing_time_hint_does_not_drop_a_press_on_the_same_shot() -> Result<()> {
  let (_tmp, project, app) = fixture("hint-press", 1400, 803)?;
  let before = documents(&project)?;
  let locate = |v: &Value| v["inspector_rows"]["links"]["open-shot"].clone();
  app.send(seek(1, 1))?;
  let first = app.ready()?;
  let from = locate(&first);
  assert!(from.is_array());
  app.send(json!({"op":"pointer_test","phase":"down","from":from}))?;
  app.send(seek(1187, 1000))?;
  let moved = app.ready()?;
  assert_eq!(from, locate(&moved));
  assert_eq!(first["shot"], moved["shot"]);
  app.send(json!({"op":"pointer_test","phase":"up","from":from}))?;
  let source = app.ready()?;
  assert_eq!(source["source"], moved["shot"]);
  assert_eq!(source["at"], moved["at"]);
  assert_eq!(source["sequence_at"], moved["at"]);
  assert!(before == documents(&project)?);
  app.quit()
}

/// The monitor follows the selected source. A missing shot in one
/// revision is a navigable difference, including across a speed hold.
#[test]
fn compare_a_new_source_through_its_common_input_and_back() -> Result<()> {
  let (_tmp, project, app) = fixture("version-input", 1400, 803)?;
  let t = Time::millis;
  let before = app.ready()?;
  let size = json!({"width":320,"height":180});
  let edits = json!([
    {"op":"replace","id":"summit","object":{"kind":"clip","source":"ridge",
      "span":{"start":t(125),"duration":t(2750)}}},
    {"op":"create","id":"new-view","name":"Snow drift","object":{"kind":"shot","source":"summit",
      "size":size,"offset":t(125),"duration":t(1200),
      "time_map":[{"at":t(0),"input":t(0)},{"at":t(600),"input":t(300)},{"at":t(1200),"input":t(300)}]}},
    {"op":"create","id":"new-range","name":"Snow drift","object":{"kind":"clip","source":"new-view",
      "span":{"start":t(0),"duration":t(900)}}},
    {"op":"create","id":"chime","name":"Echo","object":{"kind":"clip","source":"bells",
      "span":{"start":t(1000),"duration":t(1200)}}}
  ]);
  let edit = app.send(json!({"op":"apply","token":before["token"],"edits":edits}))?;
  app.wait(|v| v["token"] == edit["token"])?;
  let snapshot = documents(&project)?;
  app.send(seek(4, 1))?;
  app.send(json!({"op":"compare_base"}))?;
  app.wait(|v| v["ready"] == true && v["sides"] == 2)?;
  app.send(json!({"op":"compare_by","mode":"timeline"}))?;
  let source = |id: &str, at| -> Result<Value> {
    app.send(json!({"op":"select_source","id":id,"at":t(at)}))?;
    app.ready()
  };
  let absent = source("new-view", 800)?;
  assert_eq!(absent["a_gap"], "no_source");
  assert!(absent["shown_shot_return"].is_null());
  assert!(absent["comparison_error"].is_null() && absent["error"].is_null());
  assert!(absent["shown_a_at"].is_null() && absent["a_at"].is_null());
  assert_eq!(absent["shown_b_at"], json!(t(800)));
  assert_eq!(
    absent["shown_compare_input"],
    json!({"id":"summit","at":t(425)})
  );
  app.send(json!({"op":"start_trace","capacity":4}))?;
  app.capture("absent")?;
  let trace = app.send(json!({"op":"finish_trace"}))?;
  assert_eq!(trace["loading_paints"], json!({"primary":0,"reference":0}));
  let compare = |id: &str, at| -> Result<()> {
    let v = app.click_control("compare-input")?;
    assert_eq!(v["source"], id);
    assert_eq!(v["at"], json!(t(at)));
    assert_eq!(v["shown_a_at"], v["at"]);
    assert_eq!(v["shown_b_at"], v["at"]);
    assert_eq!(v["sequence_at"], json!(t(4000)));
    assert!(v["comparison_error"].is_null() && v["a_gap"].is_null());
    assert!(v["shown_compare_input"].is_null());
    app.send(json!({"op":"source_back"}))?;
    app.ready()?;
    Ok(())
  };
  compare("summit", 425)?;
  let back = app.ready()?;
  assert_eq!(back["source"], "new-view");
  assert_eq!(back["at"], absent["at"]);
  app.send(seek(1, 5))?;
  assert_eq!(app.ready()?["shown_compare_input"]["at"], json!(t(225)));
  let tail = source("summit", 2600)?;
  assert_eq!(tail["a_gap"], "end");
  assert_eq!(tail["a_duration"], json!(t(2500)));
  assert!(tail["comparison_error"].is_null() && tail["shown_a_at"].is_null());
  app.capture("tail")?;
  compare("ridge", 2725)?;
  app.send(seek(5, 2))?;
  assert_eq!(app.ready()?["a_gap"], "end");
  app.send(seek(12, 5))?;
  let both = app.ready()?;
  assert!(both["a_gap"].is_null() && both["comparison_error"].is_null());
  assert_eq!(both["shown_a_at"], json!(t(2400)));
  let isolated = source("new-range", 300)?;
  assert_eq!(isolated["a_gap"], "no_source");
  assert!(isolated["shown_compare_input"].is_null());
  let sound = source("chime", 100)?;
  assert_eq!(sound["a_gap"], "no_source");
  assert!(sound["comparison_error"].is_null());
  app.capture("sound")?;
  compare("bells", 1100)?;
  app.send(json!({"op":"select_source","id":null}))?;
  let parked = app.ready()?;
  assert_eq!(parked["at"], json!(t(4000)));
  assert_eq!(parked["alignment"], "timeline");
  assert_eq!(documents(&project)?, snapshot);
  app.quit()
}
