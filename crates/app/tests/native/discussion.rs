use super::*;

fn fixture(label: &str, width: u32, height: u32) -> Result<(tempfile::TempDir, PathBuf, Hidden)> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory(label)?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let app = Hidden::open(&dir, &project, width, height, &out)?;
  Ok((tmp, project, app))
}

fn documents(project: &Path) -> Result<[Vec<u8>; 2]> {
  Ok([
    fs::read(project.join("first-light.review"))?,
    fs::read(project.join("take.changes"))?,
  ])
}

fn key(app: &Hidden, name: &str) -> Result<Value> {
  app.send(json!({"op":"key_test","key":name}))
}

fn type_text(app: &Hidden, text: &str) -> Result<Value> {
  app.send(json!({"op":"text_test","text":text}))
}

fn read_version(app: &Hidden, version: i64) -> Result<Value> {
  app.wait(|v| {
    v["discussion"]["version"] == version
      && v["discussion"]["posting"] == false
      && v["discussion"]["reading"] == false
  })
}

#[test]
fn share_a_layer_and_keep_a_reply_through_agent_changes() -> Result<()> {
  let (_tmp, project, app) = fixture("comments", 1400, 890)?;
  app.send(seek(4, 1))?;
  app.send(json!({"op":"layer_details","scene":"crossing","layer":"cabin"}))?;
  app.send(json!({"op":"preview_layer","owner":"crossing","layer":"forest","mode":"hidden"}))?;
  let old = app.ready()?;
  let before = documents(&project)?;
  app.click_control("comments")?;
  app.capture("empty")?;
  app.click_control("new-comment")?;
  let pin = app.click_control("pin-layer")?;
  ensure!(
    pin["discussion"]["error"].is_null(),
    "{}",
    pin["discussion"]
  );
  app.capture("pin")?;
  app.send(json!({"op":"text_test","text":"xue","marked":true}))?;
  let word = "\u{96ea}\u{5730}";
  type_text(&app, word)?;
  key(&app, "enter")?;
  type_text(&app, "Can we let the cabin pass the tower before cutting?")?;
  key(&app, "left")?;
  key(&app, "right")?;
  for k in ["m", "b", "space", "1"] {
    key(&app, k)?;
  }
  app.capture("compose")?;
  key(&app, "tab")?;
  let v = app.view()?;
  for f in [
    "playing",
    "at",
    "generation",
    "token",
    "muted",
    "mode",
    "reference",
    "hidden",
  ] {
    assert_eq!(v[f], old[f], "unexpected shortcut {f}");
  }
  assert_eq!(v["discussion"]["draft"], true);
  assert_eq!(documents(&project)?, before);
  app.click_control("close-comments")?;
  let parked = app.ready()?;
  assert_eq!(parked["discussion"]["open"], false);
  assert_eq!(parked["discussion"]["draft"], true);
  let changed=app.send(json!({"op":"apply","token":old["token"],"edits":[{"op":"rename","id":"film","name":"High path"}]}))?;
  app.wait(|v| v["token"] == changed["token"])?;
  key(&app, "c")?;
  app.wait(|v| v["discussion"]["send"] == "earlier")?;
  let unpublished = documents(&project)?;
  assert_eq!(before[0], unpublished[0]);
  key(&app, "cmd-enter")?;
  assert_eq!(documents(&project)?, unpublished);
  app.capture("earlier")?;
  app.click_control("post-earlier")?;
  let saved = read_version(&app, 1)?;
  let id = &saved["discussion"]["selected"];
  let thread = app.send(json!({"op":"thread","id":id}))?;
  assert_eq!(thread["head"]["sequence_name"], "First Light");
  assert_eq!(thread["head"]["point"]["at"], old["at"]);
  assert_eq!(thread["head"]["point"]["layer"]["layer"], "cabin");
  assert_eq!(thread["messages"][0]["actor"], "human");
  assert_eq!(
    thread["messages"][0]["text"],
    format!("{word}\nCan we let the cabin pass the tower before cutting?")
  );
  assert_eq!(saved["token"], changed["token"]);
  app.wait(|v| v["discussion"]["markers"] == 1)?;
  app.capture("posted")?;
  app.click_control("reply-comment")?;
  type_text(&app, "Keep the tail, please.")?;
  app
    .send(json!({"op":"reply","id":id,"version":1,"text":"I changed the pan on the next shot."}))?;
  let newer = read_version(&app, 2)?;
  assert_eq!(newer["discussion"]["send"], "changed");
  app.capture("conflict")?;
  key(&app, "cmd-enter")?;
  assert_eq!(
    app.send(json!({"op":"thread","id":id}))?["head"]["version"],
    2
  );
  app.click_control("read-reply")?;
  key(&app, "cmd-enter")?;
  read_version(&app, 3)?;
  let messages = app.send(json!({"op":"thread","id":id}))?["messages"].clone();
  assert_eq!(messages[1]["actor"], "agent");
  assert_eq!(messages[2]["text"], "Keep the tail, please.");
  app.click_control("resolve-comment")?;
  assert_eq!(read_version(&app, 4)?["discussion"]["resolved"], true);
  app.wait(|v| v["discussion"]["markers"] == 0)?;
  app.capture("done")?;
  app.click_control("resolve-comment")?;
  assert_eq!(read_version(&app, 5)?["discussion"]["resolved"], false);
  app.wait(|v| v["discussion"]["markers"] == 1)?;
  let posted = documents(&project)?;
  assert_eq!(posted[1], unpublished[1]);
  app.click_control("comments-back")?;
  app.wait(|v| v["discussion"]["listing"] == json!([id]))?;
  app.capture("list")?;
  app.click_control("close-comments")?;
  app.send(seek(1, 1))?;
  app.ready()?;
  app.click_control(&format!("comment-mark-{}", id.as_str().unwrap()))?;
  let clicked = read_version(&app, 5)?;
  assert_eq!(clicked["at"], old["at"]);
  assert_eq!(clicked["discussion"]["selected"], *id);
  app.click_control("compare-comment")?;
  let pair = app.wait(|v| v["reference"]["kind"] == "thread" && v["ready"] == true)?;
  assert_eq!(pair["a_at"], old["at"]);
  assert_eq!(pair["sides"], 2);
  assert_eq!(pair["hidden"], old["hidden"]);
  app.capture("compare")?;
  app.send(json!({"op":"history_panel","open":true}))?;
  app.click_control("history-thread")?;
  let returned = read_version(&app, 5)?;
  assert_eq!(returned["reference"], pair["reference"]);
  assert_eq!(returned["discussion"]["selected"], *id);
  app.click_control("visit-comment")?;
  assert!(app.ready()?["reference"].is_null());
  assert_eq!(documents(&project)?, posted);
  app.quit()
}

