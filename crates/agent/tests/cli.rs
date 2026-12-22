use serde_json::{Value, json};
use std::{
  fs,
  io::Write,
  process::{Command, Stdio},
};
use tempfile::TempDir;

fn call(dir: &TempDir, request: Value) -> Value {
  let mut command = Command::new(env!("CARGO_BIN_EXE_review-agent"));
  let mut child = command
    .current_dir(dir)
    .args(["--project", "film.review", "--working", "cut.changes"])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .spawn()
    .unwrap();
  child
    .stdin
    .take()
    .unwrap()
    .write_all(request.to_string().as_bytes())
    .unwrap();
  let result = child.wait_with_output().unwrap();
  let reply: Value = serde_json::from_slice(&result.stdout).unwrap();
  assert_eq!(result.status.success(), reply["ok"], "{request}: {reply}");
  reply
}

#[test]
fn a_script_can_edit_publish_compare_and_restore_across_processes() {
  let dir = tempfile::tempdir().unwrap();
  let run = |request: Value| {
    let reply = call(&dir, request.clone());
    assert_eq!(reply["ok"], true, "{request}: {reply}");
    reply["data"].clone()
  };
  let base = run(json!({"op":"init"}))["branches"]["main"].clone();
  let initial = run(json!({"op":"checkout","revision":base}));
  let edit = run(json!({"op":"apply","token":initial["token"],"edits":[
    {"op":"create","id":"image","name":"Art","object":{"kind":"media","path":"art.png","media":{"kind":"image","size":{"width":80,"height":40}}}},
    {"op":"create","id":"shot","name":"Detail","object":{"kind":"shot","source":"image","size":{"width":80,"height":40},"duration":{"ticks":1,"scale":1}}},
    {"op":"create","id":"film","name":"Cut","object":{"kind":"sequence","size":{"width":80,"height":40},"frame_duration":{"ticks":1,"scale":24},"shots":[{"id":"a","shot":"shot"}]}}
  ]}));
  let publish =
    run(json!({"op":"publish","token":edit["token"],"branch":"main","message":"Opening shot"}));
  let revision = &publish["base"];
  run(json!({"op":"checkpoint","name":"approved","revision":revision}));
  assert_eq!(
    run(json!({"op":"history"}))["checkpoints"]["approved"],
    *revision
  );
  let change = run(json!({"op":"apply","token":publish["token"],"edits":[
    {"op":"set_camera","id":"shot","camera":{"zoom":3.0}}
  ]}));
  let stale = call(&dir, json!({"op":"undo","token":publish["token"]}));
  assert_eq!(stale["error"]["code"], "stale_working_copy");
  assert_eq!(stale["error"]["current"], change["token"]);
  let bytes = || fs::read(dir.path().join("cut.changes")).unwrap();
  let before = bytes();
  let at = json!({"ticks":3,"scale":4});
  assert_eq!(
    run(json!({"op":"frame","sequence":"film","at":at}))["picture"]["camera"]["zoom"],
    3.0
  );
  assert_eq!(
    run(json!({"op":"frame","sequence":"film","at":at,"revision":revision}))["picture"]["camera"]["zoom"],
    1.0
  );
  assert_eq!(
    run(json!({"op":"diff","revision":revision}))[0]["id"],
    "shot"
  );
  assert_eq!(run(json!({"op":"uses","id":"image"})), json!(["shot"]));
  let results = run(json!({"op":"find_sources","query":"ART.PnG"}));
  assert_eq!(results["from"]["token"], change["token"]);
  assert_eq!(results["items"][0]["id"], "image");
  let matching = run(json!({"op":"find_sources","query":"art","revision":revision}));
  assert_eq!(matching["total"], 2);
  assert_eq!(matching["items"][1]["scope"], "shots");
  assert_eq!(matching["items"][1]["source"], "image");
  let earlier =
    run(json!({"op":"find_sources","query":"art","filter":{"scope":"assets"},"revision":revision}));
  assert_eq!(earlier["from"]["revision"], *revision);
  assert_eq!(earlier["items"], results["items"]);
  assert!(
    run(json!({"op":"find_sources","query":"art","revision":base}))["items"]
      .as_array()
      .unwrap()
      .is_empty()
  );
  let occurrences = run(json!({"op":"occurrences","id":"image","revision":revision}));
  assert_eq!(occurrences, run(json!({"op":"occurrences","id":"image"})));
  assert_eq!(occurrences[0]["placement"], "a");
  assert_eq!(occurrences[0].get("input_window"), Some(&Value::Null));
  assert_eq!(occurrences[0]["sequence"], "film");
  assert_eq!(occurrences[0]["offset"], json!({"ticks":0,"scale":1}));
  assert_eq!(
    run(json!({"op":"events","after":2}))[0]["changed"],
    json!(["shot"])
  );
  assert_eq!(before, bytes());
  let restored =
    run(json!({"op":"restore","token":change["token"],"revision":revision,"objects":["shot"]}));
  assert_eq!(restored["dirty"], false);
  let undone = run(json!({"op":"undo","token":restored["token"]}));
  assert_eq!(undone["dirty"], true);
  let redone = run(json!({"op":"redo","token":undone["token"]}));
  assert_eq!(redone["dirty"], false);
}

