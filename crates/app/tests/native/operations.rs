use super::*;

#[test]
fn invalid_view_arguments_keep_their_owner_and_do_not_change_the_window() -> Result<()> {
  let (_tmp, project, app) = fixture("command-routing", 860, 560)?;
  let bytes = documents(&project)?;
  let initial = app.ready()?;
  let commands = app.send(json!({"op":"operations","prefix":"compare"}))?;
  let actions = commands["viewer"].as_array().context("viewer operations")?;
  assert!(actions.contains(&json!("compare_by")));
  assert!(
    actions
      .iter()
      .all(|v| v.as_str().unwrap().starts_with("compare"))
  );
  let available = app.send(json!({"op":"operations"}))?;
  let includes =
    |group: &str, name: &str| available[group].as_array().unwrap().contains(&json!(name));
  assert!(!includes("viewer", "scrub") && includes("viewer", "seek"));
  assert!(includes("agent", "apply") && includes("agent", "motion_path"));
  for (name, hint) in [
    ("prepare_proxies", "start_proxies"),
    ("init", "--project"),
    ("checkout", "--working"),
    ("checkout_delivery", "--working"),
    ("match_movie", "--movie"),
    ("recover_movie", "--movie"),
    ("check_folder", "--source-folder"),
    ("connect_folder", "--source-folder"),
    ("render_frame", "--output"),
    ("render_source", "--output"),
    ("export", "--output"),
  ] {
    assert!(!includes("agent", name));
    let response = call(&app.socket, &serde_json::to_vec(&json!({"op":name}))?)?;
    let error = response.error.context("expected direct call hint")?;
    assert_eq!(error["code"], "viewer_error");
    let message = error["message"].as_str().unwrap();
    assert!(
      message.contains(name) && message.contains(hint),
      "{message}"
    );
  }
  assert!(includes("viewer", "motion_point") && includes("viewer", "start_proxies"));
  assert!(includes("edits", "set_lens") && includes("edits", "set_camera"));
  for name in available["viewer"].as_array().unwrap() {
    assert!(!includes("agent", name.as_str().unwrap()));
  }
  let problem = |raw: &[u8]| -> Result<Value> {
    let response = call(&app.socket, raw)?;
    ensure!(!response.ok && response.data.is_none());
    let error = response.error.context("error")?;
    assert_eq!(error["code"], "invalid_request");
    assert_eq!(app.send(json!({"op":"view"}))?["at"], initial["at"]);
    Ok(error)
  };
  let check = |command: Value, fragments: &[&str]| -> Result<()> {
    let error = problem(&serde_json::to_vec(&command)?)?;
    let message = error["message"].as_str().context("error text")?;
    ensure!(message.chars().count() < 320, "unexpected operation list");
    for part in fragments {
      ensure!(message.contains(part), "expected {part:?} in {message}");
    }
    Ok(())
  };
  check(
    json!({"op":"compare_by","mode":"shot"}),
    &["compare_by", "mode", "placement", "timeline"],
  )?;
  check(json!({"op":"compare_by"}), &["compare_by", "mode"])?;
  check(json!({"op":"guides","visible":"yes"}), &["guides", "bool"])?;
  check(json!({"op":"view","phase":4}), &["view", "phase"])?;
  check(
    json!({"op":"motion_point","uv":[0.5],"layer":"sky","scene":"view"}),
    &["motion_point", "2"],
  )?;
  check(
    json!({"op":"compare_verse"}),
    &["compare_verse", "operations"],
  )?;
  check(json!({"op":"object","id":false}), &["object", "string"])?;
  check(
    json!({"op":"seek","at":1.25}),
    &["seek", "time", "ticks", "scale"],
  )?;
  check(
    json!({"op":"scrub","at":{"ticks":1,"scale":8}}),
    &["scrub", "operations"],
  )?;
  check(
    json!({"op":"seek","at":{"ticks":1,"scale":8},"scrubbing":true}),
    &["seek", "scrubbing"],
  )?;
  check(
    json!({"op":"apply","token":initial["token"],"edits":[
      {"op":"remove","id":"sample"},{"op":"invent"}
    ]}),
    &["apply.edits[1]", "invent"],
  )?;
  check(
    json!({"op":"apply","token":initial["token"],"edits":[
      {"op":"set_lens","unused":1}
    ]}),
    &["apply.edits[0]", "set_lens"],
  )?;
  check(
    json!({"op":"operations","prefix":23}),
    &["operations", "string"],
  )?;
  problem(br#"{"op":"compare_by","mode":"timeline","op":"view"}"#)?;
  problem(br#"{"op":"view","op":"history"}"#)?;
  assert!(
    app
      .send(json!({"op":"prepare_proxies","token":initial["token"],"ids":[]}))
      .is_err()
  );
  assert!(app.send(json!({"op":"history"}))?["revisions"].is_array());
  let after = app.ready()?;
  for key in [
    "token",
    "at",
    "source",
    "sequence",
    "mode",
    "alignment",
    "sides",
    "working_id",
  ] {
    assert_eq!(initial[key], after[key], "{key}");
  }
  assert_eq!(documents(&project)?, bytes);
  app.quit()
}