#[test]
fn compare_an_outgoing_picture_after_a_reorder_and_after_removal() -> Result<()> {
  let (_tmp, project, app) = fixture("outgoing-comment", 960, 680)?;
  let start = app.ready()?;
  let mut film = app.send(json!({"op":"object","id":"film"}))?["object"].clone();
  film["audio"] = json!([]);
  film["shots"][1]["transition"] = json!({"from":"dawn","duration":seek(1,1)["at"]});
  let replace = |token: &Value, film: &Value| -> Result<Value> {
    let edit = app.send(
      json!({"op":"apply","token":token,"edits":[{"op":"replace","id":"film","object":film}]}),
    )?;
    app.wait(|v| v["token"] == edit["token"])?;
    app.ready()
  };
  let first = replace(&start["token"], &film)?;
  app.send(seek(2, 1))?;
  app.send(json!({"op":"inspect_transition","placement":"dawn"}))?;
  app.ready()?;
  key(&app, "c")?;
  type_text(&app, "The outgoing light should fall on the next beat.")?;
  app.capture("outgoing")?;
  key(&app, "cmd-enter")?;
  let note = read_version(&app, 1)?;
  let id = &note["discussion"]["selected"];
  let point = app.send(json!({"op":"thread","id":id}))?["head"]["point"].clone();
  assert_eq!(point["side"], "outgoing");
  assert_eq!(point["placement"], "dawn");
  assert_eq!(point["at"], seek(2, 1)["at"]);
  film["shots"].as_array_mut().unwrap().rotate_right(1);
  film["shots"][2]["transition"]["duration"] = seek(3, 4)["at"].clone();
  let changed = replace(&first["token"], &film)?;
  app.send(seek(0, 1))?;
  app.ready()?;
  let after = documents(&project)?;
  app.send(json!({"op":"compare_thread","id":id}))?;
  let shown = app.wait(|v| v["ready"] == true && v["reference"]["kind"] == "thread")?;
  assert_eq!(shown["a_at"], point["at"]);
  assert_eq!(shown["a_placement"], "dawn");
  assert_eq!(shown["alignment"], "placement");
  assert_eq!(shown["transition"]["inspecting"], "dawn");
  assert_eq!(shown["at"], seek(5, 1)["at"]);
  app.capture("new-order")?;
  app.send(json!({"op":"inspect_transition","placement":"valley"}))?;
  let incoming = app.ready()?;
  assert_eq!(incoming["a_placement"], "valley");
  assert_eq!(incoming["a_at"], seek(7, 4)["at"]);
  app.send(json!({"op":"visit_point","point":point}))?;
  let current = app.ready()?;
  assert_eq!(current["at"], shown["at"]);
  assert_eq!(current["transition"]["inspecting"], "dawn");
  assert!(current["reference"].is_null());
  assert_eq!(documents(&project)?, after);
  let removed = app.send(json!({"op":"apply","token":changed["token"],"edits":[
    {"op":"remove","id":"film"},
    {"op":"create","id":"fresh","name":"Different sequence","object":film}
  ]}))?;
  app.wait(|v| {
    v["token"] == removed["token"]
      && v["discussion"]["current"].is_null()
      && v["discussion"]["markers"] == 0
  })?;
  app.send(seek(1, 1))?;
  let live = app.ready()?;
  let before = documents(&project)?;
  app.click_control("compare-comment")?;
  let original = app.wait(|v| v["ready"] == true && v["reference_only"] == true)?;
  assert_eq!(original["sequence"], "film");
  assert_eq!(original["a_at"], point["at"]);
  assert_eq!(original["b_gap"], "no_sequence");
  app.capture("removed")?;
  app.send(json!({"op":"play"}))?;
  app.wait(|v| v["playing"] == true && v["shown_a_at"] != original["shown_a_at"])?;
  app.send(json!({"op":"pause"}))?;
  key(&app, "b")?;
  let back = app.ready()?;
  assert_eq!(back["sequence"], live["sequence"]);
  assert_eq!(back["at"], live["at"]);
  assert_eq!(back["token"], live["token"]);
  assert_eq!(documents(&project)?, before);
  app.quit()
}

