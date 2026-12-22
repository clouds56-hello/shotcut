use super::*;

pub(super) fn overlap(token: &Value) -> Value {
  json!({"op":"apply","token":token,"edits":[
    {"op":"set_audio","id":"film","audio":[
      {"id":"music","source":"bells","span":{"start":{"ticks":0,"scale":1},"duration":{"ticks":15,"scale":2}},"gain":0.87}
    ]},
    {"op":"set_transition","id":"film","placement":"valley","transition":{
      "from":"dawn","duration":{"ticks":1,"scale":1},"easing":"smooth"
    }},
    {"op":"set_transition","id":"film","placement":"passengers","transition":{
      "from":"valley","duration":{"ticks":1,"scale":2},"blend":{"kind":"wipe","direction":"right","feather":0.055}
    }}
  ]})
}

fn difference(a: &image::RgbImage, b: &image::RgbImage) -> f64 {
  let mut sum = 0.;
  let mut n = 0;
  for y in (150..525).step_by(4) {
    for x in (310..1050).step_by(4) {
      for channel in 0..3 {
        sum += f64::from(a.get_pixel(x, y)[channel].abs_diff(b.get_pixel(x, y)[channel]));
        n += 1;
      }
    }
  }
  sum / f64::from(n)
}

#[test]
fn inspect_both_halves_of_a_moving_overlap_without_retiming_the_view() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let out = capture_directory("transitions")?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  let click = |x: u32, y: u32| app.send(json!({"op":"pointer_test","from":[x,y]}));
  app.send(seek(3, 1))?;
  let old = app.ready()?;
  let before = app.capture("cut")?;
  let edited = app.send(overlap(&old["token"]))?;
  app.wait(|v| v["token"] == edited["token"])?;
  app.wait(|v| v["transition"]["samples_ready"] == true)?;
  let active = app.ready()?;
  assert_eq!(active["at"], json!({"ticks":2,"scale":1}));
  assert_eq!(active["duration"], json!({"ticks":15,"scale":2}));
  assert_eq!(active["local"], old["local"]);
  assert_eq!(active["transition"]["progress"], 0.5);
  assert_eq!(active["transition"]["from"], "dawn");
  assert_eq!(active["transition"]["inspecting"], "valley");
  let at = app.send(json!({"op":"frame","sequence":"film","at":active["at"]}))?;
  assert_eq!(
    at["transition"]["picture"]["at"],
    active["transition"]["outgoing_at"]
  );
  assert_eq!(at["picture"]["at"], active["transition"]["incoming_at"]);
  assert_eq!(at["audio"][0]["input"]["at"], active["at"]);
  let docs = || -> Result<_> {
    Ok((
      fs::read(project.join("take.changes"))?,
      fs::read(project.join("first-light.review"))?,
    ))
  };
  let snapshot = docs()?;
  let composed = app.capture("dissolve")?;
  ensure!(
    difference(&before, &composed) > 1.,
    "blend is identical to the incoming side"
  );
  click(1220, 171)?;
  let previous = app.ready()?;
  assert_eq!(previous["transition"]["inspecting"], "dawn");
  assert_eq!(previous["at"], active["at"]);
  ensure!(
    difference(&composed, &app.capture("outgoing")?) < 0.5,
    "inspector changed final output"
  );
  app.send(json!({"op":"inspector_panel","open":false}))?;
  let after = app.click_control("timeline-incoming")?;
  assert_eq!(after["transition"]["inspecting"], "valley");
  assert_eq!(after["at"], active["at"]);
  app.capture("header-only")?;
  let again = app.click_control("timeline-outgoing")?;
  assert_eq!(again["transition"]["inspecting"], "dawn");
  assert_eq!(again["at"], active["at"]);
  assert_eq!(again["clock_generation"], after["clock_generation"]);
  app.send(json!({"op":"inspector_panel","open":true}))?;
  key("2")?;
  let gate = app.capture("outgoing-gate")?;
  click(1220, 218)?;
  assert_eq!(app.view()?["transition"]["inspecting"], "valley");
  let second = app.capture("incoming-gate")?;
  ensure!(difference(&gate, &second) > 1.);
  key("3")?;
  app.capture("incoming-scene")?;
  key("1")?;
  key("b")?;
  let compare = app.ready()?;
  ensure!(compare["sides"] == 2 && compare["comparison_error"].is_null());
  app.capture("history")?;
  key("b")?;
  app.send(seek(59, 24))?;
  ensure!(app.ready()?["transition"].is_object());
  key("right")?;
  let end = app.ready()?;
  assert!(end["transition"].is_null());
  assert_eq!(end["at"], json!({"ticks":5,"scale":2}));
  app.send(seek(19, 4))?;
  let wipe = app.ready()?;
  assert_eq!(wipe["transition"]["progress"], 0.5);
  assert_eq!(wipe["transition"]["blend"]["kind"], "wipe");
  app.capture("wipe")?;
  for mode in ["camera", "canvas", "scene"] {
    app.send(seek(17, 12))?;
    app.send(json!({"op":"mode","mode":mode}))?;
    app.send(json!({"op":"play"}))?;
    let playing = app
      .wait(|v| v["playing"] == true && v["transition"].is_object() && v["audio_clock"] == true)?;
    assert_eq!(playing["mode"], mode);
    let continued = app
      .wait(|v| v["playing"] == true && v["placement"] == "valley" && v["transition"].is_null())?;
    assert_eq!(continued["clock_generation"], playing["clock_generation"]);
    app.send(json!({"op":"pause"}))?;
    app.ready()?;
  }
  ensure!(docs()? == snapshot);
  key("1")?;
  app.send(seek(2, 1))?;
  let undo = app.send(json!({"op":"undo","token":edited["token"]}))?;
  app.wait(|v| v["token"] == undo["token"] && v["transition"].is_null())?;
  assert_eq!(app.ready()?["at"], old["at"]);
  ensure!(difference(&before, &app.capture("undo")?) < 0.5);
  let redo = app.send(json!({"op":"redo","token":undo["token"]}))?;
  app.wait(|v| v["token"] == redo["token"] && v["transition"]["progress"] == 0.5)?;
  ensure!(difference(&composed, &app.capture("redo")?) < 0.5);
  let published = app.send(
    json!({"op":"publish","token":redo["token"],"branch":"main","message":"Blend the crossing"}),
  )?;
  app.wait(|v| v["token"] == published["token"])?;
  app.quit()?;
  let small = Hidden::open(&dir, &project, 860, 580, &out)?;
  small.send(seek(2, 1))?;
  small.wait(|v| v["transition"]["samples_ready"] == true)?;
  let opened = small.ready()?;
  assert_eq!(opened["transition"], active["transition"]);
  small.capture("compact")?;
  small.send(json!({"op":"timeline","zoom":8.0,"start":0.202}))?;
  small.capture("compact-zoom")?;
  small.quit()
}

