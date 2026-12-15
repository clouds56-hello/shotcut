use super::*;

fn setup() -> (tempfile::TempDir, Viewer) {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  fs::copy(root.join("media/sample.mp4"), root.join("media/z.mp4")).unwrap();
  let v = Viewer::launch_with(&root, &["--project", "project.json"]);
  (dir, v)
}

fn around(before: u64, after: u64) -> Value {
  json!({"op":"transport","action":"play_around","before_ms":before,"after_ms":after})
}

fn until(v: &Viewer, predicate: impl Fn(&Value) -> bool) -> Value {
  let deadline = Instant::now() + Duration::from_secs(12);
  loop {
    let state = v.call(json!({"op":"state"}))["state"].take();
    if predicate(&state) {
      return state;
    }
    assert!(
      Instant::now() < deadline,
      "playback timed out at source {:?}, tape {:?}, media {:?}, playing {:?}, preview {:?}, error {:?}",
      state["source_ms"],
      state["tape_ms"],
      state["media"],
      state["playing"],
      state["play_around"],
      state["effects"]["error"]
    );
    thread::sleep(Duration::from_millis(20));
  }
}

fn finished(v: &mut Viewer) {
  let state = until(v, |s| {
    s["playing"] == false && s["play_around"].is_null() && s["settled"] == true
  });
  v.wait_for(state["revision"].as_u64().unwrap());
  assert!(v.state["play_around"].is_null());
}

#[test]
#[ignore = "plays bounded native ranges and decoded clips on a hidden playback surface"]
fn source_preview_keeps_marks_and_stays_inside_one_file_or_clip() {
  let (_dir, mut v) = setup();
  let caps = v.call(json!({"op":"capabilities"}));
  assert_eq!(
    caps["data"]["play_around"],
    json!({"before_ms":2000,"after_ms":2000})
  );
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4","source_ms":2880}));
  v.change(json!({"op":"view","file_tape":true}));
  v.change(json!({"op":"marks","action":"set","start_ms":400,"end_ms":640}));
  let marks = v.state["range"].clone();
  v.reject(around(0, 0));
  let r = v.call(around(240, 1000));
  assert_eq!(
    r["state"]["play_around"],
    json!({"clock":"source","start_ms":2640,"end_ms":3000,"anchor_ms":2880})
  );
  assert_eq!(r["state"]["range"], marks);
  finished(&mut v);
  assert_eq!(v.state["files"]["source_file"], "sample.mp4");
  assert_eq!(v.state["source_ms"], 2880);
  assert_eq!(v.state["range"], marks);
  v.change(json!({"op":"files","action":"clips","clip_id":"middle"}));
  v.change(json!({"op":"seek","source_ms":1523}));
  v.change(json!({"op":"marks","action":"set","start_ms":1120,"end_ms":1200}));
  let marks = v.state["range"].clone();
  for framing in [false, true] {
    if framing {
      v.change(json!({"op":"effects","action":"view","view":"framing"}));
    }
    let r = v.call(around(250, 1000));
    assert_eq!(
      r["state"]["play_around"],
      json!({"clock":"source","start_ms":1273,"end_ms":2000,"anchor_ms":1523})
    );
    finished(&mut v);
    assert_eq!(v.state["clip_id"], "middle");
    assert_eq!(v.state["source_ms"], 1523);
    assert_eq!(v.state["range"], marks);
  }
}

#[test]
#[ignore = "uses an offscreen sequence with an edit and a variable speed hold"]
fn preview_crosses_a_cut_and_returns_to_the_exact_output_frame_unless_interrupted() {
  let (_dir, mut v) = setup();
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(json!({"op":"seek","tape_ms":133}));
  let initial = v.timeline();
  let r = v.call(around(140, 580));
  assert_eq!(
    r["state"]["play_around"],
    json!({"clock":"timeline","start_ms":0,"end_ms":713,"anchor_ms":133})
  );
  until(&v, |s| s["shot_id"] == "cutaway" && s["playing"] == true);
  finished(&mut v);
  assert_eq!(v.state["tape_ms"], 133);
  assert_eq!(v.state["shot_id"], "first-shot-id");
  assert_eq!(v.timeline(), initial);
  v.change(
    json!({"op":"speed","action":"set_curve","shot_id":"first-shot-id",
    "speed":{"rate":2,"keyframes":[{"source_ms":1160,"hold_ms":300}]}}),
  );
  v.change(json!({"op":"seek","tape_ms":133}));
  assert_eq!(v.state["source_ms"], 1160);
  v.call(around(0, 550));
  finished(&mut v);
  assert_eq!(v.state["tape_ms"], 133);
  assert_eq!(v.state["source_ms"], 1160);
  let playing = v.call(around(0, 2000));
  until(&v, |s| {
    s["tape_ms"].as_u64().unwrap() > 250 && s["playing"] == true
  });
  let pause = v.call(json!({"op":"transport","action":"pause"}));
  v.wait_for(pause["state"]["revision"].as_u64().unwrap());
  assert!(v.state["play_around"].is_null());
  assert_ne!(
    v.state["tape_ms"],
    playing["state"]["play_around"]["anchor_ms"]
  );
  v.call(around(500, 1500));
  let seek = v.call(json!({"op":"seek","tape_ms":520}));
  v.wait_for(seek["state"]["revision"].as_u64().unwrap());
  assert!(v.state["play_around"].is_null());
  assert_eq!(v.state["tape_ms"], 520);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "dispatches slash and the play-around button in an offscreen GPUI scene"]
