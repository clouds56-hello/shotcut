use super::*;

const ARGS: &[&str] = &["--project", "workspace/project.cutproj"];

fn fixture() -> (tempfile::TempDir, PathBuf, Viewer) {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  documents::migrate(&root);
  let mut v = Viewer::launch_with(&root, ARGS);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  (dir, root, v)
}

fn output(v: &Viewer, id: u64) -> Value {
  v.call(json!({"op":"history","action":"outputs","sequence_id":"first","output_id":id}))["data"]["outputs"][0].take()
}

fn preview(id: u64) -> Value {
  json!({"op":"history","action":"preview_output","sequence_id":"first","output_id":id})
}

fn compare(id: u64) -> Value {
  json!({"op":"history","action":"compare_output","sequence_id":"first","output_id":id})
}

fn render(v: &mut Viewer, request: Value, revision: u64) -> u64 {
  let job = v.change(request);
  assert_eq!(job["revision"], revision);
  assert!(job["output_id"].is_null());
  let done = media_inputs::completed_render(v, &job);
  let id = done["output_id"].as_u64().unwrap();
  let row = output(v, id);
  assert_eq!(row["timeline_matches"], true, "{row}");
  assert_eq!(row["revision"], revision);
  assert_eq!(row["file_status"], "quick_match");
  assert_eq!(row["output"], job["output"]);
  assert_eq!(row["frame_grid"], job["frame_grid"]);
  assert_eq!(row["frame_count"], job["frame_count"]);
  assert_eq!(row["actor"], "agent");
  id
}

#[test]
#[ignore = "renders all three timelines through a private offscreen connection"]
fn comparison_outputs_distinguish_saved_frozen_and_working_frames() {
  let (_dir, _root, mut v) = fixture();
  v.change(json!({"op":"edit","action":"save"}));
  v.change(json!({"op":"trim","shots":[{"shot_id":"cutaway","start_ms":400}]}));
  v.change(json!({"op":"edit","action":"compare_timeline"}));
  v.change(json!({"op":"edit","action":"switch","side":"a"}));
  let frame =
    |name: &str| json!({"op":"render","action":"frame","width":160,"time_ms":480,"output":name});
  let a = render(&mut v, frame("saved.png"), 2);
  v.change(
    json!({"op":"trim","target_sequence":"first","if_revision":3,
    "shots":[{"shot_id":"second-shot-id","start_ms":1480}]}),
  );
  assert_eq!(v.state["edit"]["comparison_outdated"], true);
  v.change(json!({"op":"edit","action":"switch","side":"b"}));
  let b = render(&mut v, frame("frozen.png"), 3);
  let mut target = frame("head.png");
  target["target_sequence"] = json!("first");
  let latest = render(&mut v, target, 4);
  assert_eq!(v.state["edit"]["comparison"]["side"], "b");
  assert_eq!(v.state["edit"]["comparison_outdated"], true);
  v.change(json!({"op":"edit","action":"return"}));
  let page = |cursor: Option<u64>| {
    let mut cmd = json!({"op":"history","action":"outputs","sequence_id":"first","limit":2});
    if let Some(c) = cursor {
      cmd["before_id"] = json!(c)
    }
    v.call(cmd)["data"].take()
  };
  let first = page(None);
  assert_eq!(first["outputs"][0]["output_id"], latest);
  assert_eq!(first["outputs"][1]["output_id"], b);
  assert_eq!(first["next_before_id"], b);
  let second = page(Some(b));
  assert_eq!(second["outputs"][0]["output_id"], a);
  assert_eq!(second["next_before_id"], Value::Null);
  let log = v.call(json!({"op":"history","action":"list","sequence_id":"first"}));
  for (i, r) in log["data"]["renders"]
    .as_array()
    .unwrap()
    .iter()
    .enumerate()
  {
    assert_eq!(r["revision"], i + 2);
    assert_eq!(r["output_id"], [a, b, latest][i]);
  }
}

