use super::*;

fn click(v: &mut Viewer, name: &str) {
  v.change(json!({"op":"test_monitor","control":name}));
}

fn ink_in_inspector(v: &Viewer, expected: [u8; 3], absent: [u8; 3]) {
  let panel = v.state["view"]["panel_widths"]["inspector"]
    .as_u64()
    .unwrap() as u32;
  let mut counts = [0; 2];
  // The V1 test pattern can contain individual pixels of any primary
  // color. Count rows containing a solid swatch rather than isolated dots.
  for _ in 0..16 {
    let frame = v.capture();
    let pitch = frame.width() as usize * 3;
    let left = pitch - panel as usize * 3;
    counts = [expected, absent].map(|color| {
      let stripe = color.repeat(16);
      frame
        .as_raw()
        .chunks_exact(pitch)
        .filter(|line| {
          line[left..]
            .windows(stripe.len())
            .step_by(3)
            .any(|p| p == stripe)
        })
        .count()
    });
    if counts[0] >= 8 && counts[1] == 0 {
      return;
    }
    std::thread::sleep(Duration::from_millis(20))
  }
  panic!(
    "Unexpected stack thumbnails for {expected:?} and {absent:?} with stripe counts {counts:?}"
  );
}

#[test]
#[ignore = "uses private native controls and reads the paused Inspector from the scene"]
fn expanded_list_compares_current_inputs_and_follows_a_cut_without_writing() {
  let (_folder, _root, mut v) = fixture();
  let swatch = |id: &str, start: u64, end: u64, color: [u8; 4]| {
    json!({
      "id":id,"start_ms":start,"end_ms":end,"source":{"kind":"solid","color":color}
    })
  };
  let mut tracks = vec![json!({"id":"ink","placements":[
    swatch("early",0,400,[1,0,0,1]),swatch("late",400,740,[0,1,0,1])
  ]})];
  for n in 3..=10 {
    tracks.push(
      json!({"id":format!("track-{n}"),"hidden":n==3,"placements":[
        swatch(&format!("wash-{n}"),0,1200,if n==3 {[0,0,1,1]}else{[0,0,0,1]})
      ]}),
    );
  }
  v.change(
    json!({"op":"scene","action":"apply","edits":[{"action":"replace","scene":{"tracks":tracks}}]}),
  );
  v.change(json!({"op":"view","media_pool":false,"inspector":true,"inspector_width":250}));
  v.change(json!({"op":"seek","tape_ms":399}));
  click(&mut v, "scene-open");
  let scene = json!({"op":"scene","action":"list"});
  let edit = v.call(scene.clone())["data"].clone();
  let head = v.state["edit"]["history"]["head"].clone();
  click(&mut v, "scene-stack-size");
  assert_eq!(v.state["view"]["scene_stack_expanded"], true);
  assert_eq!(v.state["view"]["timeline_collapsed"], false);
  ink_in_inspector(&v, [255, 0, 0], [0, 255, 0]);
  ink_in_inspector(&v, [0, 0, 255], [0, 255, 0]);
  click(&mut v, "scene-picture-v2");
  assert_eq!(v.state["view"]["layer_comparison"], "ink");
  assert_eq!(v.state["view"]["scene_inspector"], "early");
  assert_eq!(v.state["tape_ms"], 399);
  v.change(json!({"op":"seek","tape_ms":400}));
  assert_eq!(v.state["view"]["scene_inspector"], "late");
  ink_in_inspector(&v, [0, 255, 0], [255, 0, 0]);
  click(&mut v, "scene-selected-eye");
  assert_eq!(
    v.state["view"]["preview_visibility"]["placements"]["late"],
    false
  );
  ink_in_inspector(&v, [0, 255, 0], [255, 0, 0]);
  click(&mut v, "scene-selected-eye");
  // A visibility check returns to a single Program view. Reopen the input
  // comparison to verify its gap has no stale thumbnail or edit target.
  assert_eq!(v.state["view"]["layer_comparison"], Value::Null);
  click(&mut v, "scene-picture-v2");
  assert_eq!(v.state["view"]["layer_comparison"], "ink");
  v.change(json!({"op":"seek","tape_ms":740}));
  assert_eq!(v.state["view"]["scene_inspector"], Value::Null);
  ink_in_inspector(&v, [0, 0, 255], [0, 255, 0]);
  v.reject(json!({"op":"test_monitor","control":"scene-picture-v2"}));
  click(&mut v, "scene-picture-v1");
  assert_eq!(v.state["view"]["layer_comparison"], "primary");
  click(&mut v, "scene-picture-v1");
  assert_eq!(v.state["view"]["layer_comparison"], Value::Null);
  assert_eq!(v.state["view"]["scene_stack_expanded"], true);
  click(&mut v, "scene-index");
  v.reject(json!({"op":"test_monitor","control":"scene-picture-v3"}));
  click(&mut v, "scene-index");
  click(&mut v, "scene-first");
  assert_eq!(v.state["view"]["scene_stack_expanded"], false);
  assert_eq!(v.state["view"]["scene_inspector"], "wash-10");
  click(&mut v, "scene-stack-size");
  click(&mut v, "scene-camera");
  assert_eq!(v.state["view"]["scene_stack_expanded"], false);
  assert_eq!(v.state["view"]["scene_inspector"], "camera");
  assert_eq!(v.state["edit"]["history"]["head"], head);
  assert_eq!(v.call(scene)["data"], edit);
}