#[test]
fn navigate_long_discussions_and_overlapping_markers_in_a_small_window() -> Result<()> {
  let (_tmp, project, app) = fixture("compact-comments", 860, 580)?;
  let start = app.ready()?;
  let from = json!({"kind":"working","token":start["token"]});
  let at = seek(7, 1)["at"].clone();
  let target = json!({"sequence":"film","placement":"passengers","at":at,"layer":{"scene":"crossing","layer":"cabin"}});
  let point = app.send(json!({"op":"review_point","from":from,"target":target}))?;
  let mut ids = vec![];
  for i in 0..27 {
    let head=app.send(json!({"op":"comment","from":from,"target":target,"text":format!("Take {i} · Keep a little more snow in the foreground.")}))?;
    assert_eq!(head["point"], point);
    ids.push(head["id"].as_str().unwrap().to_owned());
  }
  let id = &ids[0];
  for v in 1..=16 {
    app.send(json!({"op":"reply","id":id,"version":v,"text":format!("Pass {v}, let the front cabin drift out of sight.")}))?;
  }
  let parked = app.wait(|v| v["discussion"]["markers"] == 27)?;
  assert_eq!(parked["discussion"]["open"], false);
  assert_eq!(parked["at"], start["at"]);
  let before = documents(&project)?;
  app.click_control("comments")?;
  app.wait(|v| {
    v["discussion"]["listing"]
      .as_array()
      .is_some_and(|l| l.len() == 24)
  })?;
  app.capture("first-list")?;
  app.click_control("comments-older")?;
  app.wait(|v| {
    v["discussion"]["listing"]
      .as_array()
      .is_some_and(|l| l.len() == 3)
  })?;
  app.capture("short-list")?;
  app.click_control("comments-newer")?;
  app.click_control(&format!("thread-{id}"))?;
  let newest = read_version(&app, 17)?;
  assert_eq!(newest["discussion"]["messages"][0], 6);
  app.capture("latest")?;
  app.click_control("comments-older")?;
  let previous = read_version(&app, 17)?;
  assert_eq!(previous["discussion"]["messages"], json!([1, 2, 3, 4, 5]));
  app.click_control("comments-newer")?;
  read_version(&app, 17)?;
  app.click_control(&format!("comment-mark-{}", ids[26]))?;
  let next = read_version(&app, 1)?;
  assert_eq!(next["discussion"]["selected"], ids[26]);
  assert_eq!(next["at"], at);
  app.click_control("reply-comment")?;
  let lines = (1..=12)
    .map(|n| format!("Line {n} · Follow the light over the trees."))
    .collect::<Vec<_>>()
    .join("\n");
  type_text(&app, &lines)?;
  app.capture("writing")?;
  let input = app.view()?["inspector_rows"]["links"]["comment-input"].clone();
  app.send(json!({"op":"scroll_test","at":input,"delta":1800.0}))?;
  app.capture("scrolled")?;
  key(&app, "up")?;
  key(&app, "down")?;
  key(&app, "end")?;
  type_text(&app, " After the turn.")?;
  app.click_control("discard-comment")?;
  app.capture("discard")?;
  app.click_control("keep-comment")?;
  app.click_control("close-comments")?;
  key(&app, "c")?;
  assert_eq!(before, documents(&project)?);
  key(&app, "cmd-enter")?;
  let sent = read_version(&app, 2)?;
  let note = app.send(json!({"op":"thread","id":sent["discussion"]["selected"]}))?;
  assert_eq!(
    note["messages"][1]["text"],
    format!("{lines} After the turn.")
  );
  assert_eq!(documents(&project)?[1], before[1]);
  app.quit()
}