#[test]
#[ignore = "checks output provenance through a restart, relink and missing files"]
fn output_review_recovers_range_and_monitor_without_losing_work() {
  let (_dir, root, mut v) = fixture();
  let list = json!({"op":"history","action":"outputs","sequence_id":"first"});
  assert_eq!(v.call(list.clone())["data"]["outputs"], json!([]));
  v.reject(json!({"op":"history","action":"outputs","sequence_id":"first","limit":0}));
  v.reject(preview(1234));
  let a = render(
    &mut v,
    json!({"op":"render","action":"frame","width":320,"time_ms":160,"view":"framing","output":"still.png"}),
    1,
  );
  let b = render(
    &mut v,
    json!({"op":"render","action":"range","width":320,"start_ms":250,"end_ms":880,"hardware":false,"output":"range.mp4"}),
    1,
  );
  v.change(json!({"op":"trim","shots":[{"shot_id":"cutaway","start_ms":400}]}));
  drop(v);
  fs::remove_file(root.join("s")).unwrap();
  let mut v = Viewer::launch_with(&root, ARGS);
  let first = json!({"op":"project","action":"open","sequence_id":"first"});
  v.change(first.clone());
  v.change(json!({"op":"seek","tape_ms":750}));
  v.change(json!({"op":"timeline_marks","action":"set","start_ms":240,"end_ms":515}));
  let original = v.timeline();
  let marks = v.state["timeline_marks"].clone();
  let history = v.state["edit"]["history"].clone();
  let files = root.join("clips/.clip-review/renders");
  let movie = files.join("range.mp4");
  let still = files.join("still.png");
  let film = output(&v, b);
  assert_eq!(film["file_status"], "quick_match");
  assert_eq!(film["kind"], "range");
  assert_eq!(film["height"], 180);
  assert_eq!(
    v.call(list)["data"]["outputs"][1]["file_status"],
    "available"
  );
  fs::write(&movie, b"replaced").unwrap();
  assert_eq!(output(&v, b)["file_status"], "changed");
  fs::remove_file(&still).unwrap();
  assert_eq!(output(&v, a)["file_status"], "missing");
  v.change(preview(a));
  assert_eq!(v.state["edit"]["preview_revision"], 1);
  assert_eq!(v.state["effects"]["view"], "framing");
  assert_eq!(v.state["tape_ms"], 160);
  assert!(v.state["timeline_marks"].is_null());
  std::os::unix::fs::symlink(root.join("score.wav"), &still).unwrap();
  assert_eq!(output(&v, a)["file_status"], "unsafe");
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  let second = v.timeline();
  v.change(preview(b));
  assert_eq!(v.timeline(), second);
  v.change(first);
  assert_eq!(v.state["edit"]["preview_revision"], 1);
  assert_eq!(v.state["effects"]["view"], "program");
  assert_eq!(v.state["tape_ms"], 250);
  assert_eq!(v.state["timeline_marks"]["range"], json!(250..880));
  v.change(json!({"op":"history","action":"resume","sequence_id":"first"}));
  assert_eq!(v.timeline(), original);
  assert_eq!(v.state["tape_ms"], 750);
  assert_eq!(v.state["timeline_marks"], marks);
  assert_eq!(v.state["edit"]["history"], history);
}

