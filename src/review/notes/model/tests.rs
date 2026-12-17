use super::*;
use serde_json::{Value, json};
use tempfile::tempdir;

fn clip(id: &str) -> Clip {
  Clip {
    metadata_path: "private/metadata.json".into(),
    linked_source: None,
    image_sha256: None,
    schema_version: 1,
    source_collection: "private collection".into(),
    segment_id: id.into(),
    source_file: "take.mp4".into(),
    start_ms: 1000,
    end_ms: 5000,
    description: "Wide shot".into(),
    time_points: vec![],
    image_quality: Some(crate::library::ImageQuality {
      score: 4,
      reason: "Clear".into(),
    }),
    used_in: vec![],
    editorial_note: None,
    framing: None,
    recommended_camera_path: None,
  }
}

fn record(clips: &[Clip], index: usize, source_ms: u64, scope: Scope) -> Record {
  let clip = &clips[index];
  let mut anchor = Anchor::new(clip, source_ms, scope);
  if scope != Scope::Source {
    anchor.shot = Some(1);
    anchor.timeline_ms = Some(source_ms - clip.start_ms);
  }
  let mut note = Note::new(anchor);
  note.text = "Hold this frame".into();
  Record {
    index,
    note,
    origin: None,
  }
}

#[test]
fn positions_follow_reordered_shots_and_exclude_removed_or_trimmed_frames() {
  let clips = [clip("first"), clip("second"), clip("removed")];
  let trims = HashMap::from([(0, 2000..3000), (1, 1500..2100)]);
  let tape = tape::SourceTape::for_edit(
    &clips,
    &[1, 0],
    &trims,
    Default::default(),
    Default::default(),
  );
  let mut notes = Notes::default();
  for (index, ms) in [
    (0, 2000),
    (1, 2099),
    (1, 2100),
    (0, 1999),
    (2, 2000),
    (1, 1500),
    (0, 2000),
  ] {
    notes.records.push(record(&clips, index, ms, Scope::Source));
  }
  let positions = notes.rows(&tape, Scope::Source).open.on.clone();
  let frames: Vec<_> = positions
    .iter()
    .map(|p| (p.record, p.row, p.source_ms, p.tape_ms))
    .collect();
  assert_eq!(
    frames,
    [
      (5, 0, 1500, 0),
      (1, 0, 2099, 599),
      (0, 1, 2000, 600),
      (6, 1, 2000, 600)
    ]
  );
}

#[test]
fn all_scopes_keeps_resolved_notes_separate_and_out_of_handoffs() {
  let clips = [clip("opening")];
  let tape = tape::SourceTape::for_edit(
    &clips,
    &[0],
    &HashMap::new(),
    Default::default(),
    Default::default(),
  );
  let active = Scope::Edit { version: 2 };
  let mut notes = Notes::default();
  for scope in [
    Scope::Source,
    Scope::Picks,
    Scope::Edit { version: 1 },
    active,
    active,
  ] {
    notes.records.push(record(&clips, 0, 1000, scope));
  }
  notes.records[4].note.resolved = true;
  let rows = notes.rows(&tape, active);
  assert_eq!(rows.open.hidden, 3);
  assert_eq!(rows.done.hidden, 0);
  assert!(std::sync::Arc::ptr_eq(&rows, &notes.rows(&tape, active)));
  let open = &rows.open.on;
  assert_eq!(open.iter().map(|p| p.record).collect::<Vec<_>>(), [3]);
  let resolved = rows.done.on.clone();
  assert_eq!(resolved.iter().map(|p| p.record).collect::<Vec<_>>(), [4]);
  assert!(notes.handoff(&tape, active, false, &resolved).is_none());

  notes.all = true;
  assert_eq!(notes.rows(&tape, active).open.hidden, 0);
  let mut mixed = notes.rows(&tape, active).open.on.clone();
  assert_eq!(
    mixed.iter().map(|p| p.record).collect::<Vec<_>>(),
    [0, 1, 2, 3]
  );
  mixed.extend(resolved);
  let shared: Value =
    serde_json::from_str(&notes.handoff(&tape, active, false, &mixed).unwrap()).unwrap();
  let entries = shared["notes"].as_array().unwrap();
  assert_eq!(entries.len(), 4);
  assert!(
    entries
      .iter()
      .all(|entry| entry["id"] != notes.records[4].note.id)
  );
}

