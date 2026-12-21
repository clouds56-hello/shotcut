use super::*;

#[test]
fn find_notes_and_same_named_files_without_redirecting_preview() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  for (folder, src) in [("Card A", "sky.png"), ("Card B", "cabin.png")] {
    fs::create_dir(project.join(folder))?;
    for n in 1..=3 {
      fs::copy(
        project.join(src),
        project.join(format!("{folder}/Take{n}.png")),
      )?;
    }
  }
  let history = project.join("first-light.review");
  let working = project.join("take.changes");
  let out = capture_directory("find")?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  let text = |text: &str| app.send(json!({"op":"text_test","text":text}));
  let click = |x: u32, y: u32| app.send(json!({"op":"pointer_test","from":[x,y]}));
  let start = app.ready()?;
  let imported = app.send(json!({"op":"import","token":start["token"],"items":[
    {"id":"left","name":"Same shot","path":"Card A/Take1.png"},
    {"id":"right","name":"Same shot","path":"Card B/Take1.png"}
  ]}))?;
  app.wait(|v| v["token"] == imported["token"])?;
  let word = "\u{6ed1}\u{96ea}";
  let many: Vec<_>=(1..=81).map(|i|json!({"op":"create","id":format!("note-{i:03}"),"name":format!("Turn {i:03}"),"object":{
    "kind":"clip","source":"right","span":{"start":{"ticks":0,"scale":1},"duration":{"ticks":2,"scale":1}},
    "moments":[{"at":{"ticks":1,"scale":1},"text":format!("{word} {i:03}")}]
  }})).collect();
  let add = app.send(json!({"op":"apply","token":imported["token"],"edits":many}))?;
  app.wait(|v| v["token"] == add["token"])?;
  app.send(seek(4, 1))?;
  let parked = app.ready()?;
  let bytes = || -> Result<_> { Ok((fs::read(&history)?, fs::read(&working)?)) };
  let before = bytes()?;
  key("cmd-f")?;
  for k in ["1", "2", "3", "b", "space", "right", "l", "m"] {
    key(k)?;
  }
  let still = app.view()?;
  for k in [
    "at",
    "mode",
    "sides",
    "muted",
    "playing",
    "source",
    "placement",
  ] {
    assert_eq!(still[k], parked[k], "unexpected change on {k}");
  }
  text("Take1.png")?;
  let pair = app.wait(|v| v["library_size"] == 2)?;
  assert_eq!(pair["library_counts"]["assets"], 2);
  assert_eq!(pair["library_totals"], parked["library_counts"]);
  assert_eq!(pair["library_totals"]["assets"], 11);
  app.capture("two-cards")?;
  key("cmd-a")?;
  text("b/Take1 same")?;
  app.wait(|v| v["library_size"] == 1)?;
  click(90, 164)?;
  let item = app.ready()?;
  assert_eq!(item["source"], "right");
  assert_eq!(item["sequence_at"], parked["sequence_at"]);
  key("escape")?;
  let clear = app.view()?;
  assert_eq!(clear["library_size"], 11);
  assert_eq!(clear["library_counts"], clear["library_totals"]);
  assert_eq!(clear["source"], "right");
  app.press_control("scope-clips")?;
  app.send(json!({"op":"scroll_test","at":[80,275],"delta":-8500.0}))?;
  let end = app.wait(|v| v["library_end"] == 82 && v["pending"] == 0)?;
  key("cmd-f")?;
  app.send(json!({"op":"text_test","text":"huaxue","marked":true}))?;
  assert_eq!(app.view()?["library_size"], 82);
  text(&format!("{word} 038"))?;
  app.wait(|v| v["library_size"] == 1)?;
  app.capture("unicode")?;
  key("escape")?;
  let restored = app.wait(|v| v["library_end"] == 82)?;
  assert_eq!(restored["library_start"], end["library_start"]);
  key("cmd-f")?;
  text("RIDGE tree line")?;
  key("enter")?;
  let hit = app.wait(|v| v["library_size"] == 1 && v["find_open"] == false)?;
  assert_eq!(hit["source"], "right");
  click(90, 163)?;
  let note = app.ready()?;
  assert_eq!(note["source"], "summit");
  assert_eq!(note["at"], json!({"ticks":19,"scale":10}));
  app.capture("moment")?;
  app.send(json!({"op":"media_panel","open":true}))?;
  app.wait(|v| v["media_files"]["available"] == 6)?;
  key("cmd-f")?;
  text("Card B/")?;
  let b_files = app.wait(|v| {
    v["media_files"]["available"] == 2 && v["file_tiles"] == 2 && v["file_tiles_pending"] == 0
  })?;
  assert_eq!(
    b_files["media_files"]["totals"],
    json!({"available":6,"issues":0,"linked":10})
  );
  assert_eq!(b_files["media_files"]["linked"], 1);
  app.capture("new-path")?;
  click(251, 572)?;
  let picked = app.view()?;
  assert_eq!(picked["media_files"]["selected"], 2, "{picked}");
  key("cmd-f")?;
  text("card A/")?;
  let hidden = app.wait(|v| v["media_files"]["outside_filter"] == 2)?;
  assert_eq!(hidden["source"], "summit");
  assert_eq!(
    hidden["media_files"]["totals"],
    b_files["media_files"]["totals"]
  );
  app.capture("other-folder")?;
  key("escape")?;
  assert_eq!(app.view()?["media_files"]["selected"], 2);
  key("escape")?;
  let back = app.ready()?;
  assert_eq!(back["library_query"], "RIDGE tree line");
  assert_eq!(back["at"], note["at"]);
  assert_eq!(bytes()?, before);
  let edit=app.send(json!({"op":"apply","token":add["token"],"edits":[{"op":"rename","id":"left","name":"New angle"}]}))?;
  let updated = app.wait(|v| v["token"] == edit["token"])?;
  for k in [
    "source",
    "at",
    "scope",
    "library_query",
    "library_size",
    "sequence_at",
  ] {
    assert_eq!(back[k], updated[k], "unrelated edit changed {k}");
  }
  app.quit()
}
