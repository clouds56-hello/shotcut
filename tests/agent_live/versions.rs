use super::*;

fn setup() -> (tempfile::TempDir, Viewer) {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  fixtures(&root);
  narrow_session(&root);
  let mut v = Viewer::launch_with(
    &root,
    &["--clips-dir", "clips", "--source-dir", "media", "--resume"],
  );
  v.change(json!({"op":"sequence","shots":[
    {"segment_id":"intro"},{"segment_id":"middle"},{"segment_id":"outro"}
  ]}));
  v.change(json!({"op":"edit","action":"save"}));
  (dir, v)
}

fn compare(v: &mut Viewer) {
  v.change(json!({"op":"edit","action":"save"}));
  v.change(json!({"op":"edit","action":"return"}));
  v.change(json!({"op":"edit","action":"compare","a":1,"b":2}));
  assert_eq!(
    v.state["edit"]["comparison"],
    json!({
      "a":1,"b":2,"side":"b","layout":"split","matching":"time"
    })
  );
  assert_eq!(v.state["version_view"]["a"]["ready"], true);
  assert_eq!(v.state["version_view"]["b"]["ready"], true);
}

#[cfg(feature = "visual-tests")]
fn right_picture(v: &Viewer) -> Vec<u8> {
  let image = v.capture();
  let widths = &v.state["view"]["panel_widths"];
  let half = widths["viewer"].as_u64().unwrap() as u32 / 2;
  let left = widths["media_pool"].as_u64().unwrap() as u32 + half;
  let play = play_button_y(v, &image);
  image::imageops::crop_imm(&image, left + half / 6, play - 105, half * 2 / 3, 68)
    .to_image()
    .into_raw()
}

#[test]
#[ignore = "matches the actual input during a dissolve against a hard cut"]
fn source_matching_follows_the_visible_input_on_both_sides_of_an_overlap() {
  let (_dir, mut v) = setup();
  v.change(
    json!({"op":"transition","action":"set","from":"intro","to":"middle",
    "kind":"dissolve","duration_ms":200}),
  );
  compare(&mut v);
  let view = |name: &str| json!({"op":"effects","action":"view","view":name});
  let side = |name: &str| json!({"op":"edit","action":"switch","side":name});
  let check = |v: &Viewer, a, b, source, shot: &str| {
    let pair = &v.state["version_view"];
    assert_eq!(v.state["source_ms"], source);
    assert_eq!(v.state["shot_id"], shot);
    assert_eq!(pair["a"]["tape_ms"], a);
    assert_eq!(pair["b"]["tape_ms"], b);
    for pane in ["a", "b"] {
      assert_eq!(pair[pane]["ready"], true);
      assert_eq!(pair[pane]["source_ms"], source);
      assert_eq!(pair[pane]["shot_id"], shot);
    }
  };
  v.change(json!({"op":"seek","tape_ms":840}));
  // With A active, record both possible B pictures at the very same output
  // time. An automatically matched B must reproduce the incoming pixels.
  #[cfg(feature = "visual-tests")]
  let (outgoing, incoming) = {
    v.change(side("a"));
    v.change(view("source_follow"));
    let outgoing = right_picture(&v);
    v.change(view("source_incoming"));
    let incoming = right_picture(&v);
    v.change(side("b"));
    (outgoing, incoming)
  };
  v.change(view("source_incoming"));
  assert_eq!(v.state["source_ms"], 1040);
  assert_eq!(v.state["version_view"]["a"]["source_ms"], 840);
  v.change(json!({"op":"edit","action":"switch","matching":"source"}));
  check(&v, 1040, 840, 1040, "middle");
  v.change(side("a"));
  v.change(view("source_follow"));
  check(&v, 1040, 840, 1040, "middle");
  assert_eq!(v.state["version_view"]["b"]["view"], "source_incoming");
  #[cfg(feature = "visual-tests")]
  {
    let matched = right_picture(&v);
    let differences = |other: &[u8]| {
      assert_eq!(incoming.len(), other.len());
      incoming
        .iter()
        .zip(other)
        .filter(|(a, b)| a.abs_diff(**b) > 15)
        .count()
    };
    let distinct = differences(&outgoing);
    let mismatch = differences(&matched);
    assert!(
      distinct > 150 && mismatch < distinct / 8,
      "{mismatch} mismatches across {distinct} distinct samples"
    );
  }
  v.change(side("b"));
  assert_eq!(v.state["effects"]["view"], "source_incoming");
  check(&v, 1040, 840, 1040, "middle");
  v.change(view("framing"));
  v.change(json!({"op":"edit","action":"switch","layout":"wipe"}));
  for at in [900, 960] {
    v.change(json!({"op":"seek","tape_ms":at}));
    check(&v, at, at, at, "intro");
    v.change(side("a"));
    v.change(view("framing_follow"));
    check(&v, at, at, at, "intro");
    v.change(side("b"));
    assert_eq!(v.state["effects"]["view"], "framing");
    check(&v, at, at, at, "intro");
  }
  v.change(view("program"));
  check(&v, 1160, 960, 1160, "middle");
}