#[test]
fn handoff_shares_original_and_current_positions_without_private_metadata() {
  let clips = [clip("opening"), clip("insert")];
  let trims = HashMap::from([(0, 1800..3000), (1, 1500..2100)]);
  let tape = tape::SourceTape::for_edit(
    &clips,
    &[1, 0],
    &trims,
    Default::default(),
    Default::default(),
  );
  let mut item = record(&clips, 0, 2000, Scope::Edit { version: 4 });
  item.note.anchor.draft = true;
  item.note.anchor.shot = Some(3);
  item.note.anchor.timeline_ms = Some(2100);
  item.note.anchor.edge = Some(Edge::Incoming);
  item.note.text = "  Hold \u{96ea}  ".into();
  let mut notes = Notes::default();
  notes.records.push(item);
  notes.all = true;
  let active = Scope::Edit { version: 7 };
  let positions = notes.rows(&tape, active).open.on.clone();
  let share = |scope| -> Value {
    serde_json::from_str(&notes.handoff(&tape, scope, false, &positions).unwrap()).unwrap()
  };
  let mut expected = json!({
    "schema_version": 1,
    "scope": {"kind": "edit", "version": 7},
    "draft": false,
    "notes": [{
      "id": notes.records[0].note.id,
      "text": "  Hold \u{96ea}  ",
      "segment_id": "opening",
      "source_file": "take.mp4",
      "source_ms": 2000,
      "shot": 2,
      "timeline_ms": 800,
      "original_scope": {"kind": "edit", "version": 4},
      "original_timeline_ms": 2100,
      "original_shot": 3,
      "original_draft": true,
      "edge": "incoming"
    }]
  });
  assert_eq!(share(active), expected);
  expected["scope"] = json!({"kind": "source"});
  expected["notes"][0]["shot"] = Value::Null;
  expected["notes"][0]["timeline_ms"] = Value::Null;
  assert_eq!(share(Scope::Source), expected);
}

#[test]
fn repeated_source_notes_follow_only_their_original_sequence_and_shot() {
  let clips = [clip("shared")];
  let mut item = record(&clips, 0, 2000, Scope::Sequence);
  item.note.anchor.sequence_id = Some("first".into());
  item.note.anchor.shot_id = Some("closing".into());
  item.note.anchor.shot = Some(2);
  let folder = tempdir().unwrap();
  store::save(folder.path(), &item.note.id, None, &item.note).unwrap();
  let mut notes = Notes::load(folder.path(), &clips);
  assert_eq!(notes.records[0].index, 0);
  let mut placements = tape::Placements::default();
  let opening = placements.push(0, Some("opening".into()));
  let closing = placements.push(0, Some("closing".into()));
  let mut tape = tape::SourceTape::for_edit(
    &clips,
    &[closing, opening],
    &HashMap::new(),
    placements,
    Default::default(),
  );
  tape.sequence_id = Some("first".into());
  let positions = notes.rows(&tape, Scope::Sequence).open.on.clone();
  assert_eq!(positions.len(), 1);
  assert_eq!((positions[0].row, positions[0].tape_ms), (0, 1000));
  let export = notes
    .handoff(&tape, Scope::Sequence, false, &positions)
    .unwrap();
  let shared: Value = serde_json::from_str(&export).unwrap();
  assert_eq!(shared["sequence_id"], "first");
  assert_eq!(shared["notes"][0]["shot_id"], "closing");
  assert_eq!(shared["notes"][0]["original_shot_id"], "closing");
  assert_eq!(shared["notes"][0]["original_sequence_id"], "first");
  assert_eq!(shared["notes"][0]["original_shot"], 2);
  assert_eq!(shared["notes"][0]["shot"], 1);

  notes.all = true;
  tape.sequence_id = Some("second".into());
  assert_eq!(notes.rows(&tape, Scope::Sequence).open.visible(), 0);
  tape.sequence_id = Some("first".into());
  let version = Scope::Edit { version: 2 };
  assert_eq!(notes.rows(&tape, version).open.on.len(), 1);
  notes.records.push(record(&clips, 0, 2000, Scope::Source));
  assert!(notes.records[1].position(1, &tape, version).is_none());
  let trims = HashMap::from([(closing, 2100..3500)]);
  let mut trimmed = tape::SourceTape::for_edit(
    &clips,
    &[closing, opening],
    &trims,
    tape.placements,
    Default::default(),
  );
  trimmed.sequence_id = Some("first".into());
  assert!(notes.records[0].position(0, &trimmed, version).is_none());
  let rows = notes.rows(&trimmed, version);
  assert_eq!(rows.open.off, [(0, OffCut::FrameTrimmed)]);
  assert_eq!(rows.open.on.len(), 1);
  assert_eq!(rows.open.row(0), Some(2));
  assert_eq!(rows.open.row(1), Some(0));
  assert_eq!(
    notes.records[1].position(1, &trimmed, version).unwrap().row,
    1
  );
  let library = tape::SourceTape::for_edit(
    &clips,
    &[0],
    &HashMap::new(),
    Default::default(),
    Default::default(),
  );
  assert_eq!(notes.rows(&library, Scope::Source).open.on.len(), 2);
}