/// The playhead and inspector can already be at a wipe while the
/// monitor is still showing a dissolve on a previous pair of lenses.
#[test]
fn the_monitor_keeps_its_displayed_blend_when_a_seek_crosses_a_cut() -> Result<()> {
  let (_tmp, project, app) = fixture("held-join", 1400, 803)?;
  let edited = app.send(overlap(&app.ready()?["token"]))?;
  app.wait(|v| v["token"] == edited["token"])?;
  let saved = documents(&project)?;
  app.send(seek(2, 1))?;
  let first = app.ready()?;
  let label = &first["shown_transition"]["b"];
  assert_eq!(label["blend"]["kind"], "dissolve");
  assert_eq!(label["from"], "dawn");
  assert_eq!(label["to"], "valley");
  assert_eq!(label["progress"], 0.5);
  assert!(label["inspecting"].is_null());
  let reference = app.capture("dissolve")?;
  let delay = |blocked| app.send(json!({"op":"delay_video_test","paused":true,"blocked":blocked}));
  delay(true)?;
  app.send(seek(19, 4))?;
  let held = app.view()?;
  assert_eq!(held["ready"], false);
  assert_eq!(held["transition"]["blend"]["kind"], "wipe");
  assert_eq!(held["shown_transition"], first["shown_transition"]);
  assert_eq!(held["shown_zoom"], first["shown_zoom"]);
  assert_eq!(first["shown_optics"]["b"][0]["placement"], "dawn");
  assert_eq!(first["shown_optics"]["b"][1]["placement"], "valley");
  assert_eq!(held["shown_optics"], first["shown_optics"]);
  let pending = app.readback("held")?;
  // Include the resolution and proxy controls. They make room for the shown join.
  let bar = |img: &image::RgbImage| image::imageops::crop_imm(img, 253, 54, 866, 36).to_image();
  assert!(bar(&reference) == bar(&pending));
  delay(false)?;
  let wipe = app.ready()?;
  assert_eq!(wipe["shown_transition"]["b"]["blend"]["kind"], "wipe");
  assert_eq!(wipe["shown_transition"]["b"]["from"], "valley");
  assert_eq!(wipe["shown_optics"]["b"][0]["placement"], "valley");
  assert_eq!(wipe["shown_optics"]["b"][1]["placement"], "passengers");
  let new_frame = app.capture("wipe")?;
  assert!(bar(&reference) != bar(&new_frame));
  delay(true)?;
  app.send(seek(3, 1))?;
  let leaving = app.view()?;
  assert!(leaving["transition"].is_null());
  assert_eq!(leaving["shown_transition"], wipe["shown_transition"]);
  assert_eq!(leaving["shown_optics"], wipe["shown_optics"]);
  assert!(bar(&new_frame) == bar(&app.readback("leaving")?));
  delay(false)?;
  let clear = app.ready()?;
  assert!(clear["shown_transition"]["b"].is_null());
  let clean_frame = app.capture("clear")?;
  delay(true)?;
  app.send(seek(2, 1))?;
  let entering = app.view()?;
  assert!(entering["transition"].is_object());
  assert_eq!(entering["shown_transition"], clear["shown_transition"]);
  assert!(bar(&clean_frame) == bar(&app.readback("entering")?));
  delay(false)?;
  app.ready()?;
  app.send(json!({"op":"inspect_transition","placement":"dawn"}))?;
  app.send(json!({"op":"compare_shot_original"}))?;
  let original = app.ready()?;
  assert_eq!(original["sides"], 2);
  assert_eq!(original["shown_original"]["placement"], "dawn");
  assert!(original["shown_transition"]["a"].is_null());
  assert_eq!(&original["shown_transition"]["b"], label);
  app.capture("original")?;
  assert_eq!(saved, documents(&project)?);
  app.quit()
}