#[test]
#[ignore = "checks a hidden comparison with trims, retiming and unmatched shots"]
fn shared_playhead_maps_both_edits_and_clears_a_missing_reference() {
  let (_dir, mut v) = setup();
  v.change(json!({"op":"trim","shots":[{"shot_id":"intro","start_ms":200}]}));
  v.change(json!({"op":"remove","segment_id":"middle"}));
  v.change(json!({"op":"speed","action":"set_curve","shot_id":"intro","speed":{"rate":0.5}}));
  compare(&mut v);
  let caps = v.call(json!({"op":"capabilities"}));
  assert_eq!(
    caps["data"]["comparison_layouts"],
    json!(["split", "single", "wipe"])
  );
  v.reject(json!({"op":"edit","action":"switch"}));
  v.reject(json!({"op":"edit","action":"switch","layout":"unknown"}));
  v.change(json!({"op":"seek","tape_ms":800}));
  let pair = &v.state["version_view"];
  assert_eq!(pair["a"]["tape_ms"], 800);
  assert_eq!(pair["a"]["source_ms"], 800);
  assert_eq!(pair["b"]["source_ms"], 600);
  v.change(json!({"op":"edit","action":"switch","matching":"source"}));
  let pair = &v.state["version_view"];
  assert_eq!(pair["a"]["tape_ms"], 600);
  assert_eq!(pair["b"]["tape_ms"], 800);
  assert_eq!(pair["a"]["source_ms"], pair["b"]["source_ms"]);
  let matched = v.state["view"]["frame_difference"].clone();
  assert!(v.state["version_view"]["last_common_ms"].is_null());
  assert_eq!(matched["changed_pixels"], 0);
  v.change(json!({"op":"edit","action":"switch","side":"a"}));
  assert_eq!(v.state["view"]["frame_difference"], matched);
  assert_eq!(v.state["tape_ms"], 600);
  v.change(json!({"op":"edit","action":"switch","layout":"wipe"}));
  assert_eq!(v.state["version_view"]["layout"], "wipe");
  for (at, reason) in [(0, "trimmed"), (1250, "missing")] {
    v.change(json!({"op":"seek","tape_ms":at}));
    assert_eq!(v.state["version_view"]["b"]["status"], reason);
    assert!(v.state["view"]["frame_difference"].is_null());
    assert_eq!(v.state["version_view"]["b"]["ready"], false);
    assert!(v.state["version_view"]["b"]["tape_ms"].is_null());
    v.reject(json!({"op":"edit","action":"switch","side":"b","layout":"single"}));
    assert_eq!(v.state["edit"]["comparison"]["layout"], "wipe");
    assert_eq!(v.state["version_view"]["layout"], "split");
  }
  v.change(json!({"op":"edit","action":"switch","matching":"time"}));
  assert_eq!(v.state["version_view"]["layout"], "wipe");
  // Both pictures are already on screen. Switching to the other mix in
  // motion can reuse those exact frames while the transport restarts.
  let revision = v.state["revision"].as_u64().unwrap();
  let play = v.call(json!({"op":"transport","action":"play"}));
  assert_eq!(play["state"]["media"], "ready");
  let deadline = Instant::now() + Duration::from_secs(15);
  loop {
    let reply = v.call(json!({"op":"state"}));
    let state = &reply["state"];
    if state["tape_ms"].as_u64().unwrap() > 1250 && state["playing"] == true {
      assert!(state["view"]["frame_difference"].is_null());
      for side in ["a", "b"] {
        assert_eq!(state["version_view"][side]["ready"], true);
        assert_eq!(state["version_view"][side]["tape_ms"], state["tape_ms"]);
      }
      break;
    }
    assert!(Instant::now() < deadline, "Comparison never advanced");
    thread::sleep(Duration::from_millis(30));
  }
  let switched = v.call(json!({"op":"edit","action":"switch","side":"b"}));
  assert_eq!(switched["state"]["media"], "ready");
  assert_eq!(switched["state"]["playing"], true);
  v.call(json!({"op":"transport","action":"pause"}));
  v.wait_for(revision + 3);
  v.change(json!({"op":"edit","action":"switch","side":"a"}));
  v.change(json!({"op":"seek","tape_ms":2810}));
  assert_eq!(v.state["version_view"]["b"]["status"], "end");
  assert_eq!(v.state["version_view"]["b"]["tape_ms"], 2600);
  assert_eq!(v.state["version_view"]["b"]["ready"], true);
  for switch in [false, true] {
    if switch {
      v.change(json!({"op":"edit","action":"switch","side":"b"}));
    }
    assert_eq!(v.state["version_view"]["b"]["held"], true);
    assert_eq!(v.state["version_view"]["a"]["held"], false);
    assert_eq!(v.state["version_view"]["layout"], "split");
    assert!(v.state["view"]["frame_difference"].is_null());
  }
  assert_eq!(v.state["tape_ms"], 2600);
  assert_eq!(v.state["version_view"]["last_common_ms"], 2566);
  v.change(json!({"op":"edit","action":"return"}));
  assert!(v.state["version_view"].is_null());
}

