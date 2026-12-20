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
  let earlier = run(json!({"op":"find_sources","query":"art","revision":revision}));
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