#[test]
#[ignore = "imports older render records into a disposable sequence"]
fn output_history_isolates_invalid_rows_and_rejects_an_incorrect_revision() {
  let (_dir, root, v) = fixture();
  drop(v);
  fs::remove_file(root.join("s")).unwrap();
  let db = rusqlite::Connection::open(root.join("workspace/first.cut")).unwrap();
  for (name, timeline, grid) in [
    ("old.mp4", None, None),
    ("wrong.mp4", Some("unrelated"), None),
    ("../outside.mp4", None, None),
    ("off-grid.mp4", None, Some("sequence")),
  ] {
    let mut record = json!({"output":name,"view":"program","width":320,"start_ms":100,"end_ms":500,"frame":false,"timeline_id":timeline});
    if let Some(grid) = grid {
      record["frame_grid"] = json!(grid);
      record["start_ms"] = json!(101);
    }
    db.execute(
      "INSERT INTO renders (revision,created_ms,actor,body) VALUES (1,1,'human',?)",
      [record.to_string()],
    )
    .unwrap();
  }
  drop(db);
  let mut v = Viewer::launch_with(&root, ARGS);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  let start = v.timeline();
  let result = v.call(json!({"op":"history","action":"outputs","sequence_id":"first"}));
  assert_eq!(result["data"]["invalid"], 2);
  assert_eq!(result["data"]["outputs"][0]["timeline_matches"], false);
  assert_eq!(result["data"]["outputs"][1]["kind"], "video");
  assert_eq!(result["data"]["outputs"][1]["frame_grid"], "relative");
  assert!(result["data"]["outputs"][1]["timeline_matches"].is_null());
  assert!(!result["data"].to_string().contains("outside"));
  for id in 1..=4 {
    v.reject(compare(id));
  }
  v.reject(preview(4));
  v.reject(preview(3));
  v.reject(preview(2));
  assert_eq!(v.timeline(), start);
  v.change(preview(1));
  assert_eq!(v.state["timeline_marks"]["range"], json!(100..500));
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "uses GPUI controls in an inactive, hidden viewer"]
fn render_history_updates_while_open_and_returns_to_a_marked_cut() {
  let (_dir, _root, mut v) = fixture();
  fn click(v: &mut Viewer, control: &str) {
    v.change(json!({"op":"test_monitor","control":control}));
    assert_eq!(v.state["window_active"], false);
    assert_eq!(v.state["window_visible"], false);
  }
  fn loaded(v: &Viewer, n: u64) {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
      let state = v.call(json!({"op":"wait","rendered":true}));
      let panel = &state["state"]["view"]["output_history"];
      if panel["pending"] == false && panel["loaded"] == n {
        break;
      }
      assert!(Instant::now() < end, "{panel}");
      thread::sleep(Duration::from_millis(30));
    }
  }
  v.change(json!({"op":"view","inspector":true}));
  v.change(json!({"op":"seek","tape_ms":250}));
  v.change(json!({"op":"timeline_marks","action":"set","start_ms":220,"end_ms":500}));
  click(&mut v, "output-history");
  loaded(&v, 0);
  let id = render(
    &mut v,
    json!({"op":"render","action":"frame","time_ms":920,"target_sequence":"first","output":"check.png","width":320}),
    1,
  );
  loaded(&v, 1);
  click(&mut v, "output-compare-newest");
  assert_eq!(v.state["view"]["output_comparison"]["output_id"], id);
  assert_eq!(v.state["view"]["output_comparison"]["status"], "ready");
  v.change(json!({"op":"seek","tape_ms":921}));
  assert_eq!(v.state["view"]["output_comparison"]["status"], "outside");
  click(&mut v, "output-start");
  assert_eq!(v.state["tape_ms"], 920);
  click(&mut v, "output-compare-return");
  assert_eq!(v.state["tape_ms"], 250);
  assert_eq!(v.state["timeline_marks"]["range"], json!(220..500));
  assert!(v.state["view"]["output_comparison"].is_null());
  assert!(v.state["edit"]["preview_revision"].is_null());
  click(&mut v, "output-history");
  loaded(&v, 1);
  click(&mut v, "output-newest");
  assert_eq!(v.state["tape_ms"], 920);
  assert_eq!(v.state["view"]["output_history"]["selected"], id);
  v.change(
    json!({"op":"trim","target_sequence":"first","shots":[{"shot_id":"cutaway","start_ms":400}]}),
  );
  assert_eq!(v.state["edit"]["preview_revision"], 1);
  assert_eq!(v.state["edit"]["history"]["head"], 2);
  render(
    &mut v,
    json!({"op":"render","action":"frame","target_sequence":"first","time_ms":320,"width":320,"output":"new.png"}),
    2,
  );
  let state = v.call(json!({"op":"wait","rendered":true}));
  let panel = &state["state"]["view"]["output_history"];
  assert_eq!(panel["newer"], true);
  assert_eq!(panel["loaded"], 1);
  assert_eq!(panel["selected"], id);
  assert_eq!(state["state"]["tape_ms"], 920);
  click(&mut v, "output-refresh");
  loaded(&v, 2);
  assert_eq!(v.state["view"]["output_history"]["newer"], false);
  assert_eq!(v.state["view"]["output_history"]["selected"], id);
  click(&mut v, "output-resume");
  assert_eq!(v.state["tape_ms"], 250);
  assert_eq!(v.state["timeline_marks"]["range"], json!(220..500));
  assert!(v.state["view"]["output_history"].is_null());
  assert_eq!(v.state["edit"]["can_undo"], true);
  v.change(json!({"op":"history","action":"panel","sequence_id":"first","open":true}));
  click(&mut v, "strip-outputs");
  loaded(&v, 2);
  click(&mut v, "key-escape");
  assert!(v.state["view"]["output_history"].is_null());
  assert_eq!(v.state["edit"]["history_panel"], true);
}

