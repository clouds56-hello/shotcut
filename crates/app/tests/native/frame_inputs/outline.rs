use super::*;

fn outline(v: &Value) -> &Value {
  &v["frame_inputs"]["outline"]
}

fn items(v: &Value) -> &[Value] {
  outline(v)["items"].as_array().unwrap()
}

fn branch(v: &Value, row: usize) -> &Value {
  items(v)
    .iter()
    .find(|item| item["row"] == row)
    .expect("branch in outline")
}

fn layer(v: &Value, key: &str) -> usize {
  rows(v)
    .iter()
    .position(|r| r["role"] == "layer" && r["layer"] == key)
    .unwrap()
}

fn visible(v: &Value, row: usize) -> bool {
  v["inspector_rows"]["links"][format!("frame-input-{row}")].is_array()
}

pub(super) fn setup(
  label: &str,
  width: u32,
  height: u32,
) -> Result<(tempfile::TempDir, PathBuf, Hidden)> {
  let temp = tempfile::tempdir()?;
  let dir = temp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_composition(&project)?;
  let out = capture_directory(label)?;
  let app = Hidden::open(&dir, &project, width, height, &out)?;
  Ok((temp, project, app))
}

#[test]
fn inspect_a_nested_film_and_return_to_its_expanded_branch() -> Result<()> {
  let (_tmp, project, app) = setup("frame-branches", 1400, 803)?;
  let docs = documents(&project)?;
  app.send(seek(3, 1))?;
  app.send(json!({"op":"layer_details","scene":"windows","layer":"ne"}))?;
  let root = app.click_control("frame-inputs")?;
  let near = layer(&root, "ne");
  let inner = near + 2;
  assert_eq!(outline(&root)["selected"], near);
  assert_eq!(rows(&root)[near]["id"], "near-view");
  assert_eq!(rows(&root)[inner]["id"], "crossing");
  assert_eq!(branch(&root, near)["folded"], true);
  assert!(!items(&root).iter().any(|r| r["row"] == inner));
  assert!(items(&root).len() <= 8);
  app.capture("direct")?;
  let toggle = format!("frame-fold-{near}");
  let open = app.click_control(&toggle)?;
  assert_eq!(rows(&open), rows(&root));
  assert_eq!(open["at"], root["at"]);
  assert!(open["source"].is_null());
  assert_eq!(branch(&open, near)["folded"], false);
  assert_eq!(branch(&open, layer(&open, "se"))["folded"], true);
  assert_eq!(
    items(&open).len() - items(&root).len(),
    branch(&root, near)["nested"].as_u64().unwrap() as usize
  );
  app.send(json!({"op":"scroll_test","at":[72,173],"delta":-44.}))?;
  let before = app.wait(|v| {
    visible(v, inner)
      && v["frame_inputs"]["offset"]
        .as_f64()
        .is_some_and(|y| y > 10.)
  })?;
  app.capture("expanded")?;
  let inside = app.click_control(&format!("frame-input-{inner}"))?;
  assert_eq!(inside["source"], "crossing");
  assert_eq!(inside["at"], rows(&root)[inner]["at"]);
  assert!(outline(&inside)["selected"].is_null());
  let back = app.click_control("frame-back")?;
  assert_eq!(back["frame_inputs"], before["frame_inputs"]);
  assert_eq!(back["expanded_layer"], root["expanded_layer"]);
  app.send(json!({"op":"preview_layer","owner":"windows","layer":"nw","mode":"hidden"}))?;
  let fewer = app.ready()?;
  let shifted = layer(&fewer, "ne");
  assert!(shifted < near);
  assert_eq!(outline(&fewer)["selected"], shifted);
  assert_eq!(branch(&fewer, shifted)["folded"], false);
  app.send(json!({"op":"reset_preview"}))?;
  let reset = app.ready()?;
  assert_eq!(branch(&reset, near)["folded"], false);
  let all = app.click_control("frame-fold-all")?;
  assert_eq!(items(&all).len(), rows(&all).len());
  let closed = app.click_control("frame-fold-all")?;
  assert_eq!(items(&closed), items(&root));
  // A closed row is still addressable by its complete input index.
  app.send(json!({"op":"inspect_frame_input","row":inner,"id":"crossing","at":closed["frame_inputs"]["at"]}))?;
  assert_eq!(app.ready()?["at"], inside["at"]);
  assert_eq!(items(&app.click_control("frame-back")?), items(&root));
  assert_eq!(docs, documents(&project)?);
  app.quit()
}

pub(super) fn repeat(app: &Hidden) -> Result<()> {
  let start = app.ready()?;
  let t = Time::millis;
  let edited=app.send(json!({"op":"apply","token":start["token"],"edits":[
    {"op":"create","id":"twice","name":"Four views twice","object":{
      "kind":"sequence","size":{"width":1280,"height":720},"frame_duration":t(40),
      "shots":[{"id":"left","shot":"split"},{"id":"right","shot":"split"}]}},
    {"op":"set_transition","id":"twice","placement":"right","transition":{"from":"left","duration":t(1000)}}
  ]}))?;
  app.wait(|v| v["token"] == edited["token"])?;
  app.send(json!({"op":"select_sequence","id":"twice"}))?;
  app.send(seek(2, 1))?;
  Ok(())
}