#[test]
fn a_comment_pins_the_picture_on_glass_during_a_stall_and_survives_an_agent_reply() -> Result<()> {
  let (_tmp, project, app) = fixture("comment-stall", 1080, 740)?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"compare_by","mode":"timeline"}))?;
  app.send(json!({"op":"mute","muted":true}))?;
  let initial = app.ready()?;
  let before = documents(&project)?;
  app.send(json!({"op":"play"}))?;
  app.wait(|v| v["playing"] == true && v["at"] != initial["at"])?;
  app.send(json!({"op":"delay_video_test","blocked":true}))?;
  let stalled = app.wait(|v| v["video_buffering"] == true && v["shown_b_at"] != v["at"])?;
  app.readback("waiting")?;
  key(&app, "c")?;
  let writing = app.wait(|v| v["playing"] == false && v["discussion"]["send"] == "ready")?;
  assert_eq!(writing["at"], stalled["shown_b_at"]);
  assert_eq!(writing["sides"], 2);
  app.send(json!({"op":"delay_video_test","blocked":false}))?;
  app.ready()?;
  type_text(&app, "Check this picture before the cut.")?;
  app.send(seek(7, 1))?;
  app.ready()?;
  assert_eq!(documents(&project)?, before);
  key(&app, "cmd-enter")?;
  let note = read_version(&app, 1)?;
  let id = note["discussion"]["selected"].clone();
  assert_eq!(note["discussion"]["current"]["at"], stalled["shown_b_at"]);
  assert_eq!(note["at"], seek(7, 1)["at"]);
  app.click_control("close-comments")?;
  app.send(seek(0, 1))?;
  app.ready()?;
  app.send(json!({"op":"play"}))?;
  let playing = app.wait(|v| v["playing"] == true && v["preparing_playback"] == false)?;
  app.send(json!({"op":"reply","id":id,"version":1,"text":"The hold has been adjusted."}))?;
  let changed = app.wait(|v| v["discussion"]["counts"]["latest"] == 2)?;
  assert_eq!(changed["playing"], true);
  assert_eq!(changed["discussion"]["open"], false);
  assert_eq!(changed["sides"], 2);
  assert_eq!(changed["clock_generation"], playing["clock_generation"]);
  assert_eq!(changed["token"], initial["token"]);
  assert_eq!(documents(&project)?[1], before[1]);
  app.quit()
}

#[test]
fn switching_working_files_parks_the_unsent_message_in_its_own_document() -> Result<()> {
  let (_tmp, project, app) = fixture("parked-comment", 860, 580)?;
  let state = app.ready()?;
  let history = review_store::History::open(project.join("first-light.review"))?;
  let other = history.checkout(
    history.head(&"main".parse().unwrap())?,
    project.join("other.changes"),
  )?;
  let before = documents(&project)?;
  let second = fs::read(project.join("other.changes"))?;
  app.send(json!({"op":"history_panel","open":true}))?;
  app.click_control("comments")?;
  app.click_control("close-comments")?;
  assert_eq!(app.ready()?["history_panel"], true);
  app.send(seek(3, 1))?;
  app.ready()?;
  key(&app, "c")?;
  type_text(&app, "Private words for the first shot.")?;
  key(&app, "escape")?;
  let file = |file: &str| app.send(json!({"op":"open_test","file":file}));
  file("other.changes")?;
  let opened = app.ready()?;
  assert_eq!(opened["token"], json!(other.status()?.token));
  assert_eq!(opened["discussion"]["draft"], false);
  key(&app, "c")?;
  type_text(&app, "A different opinion.")?;
  app.click_control("discard-comment")?;
  app.click_control("confirm-discard")?;
  assert_eq!(app.view()?["discussion"]["draft"], false);
  file("take.changes")?;
  let back = app.ready()?;
  assert_eq!(back["token"], state["token"]);
  assert_eq!(back["discussion"]["draft"], true);
  key(&app, "c")?;
  let pinned = app.click_control("visit-pinned")?;
  assert_eq!(pinned["at"], seek(3, 1)["at"]);
  app.capture("reopened")?;
  assert_eq!(documents(&project)?, before);
  key(&app, "cmd-enter")?;
  let note = read_version(&app, 1)?;
  let body = app.send(json!({"op":"thread","id":note["discussion"]["selected"]}))?;
  assert_eq!(
    body["messages"][0]["text"],
    "Private words for the first shot."
  );
  assert_eq!(body["head"]["point"]["at"], seek(3, 1)["at"]);
  assert_eq!(documents(&project)?[1], before[1]);
  assert_eq!(fs::read(project.join("other.changes"))?, second);
  app.quit()
}