#[test]
#[ignore = "renders both unnamed sides while the Agent edits a different revision"]
fn comparison_outputs_and_notes_follow_the_selected_unnamed_revision() {
  let (_dir, _root, mut v) = fixture();
  v.change(json!({"op":"trim","shots":[{"shot_id":"cutaway","start_ms":400}]}));
  v.change(json!({"op":"seek","tape_ms":500}));
  v.change(json!({"op":"edit","action":"compare_timeline","reference_revision":1}));
  v.change(
    json!({"op":"trim","target_sequence":"first","if_revision":2,
    "shots":[{"shot_id":"second-shot-id","start_ms":1480}]}),
  );
  assert_eq!(v.state["edit"]["comparison_outdated"], true);
  v.reject(json!({"op":"edit","action":"edit_active"}));
  for (side, revision) in [("a", 1), ("b", 2)] {
    v.change(json!({"op":"edit","action":"switch","side":side}));
    assert!(v.state["edit"]["current_version"].is_null());
    let image = json!({"op":"render","action":"frame","width":160,"time_ms":480,"output":format!("side-{side}.png")});
    render(&mut v, image, revision);
    v.change(json!({"op":"notes","action":"add","text":format!("Review {side}")}));
    let list = v.call(json!({"op":"notes","action":"list"}));
    let note = list["data"]
      .as_array()
      .unwrap()
      .iter()
      .find(|n| n["text"] == format!("Review {side}"))
      .unwrap();
    assert_eq!(note["original_revision"], revision);
  }
  v.change(json!({"op":"edit","action":"return"}));
  assert_eq!(v.state["edit"]["history"]["head"], 3);
  assert_eq!(v.state["edit"]["can_undo"], true);
  assert_eq!(v.timeline()["shots"][2]["start_ms"], 1480);
}

#[test]
#[ignore = "encodes a different color at each cut in a private offscreen project"]
fn frame_aligned_ranges_match_the_full_movie_and_review_at_each_boundary() {
  let (_dir, root, mut v) = fixture();
  let colors = [
    [0, 0, 0],
    [1, 0, 0],
    [0, 1, 0],
    [0, 0, 1],
    [1, 1, 1],
    [1, 0, 1],
  ];
  let mut edits = vec![json!({"action":"track","id":"frames"})];
  for (i, [r, g, b]) in colors.into_iter().enumerate() {
    edits.push(json!({"action":"insert","track":"frames","placement":{
      "id":format!("card-{i}"),"start_ms":i*1000/30,"end_ms":(i+1)*1000/30,
      "source":{"kind":"solid","color":[r,g,b,1]}
    }}));
  }
  v.change(json!({"op":"scene","action":"apply","edits":edits}));
  let timeline = v.timeline();
  let full = render(
    &mut v,
    json!({"op":"render","action":"export","width":160,"hardware":false,"output":"full.mp4"}),
    2,
  );
  let part = render(
    &mut v,
    json!({"op":"render","action":"range","start_ms":66,"end_ms":200,"width":160,"hardware":false,"output":"four.mp4"}),
    2,
  );
  let decode = |id| {
    let row = output(&v, id);
    assert_eq!(row["frame_grid"], "sequence");
    let path = root
      .join("clips/.clip-review/renders")
      .join(row["output"].as_str().unwrap());
    let pixels = Command::new(env::var_os("CLIP_REVIEW_FFMPEG").unwrap_or_else(|| "ffmpeg".into()))
      .args(["-nostdin", "-v", "error", "-i"])
      .arg(path)
      .args([
        "-an",
        "-vf",
        "scale=1:1",
        "-pix_fmt",
        "rgb24",
        "-fps_mode",
        "passthrough",
        "-f",
        "rawvideo",
        "pipe:1",
      ])
      .output()
      .unwrap();
    assert!(pixels.status.success());
    assert_eq!(row["frame_count"], pixels.stdout.len() / 3);
    pixels.stdout
  };
  let a = decode(full);
  let b = decode(part);
  assert_eq!(b.len(), 4 * 3);
  for (i, (&pixel, &source)) in b.iter().zip(&a[6..18]).enumerate() {
    assert!(pixel.abs_diff(source) < 8, "{a:?} vs {b:?}");
    assert!(pixel.abs_diff(colors[2 + i / 3][i % 3] * 255) < 12, "{b:?}");
  }

  v.change(compare(part));
  assert_eq!(v.state["timeline_marks"]["frames"], 4);
  assert_eq!(v.state["timeline_marks"]["last_frame_ms"], 166);
  let check = |v: &Viewer, playhead, sequence, file| {
    let view = &v.state["view"];
    let pair = &view["output_comparison"];
    assert_eq!(v.state["tape_ms"], playhead);
    assert_eq!(pair["status"], "ready", "{pair}");
    assert_eq!(pair["sample_ms"], sequence);
    assert_eq!(pair["file_frame_ms"], file);
    assert_eq!(pair["frame_count"], 4);
    assert_eq!(pair["frame_grid"], "sequence");
    assert_eq!(
      pair["frame_index"],
      [0, 33, 66, 100].iter().position(|t| *t == file).unwrap()
    );
    assert_eq!(pair["file_ms"], playhead - 66);
    assert!(
      view["frame_difference"]["mean_abs_rgb"].as_f64().unwrap() < 8.,
      "{pair}"
    );
  };
  for (at, sample, local) in [
    (66, 66, 0),
    (99, 66, 0),
    (100, 100, 33),
    (132, 100, 33),
    (133, 133, 66),
    (199, 166, 100),
  ] {
    v.change(json!({"op":"seek","tape_ms":at}));
    check(&v, at, sample, local);
  }
  v.change(json!({"op":"transport","action":"step_forward"}));
  assert_eq!(v.state["tape_ms"], 200);
  assert_eq!(v.state["view"]["output_comparison"]["status"], "outside");
  v.change(json!({"op":"transport","action":"step_back"}));
  check(&v, 166, 166, 100);
  v.change(json!({"op":"transport","action":"jog","frames":-3}));
  check(&v, 66, 66, 0);
  v.change(json!({"op":"transport","action":"step_forward"}));
  check(&v, 100, 100, 33);
  v.change(json!({"op":"history","action":"resume","sequence_id":"first"}));
  assert_eq!(v.timeline(), timeline);
}