#[cfg(feature = "visual-tests")]
fn verify_pictures(v: &Viewer) {
  // The same source and retained range should be in color at left and
  // monochrome at right even when changing the active side or playback rate.
  let image = v.capture();
  let widths = &v.state["view"]["panel_widths"];
  let x = widths["media_pool"].as_u64().unwrap() as u32;
  let half = widths["viewer"].as_u64().unwrap() as u32 / 2;
  let play = play_button_y(v, &image);
  let sample = |left| {
    let mut chromatic = 0;
    let mut lit = 0;
    for y in play - 78..play - 43 {
      for x in left + half / 4..left + 3 * half / 4 {
        let [r, g, b] = image.get_pixel(x, y).0;
        chromatic += usize::from(r.max(g).max(b) - r.min(g).min(b) > 40);
        lit += usize::from(r.max(g).max(b) > 65);
      }
    }
    (chromatic, lit)
  };
  let (color, _) = sample(x);
  let (gray, bright) = sample(x + half);
  assert!(
    color > 700 && gray < 30 && bright > 700,
    "Expected two distinct pictures, found {color} color pixels on A and {gray} color / {bright} lit pixels on B at {play}"
  );
}

#[test]
#[ignore = "checks comparison and edit cursors in an offscreen viewer"]
fn wipe_changes_are_atomic_and_independent_of_the_working_edit() {
  let (_dir, mut v) = setup();
  compare(&mut v);
  let caps = v.call(json!({"op":"capabilities"}));
  assert_eq!(
    caps["data"]["comparison_wipe_axes"],
    json!(["vertical", "horizontal"])
  );
  let switch = |wipe: Value| json!({"op":"edit","action":"switch","wipe":wipe});
  v.change(json!({"op":"seek","tape_ms":500}));
  let timeline = v.timeline();
  let cursor = v.watch_cursor();
  v.change(switch(json!({"position":0.35333})));
  let settings = &v.state["edit"]["comparison"];
  assert_eq!(settings["layout"], "wipe");
  assert_eq!(
    settings["wipe"],
    json!({"axis":"vertical","position":0.3533,"reversed":false})
  );
  let change = v.call(json!({"op":"watch","since":cursor,"timeout_ms":0}));
  let changed = change["data"]["changed"].as_array().unwrap();
  assert!(changed.contains(&json!("edit")));
  assert!(!changed.contains(&json!("timeline")));
  for invalid in [
    json!({}),
    json!({"position":-0.01}),
    json!({"position":1.0001}),
    json!({"axis":"diagonal"}),
    json!({"reversed":"no"}),
    json!({"axis":"vertical","extra":true}),
  ] {
    v.reject(switch(invalid));
  }
  v.reject(
    json!({"op":"edit","action":"switch","side":"a","layout":"single","wipe":{"position":0.3}}),
  );
  v.change(switch(json!({"axis":"horizontal","reversed":true})));
  assert_eq!(v.state["edit"]["comparison"]["wipe"]["position"], 0.3533);
  for (position, hidden) in [(0., "b"), (1., "a")] {
    v.change(switch(json!({"position":position})));
    assert_eq!(v.state["version_view"][hidden]["visible"], false);
    assert_eq!(v.state["edit"]["comparison"]["side"], "b");
    assert_eq!(v.state["tape_ms"], 500);
  }
  v.change(json!({"op":"edit","action":"switch","layout":"split"}));
  assert!(v.state["edit"]["comparison"].get("wipe").is_none());
  assert_eq!(v.timeline(), timeline);
  v.change(json!({"op":"edit","action":"return"}));
  v.reject(switch(json!({"position":0.5})));
}