#[test]
fn invalid_requests_do_not_open_or_create_files() {
  let dir = tempfile::tempdir().unwrap();
  for request in [
    json!({"op":"unexpected"}),
    json!({"op":"init","reset":true}),
    json!({"op":"apply","edits":[]}),
  ] {
    assert_eq!(call(&dir, request)["error"]["code"], "invalid_request");
  }
  assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn inspect_motion_and_camera_history_without_loading_a_media_file() {
  let dir = tempfile::tempdir().unwrap();
  let run = |request: Value| {
    let reply = call(&dir, request);
    assert_eq!(reply["ok"], true, "{reply}");
    reply["data"].clone()
  };
  let base = run(json!({"op":"init"}))["branches"]["main"].clone();
  let initial = run(json!({"op":"checkout","revision":base}));
  let t = |seconds: u32| json!({"ticks":seconds,"scale":1});
  let size = json!({"width":320,"height":180});
  let span = json!({"start":t(0),"duration":t(2)});
  let setup = run(json!({"op":"apply","token":initial["token"],"edits":[
    {"op":"create","id":"drawing","name":"Drawing","object":{"kind":"media","path":"absent.png","media":{"kind":"image","size":size}}},
    {"op":"create","id":"stage","name":"Stage","object":{"kind":"scene_2d","duration":t(2),"size":size,"layers":[
      {"id":"sled","source":"drawing","span":span,"transform":{"x":-10,"width":50,"height":18}},
      {"id":"flag","source":"drawing","span":span,"transform":{"x":-20,"width":12,"height":9}}
    ]}},
    {"op":"create","id":"take","name":"Close","object":{"kind":"shot","size":size,"source":"stage","duration":t(2)}},
    {"op":"create","id":"cut","name":"Film","object":{"kind":"sequence","size":size,"frame_duration":{"ticks":1,"scale":24},"shots":[{"id":"slide","shot":"take"}]}}
  ]}));
  let first =
    run(json!({"op":"publish","token":setup["token"],"branch":"main","message":"Stage the sled"}));
  let read = || run(json!({"op":"pose","scene":"stage","at":t(1)}));
  let original = read();
  let driven = run(json!({"op":"apply","token":first["token"],"edits":[
    {"op":"create","id":"move","name":"Downhill","object":{"kind":"animation","duration":t(2),"channels":[
      {"target":"root","property":"x","keys":[{"at":t(0),"value":0},{"at":t(2),"value":140}]}
    ]}},
    {"op":"set_rig","id":"stage","rig":{
      "bindings":[{"id":"run","motion":{"kind":"asset","id":"move"},"span":span,"targets":{"root":"sled"}}],
      "constraints":[{"kind":"parent","layer":"flag","target":{"layer":"sled"}}]
    }},
    {"op":"set_motion","id":"stage","layer":"flag","motion":{"kind":"inline","animation":{"duration":t(2),"channels":[
      {"property":"y","keys":[{"at":t(1),"value":-26}]}
    ]}}},
    {"op":"set_tracking","id":"take","tracking":{"target":{"layer":"flag"}}}
  ]}));
  let changed = read();
  assert_eq!(changed["layers"][1]["world"]["x"], 40.);
  assert_eq!(changed["layers"][1]["world"]["y"], -26.);
  assert_eq!(
    run(json!({"op":"pose","scene":"stage","at":t(1),"revision":first["base"]})),
    original
  );
  let picture = run(json!({"op":"frame","sequence":"cut","at":t(1)}))["picture"].clone();
  assert_eq!(picture["camera"]["x"], 40.);
  assert_eq!(picture["target"], json!([40., -26., 0.]));
  let movement = run(json!({"op":"occurrences","id":"move"}));
  assert_eq!(movement[0]["binding"], "run");
  assert_eq!(
    movement[0]["input_window"],
    json!({
      "start":t(0), "end":t(2), "includes_end":false
    })
  );
  let data = || fs::read(dir.path().join("cut.changes")).unwrap();
  let unmodified = data();
  let lookup = run(json!({"op":"scene_parts","scene":"stage"}));
  assert_eq!(lookup["from"]["token"], driven["token"]);
  assert_eq!(lookup["parts"][0]["descendants"], 1);
  assert_eq!(lookup["parts"][1]["layer"], "flag");
  assert_eq!(lookup["parts"][1]["parent"], "sled");
  assert_eq!(lookup["bindings"][0]["targets"]["root"], "sled");
  assert_eq!(lookup["bindings"][0]["animation"], "move");
  let member_tracks =
    run(json!({"op":"scene_tracks","scene":"stage","sequence":"cut","branch":"sled"}));
  assert_eq!(member_tracks["branch"], "sled");
  assert_eq!(member_tracks["layers"].as_array().unwrap().len(), 2);
  assert_eq!(member_tracks["routes"][0]["placement"], "slide");
  let plain = run(json!({"op":"scene_parts","scene":"stage","revision":first["base"]}));
  assert_eq!(plain["from"]["revision"], first["base"]);
  assert_eq!(plain["parts"][0]["layer"], "flag");
  assert!(plain["parts"][0]["parent"].is_null());
  assert_eq!(plain["bindings"], json!([]));
  let mut query = json!({"op":"motion_path","scope":{"kind":"placement","sequence":"cut","placement":"slide"},"at":t(1),"samples":2});
  let answer = run(query.clone());
  let path = &answer["path"];
  assert_eq!(path["samples"].as_array().unwrap().len(), 3);
  assert_eq!(path["target"]["layer"], "flag");
  let marked = &path["samples"][1];
  assert_eq!(marked["at"], t(1));
  assert_eq!(marked["point"]["world"], picture["target"]);
  assert_eq!(marked["point"]["gate"], json!([0.5, 0.5]));
  assert_eq!(marked["camera"], picture["camera"]);
  assert!(marked["eye"].is_null());
  query["target"] = json!({"layer":"flag"});
  query["revision"] = first["base"].clone();
  let earlier = run(query.clone());
  assert_ne!(answer["from"], earlier["from"]);
  assert_eq!(
    earlier["path"]["samples"][1]["point"]["world"],
    json!([-20., 0., 0.])
  );
  query["target"]["layer"] = json!("missing");
  assert_eq!(call(&dir, query)["ok"], false);
  assert_eq!(data(), unmodified);
  let conflict = call(
    &dir,
    json!({"op":"apply","token":driven["token"],"edits":[
      {"op":"set_tracking","id":"take","tracking":null},
      {"op":"set_rig","id":"stage","rig":{"constraints":[
        {"kind":"follow","layer":"sled","target":{"layer":"flag"}},
        {"kind":"parent","layer":"flag","target":{"layer":"sled"}}
      ]}}
    ]}),
  );
  assert_eq!(conflict["ok"], false);
  assert!(conflict.to_string().contains("rig cycle"));
  assert_eq!(data(), unmodified);
  assert_eq!(read(), changed);
  let undo = run(json!({"op":"undo","token":driven["token"]}));
  assert_eq!(read(), original);
  let redo = run(json!({"op":"redo","token":undo["token"]}));
  assert_eq!(read(), changed);
  let second =
    run(json!({"op":"publish","token":redo["token"],"branch":"main","message":"Follow the flag"}));
  assert_eq!(
    run(json!({"op":"pose","scene":"stage","at":t(1),"revision":second["base"]})),
    changed
  );
}

#[test]
fn a_clock_edit_matches_the_held_source_in_both_directions_and_rejects_a_bad_endpoint() {
  let dir = tempfile::tempdir().unwrap();
  let run = |request: Value| {
    let reply = call(&dir, request.clone());
    assert_eq!(reply["ok"], true, "{request}: {reply}");
    reply["data"].clone()
  };
  let t = review_core::Time::millis;
  let base = run(json!({"op":"init"}))["branches"]["main"].clone();
  let copy = run(json!({"op":"checkout","revision":base}));
  let size = json!({"width":1280,"height":720});
  let setup = run(json!({"op":"apply","token":copy["token"],"edits":[
    {"op":"create","id":"pass","name":"Last run","object":{"kind":"media","path":"ride.mp4",
      "media":{"kind":"video","duration":t(5000),"has_audio":true,"size":size}}},
    {"op":"create","id":"turn","name":"Turn","object":{"kind":"shot","source":"pass","offset":t(500),"size":size,"duration":t(4000)}},
    {"op":"create","id":"film","name":"Ski","object":{"kind":"sequence","size":size,"frame_duration":t(40),
      "shots":[{"id":"follow","shot":"turn"}]}}
  ]}));
  let saved = run(
    json!({"op":"publish","token":setup["token"],"branch":"main","message":"Follow the skier"}),
  );
  let curve = json!([{"at":t(0),"input":t(0)},{"at":t(1000),"input":t(2000),"speed":0},
    {"at":t(2000),"input":t(2000),"speed":0},{"at":t(4000),"input":t(4000)}]);
  let work = run(
    json!({"op":"apply","token":saved["token"],"edits":[{"op":"set_time_map","id":"turn","time_map":curve}]}),
  );
  let timing = run(json!({"op":"input_timing","id":"turn","at":t(1500)}));
  assert_eq!(timing["holding"], true);
  assert_eq!(timing["input"], json!(t(2500)));
  assert_eq!(
    timing["interval"],
    json!({"start":t(1000),"duration":t(1000)})
  );
  let previous =
    run(json!({"op":"input_timing","id":"turn","at":t(1500),"revision":saved["base"]}));
  assert_eq!(previous["input"], json!(t(2000)));
  assert_eq!(previous["speed"], 1.);
  let hit = run(json!({"op":"locate_source","id":"pass","at":t(2500)}));
  assert_eq!(hit[0]["at"], json!(t(1000)));
  assert_eq!(hit[0]["placement"], "follow");
  let history =
    run(json!({"op":"locate_source","id":"pass","at":t(2500),"revision":saved["base"]}));
  assert_eq!(history[0]["at"], json!(t(2000)));
  let bytes = || fs::read(dir.path().join("cut.changes")).unwrap();
  let original = bytes();
  let rejected = call(
    &dir,
    json!({"op":"apply","token":work["token"],"edits":[
      {"op":"rename","id":"film","name":"Invalid"},
      {"op":"set_time_map","id":"turn","time_map":[{"at":t(0),"input":t(0)},{"at":t(4000),"input":t(5000)}]}
    ]}),
  );
  assert_eq!(rejected["ok"], false);
  assert!(bytes() == original);
  run(
    json!({"op":"apply","token":work["token"],"edits":[{"op":"set_time_map","id":"turn","time_map":[]}]}),
  );
  assert_eq!(
    run(json!({"op":"input_timing","id":"turn","at":t(1500)})),
    previous
  );
}

#[test]
fn discovering_operations_and_correcting_a_typo_need_no_project() {
  let dir = tempfile::tempdir().unwrap();
  let output = Command::new(env!("CARGO_BIN_EXE_review-agent"))
    .current_dir(&dir)
    .arg(r#"{"op":"operations","prefix":"set_lens"}"#)
    .output()
    .unwrap();
  assert!(output.status.success());
  let response: Value = serde_json::from_slice(&output.stdout).unwrap();
  assert_eq!(
    response["data"],
    json!({"agent":[],"viewer":[],"edits":["set_lens"]})
  );
  let error = call(&dir, json!({"op":"set_len"}))["error"].clone();
  assert_eq!(error["code"], "invalid_request");
  assert!(error["message"].as_str().unwrap().contains("operations"));
  let names = call(&dir, json!({"op":"operations","prefix":"appl"}))["data"].clone();
  assert!(names["agent"].as_array().unwrap().contains(&json!("apply")));
  assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}