#[test]
#[ignore = "compares saved frames and ranges in an offscreen viewer"]
fn output_comparison_samples_the_file_on_its_own_clock_and_preserves_the_cut() {
  let (_dir, root, mut v) = fixture();
  let a = render(
    &mut v,
    json!({"op":"render","action":"frame","width":320,"time_ms":160,"view":"framing","output":"sample.png"}),
    1,
  );
  let b = render(
    &mut v,
    json!({"op":"render","action":"range","width":320,"start_ms":250,"end_ms":880,"hardware":false,"output":"mid.mp4"}),
    1,
  );
  v.change(json!({"op":"trim","shots":[{"shot_id":"cutaway","start_ms":400}]}));
  v.change(json!({"op":"seek","tape_ms":750}));
  v.change(json!({"op":"timeline_marks","action":"set","start_ms":240,"end_ms":515}));
  let initial = v.timeline();
  let before = v.state.clone();
  let ready = |v: &Viewer, id: u64, at: u64| {
    let view = &v.state["view"];
    let file = &view["output_comparison"];
    assert_eq!(file["output_id"], id, "{file}");
    assert_eq!(file["status"], "ready", "{file}");
    assert_eq!(file["file_ms"], at);
    let diff = &view["frame_difference"];
    assert!(
      diff["total_pixels"].as_u64().is_some_and(|p| p > 0),
      "{diff}"
    );
    assert!(diff["mean_abs_rgb"].as_f64().unwrap() < 10., "{diff}");
  };
  v.change(json!({"op":"view","viewport_span_ms":1020}));
  let viewport = v.state["view"]["viewport"].clone();
  assert_eq!(v.change(compare(b))["tape_ms"], 750);
  assert_eq!(v.state["view"]["viewport"], viewport);
  ready(&v, b, 500);
  v.change(compare(a));
  ready(&v, a, 0);
  assert_eq!(v.state["view"]["output_comparison"]["sample_ms"], 160);
  assert_eq!(v.state["effects"]["view"], "framing");
  v.change(json!({"op":"seek","tape_ms":161}));
  assert_eq!(v.state["view"]["output_comparison"]["status"], "outside");
  assert!(v.state["view"]["frame_difference"].is_null());
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  let other = v.timeline();
  assert_eq!(v.change(compare(b))["background"], true);
  assert_eq!(v.timeline(), other);
  assert!(v.state["view"]["output_comparison"].is_null());
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  ready(&v, b, 0);
  assert_eq!(v.state["timeline_marks"]["range"], json!(250..880));
  assert_eq!(v.state["timeline_marks"]["frames"], 19);
  assert_eq!(v.state["timeline_marks"]["last_frame_ms"], 850);
  let first = v.state["view"]["frame_difference"].clone();
  v.change(json!({"op":"transport","action":"step_forward"}));
  ready(&v, b, 33);
  v.change(json!({"op":"transport","action":"jog","frames":2}));
  ready(&v, b, 100);
  v.change(json!({"op":"transport","action":"jog","frames":-2}));
  ready(&v, b, 33);
  assert_eq!(v.state["preload"]["used_picture"], true);
  v.change(json!({"op":"transport","action":"step_back"}));
  ready(&v, b, 0);
  v.change(json!({"op":"timeline_marks","action":"go_out"}));
  ready(&v, b, 600);
  v.change(json!({"op":"transport","action":"step_forward"}));
  assert_eq!(v.state["tape_ms"], 880);
  assert_eq!(v.state["view"]["output_comparison"]["status"], "outside");
  v.change(json!({"op":"transport","action":"step_back"}));
  ready(&v, b, 600);
  v.change(json!({"op":"effects","action":"hold","down":true}));
  assert!(v.state["view"]["output_comparison"].is_null());
  v.change(json!({"op":"effects","action":"hold","down":false}));
  ready(&v, b, 600);
  assert!(first["mean_abs_rgb"].as_f64().unwrap() > 0.0, "{first}");
  for t in [249, 250, 282, 283, 316, 450, 850, 879, 880] {
    v.change(json!({"op":"seek","tape_ms":t}));
    if (250..880).contains(&t) {
      ready(&v, b, t - 250);
      let expected = match t {
        250 | 282 => 250,
        879 => 850,
        _ => t,
      };
      assert_eq!(v.state["view"]["output_comparison"]["sample_ms"], expected);
      assert_eq!(v.state["tape_ms"], t);
      if expected == 250 {
        assert_eq!(v.state["view"]["frame_difference"], first);
      }
    } else {
      assert_eq!(v.state["view"]["output_comparison"]["status"], "outside");
      assert!(v.state["view"]["frame_difference"].is_null());
    }
  }
  v.change(json!({"op":"effects","action":"view","view":"program"}));
  assert!(v.state["view"]["output_comparison"].is_null());
  assert_eq!(v.state["edit"]["preview_revision"], 1);
  v.change(compare(b));
  v.change(json!({"op":"seek","tape_ms":450}));
  let baseline = v.state["view"]["frame_difference"].clone();
  v.change(json!({"op":"seek","tape_ms":464}));
  assert_eq!(v.state["tape_ms"], 464);
  assert_eq!(v.state["preload"]["used_picture"], true);
  assert_eq!(v.state["view"]["frame_difference"], baseline);
  // Keep the output intact, then replace the source with another inode.
  // Its bytes are identical, but the old pair is no longer trustworthy.
  let source = root.join("media/sample.mp4");
  fs::rename(&source, root.join("media/saved.mp4")).unwrap();
  fs::copy(root.join("media/saved.mp4"), &source).unwrap();
  v.change(json!({"op":"seek","tape_ms":450}));
  ready(&v, b, 200);
  assert_eq!(v.state["preload"]["used_picture"], false);
  v.change(json!({"op":"seek","tape_ms":483}));
  let files = root.join("clips/.clip-review/renders");
  fs::rename(files.join("mid.mp4"), files.join("moved.mp4")).unwrap();
  v.change(json!({"op":"seek","tape_ms":450}));
  assert_eq!(
    v.state["view"]["output_comparison"]["status"],
    "unavailable"
  );
  assert!(v.state["view"]["frame_difference"].is_null());
  assert_eq!(v.state["preload"]["used_picture"], false);
  v.reject(compare(b));
  fs::write(files.join("mid.mp4"), b"changed").unwrap();
  v.reject(compare(b));
  v.change(preview(b));
  assert!(v.state["view"]["output_comparison"].is_null());
  v.change(json!({"op":"history","action":"resume","sequence_id":"first"}));
  assert_eq!(v.timeline(), initial);
  assert_eq!(v.state["tape_ms"], before["tape_ms"]);
  assert_eq!(v.state["timeline_marks"], before["timeline_marks"]);
  assert_eq!(v.state["edit"]["history"], before["edit"]["history"]);
}