#[cfg(feature = "visual-tests")]
#[path = "versions/wipe.rs"]
mod wipe;

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "reads both rendered pictures and clicks the hidden comparison controls"]
fn each_pane_keeps_its_own_grade_while_switching_and_playing() {
  let (_dir, mut v) = setup();
  v.change(json!({"op":"shot","action":"patch","shot_id":"intro",
    "patch":{"color":{"saturation":-1}}}));
  compare(&mut v);
  let click = |control| json!({"op":"test_monitor","control":control});
  v.change(json!({"op":"view","media_pool":false,"inspector":false}));
  v.change(json!({"op":"seek","tape_ms":200}));
  verify_pictures(&v);
  v.change(click("version-left"));
  assert_eq!(v.state["edit"]["comparison"]["side"], "a");
  assert_eq!(v.state["tape_ms"], 200);
  verify_pictures(&v);
  v.change(click("version-right"));
  assert_eq!(v.state["edit"]["comparison"]["side"], "b");
  v.change(click("version-layout"));
  assert_eq!(v.state["edit"]["comparison"]["layout"], "single");
  assert_eq!(v.state["version_view"]["a"]["visible"], false);
  v.change(click("key-version-layout"));
  assert_eq!(v.state["edit"]["comparison"]["layout"], "split");
  v.change(click("key-s"));
  assert_eq!(v.state["edit"]["comparison"]["matching"], "source");
  play_effects_monitor(&mut v);
  let pair = &v.state["version_view"];
  assert_eq!(pair["a"]["tape_ms"], v.state["tape_ms"]);
  assert_eq!(pair["b"]["tape_ms"], v.state["tape_ms"]);
  verify_pictures(&v);
  v.change(json!({"op":"edit","action":"edit_active"}));
  assert!(v.state["version_view"].is_null());
  assert_eq!(v.state["edit"]["current_version"], 2);
}