fn viewer_shortcut_respects_marked_playback_and_explicit_play_around() {
  let (_dir, mut v) = setup();
  let key = |control: &str| json!({"op":"test_monitor","control":control});
  v.change(json!({"op":"project","action":"library"}));
  v.change(json!({"op":"seek","clip_id":"middle","source_ms":1480}));
  v.call(key("key-around"));
  until(&v, |s| s["play_around"]["anchor_ms"] == 1480);
  finished(&mut v);
  v.change(json!({"op":"marks","action":"set","start_ms":1080,"end_ms":1400}));
  v.call(key("key-around"));
  until(&v, |s| s["playing"] == true && s["play_around"].is_null());
  finished(&mut v);
  assert_eq!(v.state["source_ms"], 1400);
  for control in ["key-alt-around", "play-around"] {
    v.call(key(control));
    until(&v, |s| s["play_around"]["anchor_ms"] == 1400);
    finished(&mut v);
    assert_eq!(v.state["source_ms"], 1400);
    assert_eq!(v.state["range"], json!(1080..1400));
  }
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(json!({"op":"seek","tape_ms":266}));
  v.call(key("key-around"));
  until(&v, |s| s["play_around"]["anchor_ms"] == 266);
  finished(&mut v);
  assert_eq!(v.state["tape_ms"], 266);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks the viewer controls at minimum width and with both panels open"]
fn play_around_remains_reachable_in_compact_and_expanded_viewers() {
  for (layout, args) in [
    ("narrow", &["--project", "project.json", "--resume"][..]),
    ("wide", &["--project", "project.json"][..]),
  ] {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().canonicalize().unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    project_fixtures(&path);
    let session = path.join("clips/.clip-review");
    fs::create_dir_all(&session).unwrap();
    let placement = json!({"window":{
      "display_index":0, "titlebar_height":28,
      "frame":{"origin":{"x":40,"y":30},"size":{"width":820,"height":568}}
    }});
    fs::write(session.join("session.json"), placement.to_string()).unwrap();
    let mut v = Viewer::launch_with(&path, args);
    for page in ["files", "clips", "sequence"] {
      match page {
        "files" => v.change(
          json!({"op":"files","action":"open","source_file":"sample.mp4","source_ms":1480}),
        ),
        "clips" => v.change(json!({"op":"files","action":"clips","clip_id":"middle"})),
        _ => v.change(json!({"op":"project","action":"open","sequence_id":"first"})),
      };
      if page == "clips" {
        v.change(json!({"op":"seek","clip_id":"middle","source_ms":1480}));
        v.change(json!({"op":"notes","action":"add","text":"Review the landing"}));
      }
      let mut view = json!({
        "op":"view","media_pool":layout=="wide","inspector":true,
        "viewer_zoom":2.25,"waveforms":true,"waveform_scale":"quadruple"
      });
      if layout == "narrow" {
        view["inspector_width"] = json!(344);
      }
      v.change(view);
      let reply = v.call(json!({"op":"window_frame"}));
      let image = session
        .join("ui-checks")
        .join(reply["data"]["file"].as_str().unwrap());
      let widths = &v.state["view"]["panel_widths"];
      let center =
        (widths["media_pool"].as_u64().unwrap() + widths["viewer"].as_u64().unwrap() / 2) as u32;
      let picture = image::open(image).unwrap().into_rgb8();
      // The solid play triangle spans the viewer midpoint for several
      // consecutive rows. A timecode or a playhead line cannot satisfy this.
      let accent = |x, y| {
        let [r, g, b] = picture.get_pixel(x, y).0;
        r.abs_diff(0x73) < 8 && g.abs_diff(0xd6) < 8 && b.abs_diff(0xce) < 8
      };
      assert!(
        (0..picture.height() - 4)
          .any(|y| (y..y + 4).all(|row| (center - 4..=center + 2).all(|x| accent(x, row)))),
        "Play moved off center on {page} in {layout} mode at x={center}"
      );
      let at = if page == "sequence" {
        "tape_ms"
      } else {
        "source_ms"
      };
      let anchor = v.state[at].clone();
      assert!(anchor.is_u64());
      v.call(json!({"op":"test_monitor","control":"play-around"}));
      until(&v, |s| s["play_around"]["anchor_ms"] == anchor);
      let pause = v.call(json!({"op":"transport","action":"pause"}));
      v.wait_for(pause["state"]["revision"].as_u64().unwrap());
    }
  }
}
