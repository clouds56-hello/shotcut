use super::*;

#[test]
#[ignore = "navigates gaps in a zoomed offscreen composition"]
fn scene_gap_links_follow_the_visible_window_and_leave_hidden_inputs_alone() {
  let (_folder, _root, mut v) = fixture();
  let tint = |id: &str, start: u64, hidden: bool| {
    json!({
      "action":"insert","track":"inks","placement":{
        "id":id,"start_ms":start,"end_ms":start+100,
        "surface":{"hidden":hidden},"source":{"kind":"solid","color":[0.,1.,0.,0.3]}
      }
    })
  };
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"inks"},tint("head",0,false),tint("tail",1100,true),
    {"action":"track","id":"empty"}
  ]}));
  let timeline = v.timeline();
  let head = v.state["edit"]["history"]["head"].clone();
  let go = |v: &mut Viewer, t| {
    v.change(json!({"op":"seek","tape_ms":t}));
  };
  let window = |v: &mut Viewer, start| {
    v.change(json!({"op":"view","viewport_start_ms":start,"viewport_span_ms":1000}));
  };
  let button = |control: &str| json!({"op":"test_monitor","control":control});
  let prev = button("scene-gap-prev");
  let next = button("scene-gap-next");

  go(&mut v, 30);
  window(&mut v, 100);
  v.change(next.clone());
  assert_eq!(v.state["tape_ms"], 1100);
  assert_eq!(v.state["view"]["scene_inspector"], "tail");
  go(&mut v, 610);
  window(&mut v, 99);
  v.reject(prev.clone());
  window(&mut v, 101);
  v.reject(next.clone());
  window(&mut v, 100);
  v.change(prev.clone());
  assert_eq!(v.state["tape_ms"], 0);
  assert_eq!(v.state["view"]["scene_inspector"], "head");
  v.change(button("scene-compare"));
  v.change(button("input-alpha"));
  go(&mut v, 530);
  window(&mut v, 100);
  v.change(next);
  assert_eq!(v.state["tape_ms"], 1100);
  assert_eq!(v.state["view"]["layer_comparison"], "inks");
  assert_eq!(v.state["view"]["layer_background"], "alpha");
  assert_eq!(v.timeline(), timeline);
  assert_eq!(v.state["edit"]["history"]["head"], head);
  v.change(json!({"op":"project","action":"focus"}));
}