#[test]
#[ignore = "exercises the end of a movie and branches from its saved input"]
fn editing_a_compared_revision_restores_the_sequence_grid() {
  let (_dir, _root, mut v) = fixture();
  let end = v.state["duration_ms"].as_u64().unwrap();
  let key = render(
    &mut v,
    json!({"op":"render","action":"range","width":160,"start_ms":250,"end_ms":end,"hardware":false,"output":"tail.mp4"}),
    1,
  );
  v.change(compare(key));
  v.change(json!({"op":"seek","tape_ms":end}));
  assert_eq!(v.state["view"]["output_comparison"]["status"], "outside");
  assert!(v.state["view"]["frame_difference"].is_null());
  v.change(json!({"op":"seek","tape_ms":250}));
  v.change(json!({"op":"trim","shots":[{"shot_id":"cutaway","start_ms":400}]}));
  assert!(v.state["edit"]["preview_revision"].is_null());
  assert!(v.state["view"]["output_comparison"].is_null());
  assert!(v.state["view"]["frame_difference"].is_null());
  v.change(json!({"op":"timeline_marks","action":"set","start_ms":250,"end_ms":880}));
  assert_eq!(v.state["timeline_marks"]["last_frame_ms"], 866);
  // The fixture's unfiltered native player steps at its recording's
  // 25 fps. Use Framing to test the sequence monitor's 30 fps grid.
  v.change(json!({"op":"effects","action":"view","view":"framing"}));
  v.change(json!({"op":"seek","tape_ms":250}));
  v.change(json!({"op":"transport","action":"step_forward"}));
  assert_eq!(v.state["tape_ms"], 266);
}

