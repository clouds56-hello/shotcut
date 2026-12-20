use super::*;

#[test]
#[ignore = "verifies that local observation never rewrites sequence files"]
fn observer_workspace_reopens_each_sequence_without_creating_a_draft() {
  let (_dir, root) = fixture();
  let mut v = Viewer::launch_with(&root, ARGS);
  let before = documents(&root);
  v.change(json!({"op":"seek","tape_ms":425}));
  v.change(json!({"op":"view","perspective":"canvas","observer":{"zoom":1.75,"pan":[0.15,-0.1]},"timeline_mode":"shots"}));
  v.change(sequence("second"));
  v.change(json!({"op":"view","perspective":"scene","observer":{"yaw_deg":-80,"pitch_deg":42,"inset_position":[0.125,0.75],"camera_inset":false,"guides":false,"spread":true},"timeline_mode":"shot"}));
  v.change(json!({"op":"seek","tape_ms":222}));
  v.change(json!({"op":"media_pool","action":"shot_inputs"}));
  let mut saved = snapshot(&v);
  assert_eq!(
    saved["workspace"]["sequence_views"]["first"]["perspective"],
    "canvas"
  );
  let mut v = reopen(v, &root, &saved, ARGS);
  assert_eq!(v.state["sequence_id"], "second");
  assert_eq!(v.state["tape_ms"], 222);
  assert_eq!(v.state["view"]["timeline_mode"], "shot");
  assert_eq!(v.state["view"]["storyboard"]["inputs_only"], true);
  assert_eq!(v.state["view"]["timeline_collapsed"], false);
  let obs = &v.state["view"]["observer"];
  assert_eq!(obs["displayed"]["lens"]["perspective"], "scene");
  assert_eq!(obs["displayed"]["lens"]["yaw_deg"], -80.0);
  assert_eq!(obs["spread"], true);
  assert_eq!(obs["camera_inset"], false);
  assert_eq!(obs["inset_position"], json!([0.125, 0.75]));
  assert_eq!(obs["guides"], false);
  v.change(sequence("first"));
  assert_eq!(v.state["tape_ms"], 425);
  assert_eq!(v.state["view"]["perspective"], "canvas");
  assert_eq!(v.state["view"]["observer"]["zoom"], 1.75);
  assert_eq!(
    v.state["view"]["observer"]["inset_position"],
    json!([1.0, 1.0])
  );
  assert_eq!(v.state["view"]["timeline_mode"], "shots");
  let hold = |down| json!({"op":"effects","action":"hold","down":down});
  v.change(hold(true));
  assert!(v.state["view"]["observer"].is_null());
  v.change(hold(false));
  assert_eq!(v.state["view"]["perspective"], "canvas");
  assert_eq!(v.state["edit"]["draft_sequences"], json!([]));
  assert!(
    documents(&root) == before,
    "Navigating modified a project document"
  );
  saved["workspace"]
    .as_object_mut()
    .unwrap()
    .remove("sequence_views");
  let v = reopen(v, &root, &saved, ARGS);
  assert_eq!(v.state["view"]["timeline_mode"], "tracks");
  assert_eq!(v.state["view"]["perspective"], "camera");
  assert_eq!(v.state["edit"]["draft_sequences"], json!([]));
  assert!(
    documents(&root) == before,
    "Reopening an earlier session modified a project document"
  );
}