#[test]
fn separate_the_same_composition_on_both_sides_of_a_transition() -> Result<()> {
  let (_tmp, project, app) = setup("frame-repeat", 860, 560)?;
  repeat(&app)?;
  let t = Time::millis;
  let docs = documents(&project)?;
  let choose = |placement: &str| {
    app.send(json!({"op":"layer_details","scene":"windows","layer":"ne","placement":placement}))
  };
  choose("left")?;
  let root = app.click_control("frame-inputs")?;
  let near = layer(&root, "ne");
  let other = rows(&root)
    .iter()
    .rposition(|r| r["layer"] == "ne")
    .unwrap();
  assert!(other > near);
  assert_eq!(outline(&root)["selected"], near);
  assert_eq!(rows(&root)[near]["at"], json!(t(2000)));
  assert_eq!(rows(&root)[other]["at"], json!(t(500)));
  let both = app.click_control(&format!("frame-fold-{near}"))?;
  assert_eq!(branch(&both, near)["folded"], false);
  assert_eq!(branch(&both, other)["folded"], true);
  choose("right")?;
  let right = app.wait(|v| visible(v, other))?;
  assert_eq!(outline(&right)["selected"], other);
  assert_eq!(branch(&right, other)["folded"], true);
  app.capture("incoming")?;
  app.send(json!({"op":"scroll_test","at":[70,163],"delta":3000.}))?;
  app.wait(|v| !visible(v, other))?;
  app.send(seek(21, 10))?;
  let moved = app.ready()?;
  assert!(!visible(&moved, other));
  assert_eq!(branch(&moved, near)["folded"], false);
  app.press_control("frame-locate")?;
  app.wait(|v| visible(v, other))?;
  let next = app.click_control(&format!("frame-input-{other}"))?;
  assert_eq!(next["source"], "near-view");
  assert_eq!(next["at"], json!(t(600)));
  app.click_control("frame-back")?;
  choose("left")?;
  app.wait(|v| visible(v, near))?;
  let isolated = key(&app, "3")?;
  assert_eq!(branch(&isolated, near)["folded"], false);
  assert_eq!(outline(&isolated)["selected"], near);
  choose("right")?;
  let incoming = app.ready()?;
  assert_eq!(branch(&incoming, near)["folded"], true);
  assert_eq!(rows(&incoming)[near]["at"], json!(t(600)));
  key(&app, "1")?;
  app.send(json!({"op":"play"}))?;
  app.wait(|v| {
    v["playing"] == true
      && v["transition"].is_null()
      && rows(v).first().is_some_and(|r| r["placement"] == "right")
  })?;
  app.send(json!({"op":"pause"}))?;
  let after = app.ready()?;
  assert_eq!(branch(&after, near)["folded"], true);
  assert_eq!(docs, documents(&project)?);
  let named = app.send(json!({"op":"apply","token":after["token"],"edits":[
    {"op":"rename","id":"near-view","name":"A closer view"}
  ]}))?;
  app.wait(|v| v["token"] == named["token"])?;
  let updated = documents(&project)?;
  app.send(seek(2, 1))?;
  let rewound = app.ready()?;
  assert_eq!(branch(&rewound, near)["folded"], false);
  assert_eq!(branch(&rewound, other)["folded"], true);
  assert_eq!(documents(&project)?, updated);
  app.quit()
}

#[test]
fn keep_the_same_visible_input_when_an_earlier_branch_disappears_and_returns() -> Result<()> {
  let (_tmp, project, app) = setup("frame-place", 860, 560)?;
  let docs = documents(&project)?;
  app.send(seek(3, 1))?;
  app.send(json!({"op":"layer_details","scene":"windows","layer":"sw"}))?;
  app.click_control("frame-inputs")?;
  let all = app.click_control("frame-fold-all")?;
  let wide = layer(&all, "sw");
  assert_eq!(rows(&all)[wide]["id"], "wide-view");
  app.press_control("frame-locate")?;
  let centered = app.wait(|v| visible(v, wide - 1) && visible(v, wide + 1))?;
  let y = |v: &Value, index: usize| {
    v["inspector_rows"]["links"][format!("frame-input-{index}")][1]
      .as_f64()
      .expect("row on screen")
  };
  let height = y(&centered, wide);
  app.capture("before")?;
  let open = app.click_control(&format!("frame-input-{wide}"))?;
  assert_eq!(open["source"], "wide-view");
  let visibility =
    |mode: &str| app.send(json!({"op":"preview_layer","owner":"windows","layer":"ne","mode":mode}));
  visibility("hidden")?;
  app.ready()?;
  app.click_control("frame-back")?;
  let back = app.capture_layout("back")?;
  let earlier = layer(&back, "sw");
  assert!(wide > earlier + 5);
  assert_eq!(back["at"], centered["at"]);
  assert_eq!(y(&back, earlier), height);
  visibility("shown")?;
  let restored = app.capture_layout("restored")?;
  assert_eq!(outline(&restored), outline(&centered));
  assert_eq!(y(&restored, wide), height);
  assert_eq!(docs, documents(&project)?);
  app.quit()
}