#[test]
#[ignore = "checks the displayed revision on an offscreen tab as another edit arrives"]
fn displayed_output_follows_the_branch_decision_without_relabeling_a_draft() {
  let (_dir, _root, mut v) = fixture();
  let state = |v: &Viewer| v.state["edit"]["displayed_revision"].clone();
  let tab = |v: &Viewer| {
    v.call(json!({"op":"project","action":"list"}))["data"]["sequences"]
      .as_array()
      .unwrap()
      .iter()
      .find(|row| row["sequence_id"] == "first")
      .unwrap()["displayed_revision"]
      .clone()
  };
  assert_eq!(
    state(&v),
    json!({"revision":1,"version":null,"edit_starts_branch":false})
  );
  v.change(json!({"op":"edit","action":"save"}));
  let saved = state(&v);
  assert_eq!(saved["revision"], 2);
  assert_eq!(saved["version"], v.state["edit"]["current_version"]);
  assert!(saved["version"].is_number());
  let file = render(
    &mut v,
    json!({"op":"render","action":"frame","width":320,"time_ms":160,"output":"head.png"}),
    2,
  );
  v.change(preview(file));
  assert_eq!(v.state["edit"]["preview_revision"], 2);
  assert_eq!(state(&v), saved);
  assert_eq!(tab(&v), saved);
  let before = v.timeline();
  let edit = json!({"op":"trim","target_sequence":"first","if_revision":2,"shots":[{"shot_id":"cutaway","start_ms":400}]});
  v.change(edit);
  let mut parked = saved.clone();
  parked["edit_starts_branch"] = json!(true);
  assert_eq!(state(&v), parked);
  assert_eq!(v.timeline(), before);
  assert_eq!(v.state["edit"]["history"]["head"], 3);
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  assert_eq!(tab(&v), parked);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  assert_eq!(state(&v), parked);
  v.change(json!({"op":"history","action":"resume","sequence_id":"first"}));
  assert_eq!(v.state["edit"]["history"]["branch"], "main");
  assert_eq!(
    state(&v),
    json!({"revision":3,"version":null,"edit_starts_branch":false})
  );
  assert_eq!(v.state["edit"]["current_version"], saved["version"]);
  v.change(preview(file));
  assert_eq!(state(&v), parked);
  v.change(json!({"op":"trim","shots":[{"shot_id":"cutaway","start_ms":300}]}));
  assert_ne!(v.state["edit"]["history"]["branch"], "main");
  assert_eq!(
    state(&v),
    json!({"revision":4,"version":null,"edit_starts_branch":false})
  );
}