#[test]
fn loading_matches_segment_identity_after_reordering_and_preserves_bad_files() {
  let root = tempdir().unwrap();
  let mut clips = [clip("first"), clip("second")];
  let good = record(&clips, 0, 1000, Scope::Source).note;
  store::save(root.path(), &good.id, None, &good).unwrap();
  assert!(Notes::load(root.path(), &clips).error.is_none());
  let mut stale = record(&clips, 1, 2000, Scope::Picks).note;
  stale.anchor.source_collection = "different collection".into();
  store::save(root.path(), &stale.id, None, &stale).unwrap();
  store::save(root.path(), &store::new_id(), None, &good).unwrap();
  let broken = root
    .path()
    .join(".clip-review/notes")
    .join(format!("{}.json", store::new_id()));
  std::fs::write(&broken, b"{").unwrap();

  clips.swap(0, 1);
  let loaded = Notes::load(root.path(), &clips);
  assert_eq!(loaded.records.len(), 1);
  assert_eq!(loaded.records[0].index, 1);
  assert_eq!(loaded.records[0].note, good);
  assert!(loaded.error.as_deref().unwrap().contains("Skipped 3"));
  assert_eq!(std::fs::read(broken).unwrap(), b"{");
  assert_eq!(store::load::<Note>(root.path()).unwrap().len(), 4);
}

#[test]
fn matching_requires_the_original_source_range_and_valid_scope_coordinates() {
  let clips = [clip("first")];
  let clip = &clips[0];
  let mut note = record(&clips, 0, 4999, Scope::Source).note;
  assert!(note.valid(&note.id, clip));
  for text in ["  ", "first\nsecond", "first\rsecond", "bad\0text"] {
    note.text = text.into();
    assert!(!note.valid(&note.id, clip));
  }
  let mut anchor = note.anchor;
  anchor.source_ms = clip.end_ms;
  assert!(!anchor.matches(clip));
  anchor.source_ms = clip.start_ms;
  anchor.end_ms += 1;
  assert!(!anchor.matches(clip));
  anchor.end_ms = clip.end_ms;
  anchor.timeline_ms = Some(0);
  assert!(!anchor.matches(clip));
  anchor.scope = Scope::Picks;
  assert!(!anchor.matches(clip));
  anchor.shot = Some(0);
  assert!(!anchor.matches(clip));
  anchor.shot = Some(1);
  assert!(anchor.matches(clip));
  anchor.scope = Scope::Edit { version: 0 };
  assert!(!anchor.matches(clip));
  anchor.scope = Scope::Edit { version: 1 };
  assert!(anchor.matches(clip));
}