#[test]
fn distinguish_two_displayed_joins_and_the_isolated_placements() -> Result<()> {
  let (_tmp, project, app) = fixture("two-joins", 860, 580)?;
  let edited = app.send(overlap(&app.ready()?["token"]))?;
  app.wait(|v| v["token"] == edited["token"])?;
  let published = app.send(json!({"op":"publish","token":edited["token"],
    "branch":"main","message":"Dissolve into the valley"}))?;
  app.wait(|v| v["token"] == published["token"])?;
  let changes = app.send(json!({"op":"apply","token":published["token"],"edits":[
    {"op":"set_transition","id":"film","placement":"valley","transition":{
      "from":"dawn","duration":{"ticks":1,"scale":1},"blend":{"kind":"wipe","direction":"left"}}}
  ]}))?;
  app.wait(|v| v["token"] == changes["token"])?;
  let saved = documents(&project)?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"compare_by","mode":"timeline"}))?;
  app.send(seek(7, 4))?;
  let compact = app.ready()?;
  let pair = &compact["shown_transition"];
  assert_eq!(pair["a"]["blend"]["kind"], "dissolve");
  assert_eq!(pair["b"]["blend"]["kind"], "wipe");
  assert_eq!(pair["b"]["progress"], 0.25);
  assert_ne!(pair["a"]["progress"], pair["b"]["progress"]);
  app.capture("compact")?;
  let narrow = app.view()?;
  let links = &narrow["inspector_rows"]["links"];
  let x = |id: &str| links[id][0].as_f64().unwrap();
  assert!(x("view-3") < x("monitor-transition-a"));
  assert!(x("monitor-transition-a") < x("monitor-transition-b"));
  assert!(x("monitor-transition-b") < x("proxy-menu"));
  let expanded = app.click_control("cinema")?;
  assert_eq!(&expanded["shown_transition"], pair);
  app.capture("pair")?;
  let labels = app.view()?;
  for side in ["a", "b"] {
    let links = &labels["inspector_rows"]["links"];
    assert!(links[format!("monitor-transition-{side}")].is_array());
    assert!(links[format!("monitor-zoom-{side}")].is_array());
  }
  for mode in ["canvas", "scene"] {
    app.send(json!({"op":"mode","mode":mode}))?;
    for placement in ["valley", "dawn"] {
      app.send(json!({"op":"inspect_transition","placement":placement}))?;
      let v = app.ready()?;
      for pane in ["a", "b"] {
        assert_eq!(v["shown_transition"][pane]["inspecting"], placement);
        assert_eq!(
          v["shown_transition"][pane]["progress"],
          pair[pane]["progress"]
        );
      }
    }
    app.capture(mode)?;
  }
  app.send(json!({"op":"mode","mode":"camera"}))?;
  app.send(seek(19, 4))?;
  app.ready()?;
  app.capture("shared")?;
  let common = app.view()?;
  assert_eq!(
    common["shown_transition"]["a"],
    common["shown_transition"]["b"]
  );
  assert!(common["inspector_rows"]["links"]["monitor-transition"].is_array());
  assert_eq!(saved, documents(&project)?);
  app.quit()
}
