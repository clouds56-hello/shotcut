//! A deliberate switch has a narrower scope than the native file picker.
//! Exercise both sides through a private socket in a disposable workspace.
use super::*;

#[test]
fn change_project_in_place_and_reject_stale_or_external_opens() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("open-working")?;
  let a = dir.join("first");
  let b = dir.join("second");
  review_demo::create(&a)?;
  review_demo::create(&b)?;
  let first = review_store::WorkingCopy::open(a.join("take.changes"))?;
  let second = review_store::WorkingCopy::open(b.join("take.changes"))?;
  let original = first.status()?;
  let other = second.status()?;
  let workspace = dir.join("private.workspace");
  fs::write(
    &workspace,
    serde_json::to_vec(&json!({
      "working":"first/take.changes", "project":"first/first-light.review", "media_root":"first"
    }))?,
  )?;
  let mut command = Command::new(env!("CARGO_BIN_EXE_clip-review-v2"));
  command.arg("--workspace").arg(&workspace);
  let app = Hidden::launch(command, &dir, 1200, 820, &out)?;
  let before = [documents(&a)?, documents(&b)?];
  let start = app.view()?;
  let open = |folder: &str, token, target| {
    json!({
      "op":"open_working","folder":folder,"working":"take","project":"first-light",
      "token":token,"target":target
    })
  };
  assert_eq!(start["working_id"], json!(original.id));
  assert!(
    app
      .send(open("../second", original.token, other.token))
      .is_err()
  );
  assert!(
    app
      .send(open("second", other.token, original.token))
      .is_err()
  );
  std::os::unix::fs::symlink(&b, dir.join("alias"))?;
  for request in [
    open("alias", original.token, other.token),
    open("second", original.token, original.id),
  ] {
    assert_eq!(app.send(request)?["opening"], true);
    let held = app.wait(|v| v["opening"] == false)?;
    assert!(held["error"].is_string());
    assert_eq!(held["working_id"], start["working_id"]);
    assert_eq!(held["at"], start["at"]);
  }
  app.send(open("second", original.token, other.token))?;
  let v = app.wait(|v| v["opening"] == false && v["ready"] == true)?;
  assert_eq!(v["error"], Value::Null);
  assert_eq!(v["working_id"], json!(other.id));
  assert_eq!(v["project_id"], json!(other.project));
  assert_eq!(v["process_id"], start["process_id"]);
  assert_eq!(v["history_connected"], true);
  assert_eq!(
    app.send(json!({"op":"status"}))?["token"],
    json!(other.token)
  );
  assert_eq!(before, [documents(&a)?, documents(&b)?]);
  let change = app.send(json!({"op":"apply","token":other.token,
    "edits":[{"op":"rename","id":"film","name":"Second cut"}]}))?;
  assert_eq!(first.status()?.token, original.token);
  let changed = second.status()?.token;
  assert_ne!(changed, other.token);
  assert_eq!(change["token"], json!(changed));
  app.wait(|v| v["token"] == json!(changed))?;
  assert!(
    app
      .send(open("first", other.token, original.token))
      .is_err()
  );
  app.send(open("first", changed, original.token))?;
  let back = app.wait(|v| v["opening"] == false && v["ready"] == true)?;
  assert_eq!(back["token"], json!(original.token));
  assert_eq!(back["process_id"], start["process_id"]);
  assert_eq!(second.status()?.token, changed);
  app.quit()
}
