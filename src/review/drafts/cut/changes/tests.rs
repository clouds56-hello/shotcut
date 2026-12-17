use super::*;

fn cut(order: &[&str]) -> Edit {
  let shots = order
    .iter()
    .map(|id| {
      json!({
        "shot_id":id,"segment_id":"shared","source_collection":"set","source_file":"source.mov",
        "source_start_ms":0,"source_end_ms":2000,"start_ms":0,"end_ms":1000
      })
    })
    .collect::<Vec<_>>();
  serde_json::from_value(json!({
    "schema_version":1,"sequence_id":"cut","resume":{"playhead":{"tape_ms":0}},"shots":shots
  }))
  .unwrap()
}

#[test]
fn removed_occurrences_do_not_reset_settings_or_move_their_neighbors() {
  let mut before = cut(&["a", "middle shot", "b"]);
  before
    .effects
    .shots
    .entry("middle shot".to_string())
    .or_default()
    .audio
    .muted = true;
  let after = cut(&["a", "b"]);
  let (lines, groups) = describe(&before, &after).unwrap();
  assert_eq!(lines, ["Removed shot   middle shot"]);
  assert_eq!(groups.len(), 1);
  assert_eq!(groups[0].before_ms, Some(1500));
  assert_eq!(groups[0].after_ms, None);
  let (lines, groups) = describe(&after, &before).unwrap();
  assert_eq!(lines, ["Added shot   middle shot"]);
  assert_eq!(groups[0].before_ms, None);
  assert_eq!(groups[0].after_ms, Some(1500));
}

#[test]
fn moved_and_muted_occurrence_stays_in_one_group_across_two_output_clocks() {
  let a = cut(&["a", "b", "c"]);
  let mut b = cut(&["b", "c", "a"]);
  b.effects.shots.entry("a".into()).or_default().audio.muted = true;
  let (lines, groups) = describe(&a, &b).unwrap();
  assert_eq!(groups.len(), 1);
  let g = &groups[0];
  assert_eq!(g.lines, 0..2);
  assert_eq!(g.before_ms, Some(500));
  assert_eq!(g.after_ms, Some(2500));
  assert!(lines[0].contains("Moved a"));
  assert!(lines[1].contains("Muted"));
}

#[test]
fn placements_and_shots_with_the_same_id_have_independent_intervals() {
  let mut edit = cut(&["item", "second"]);
  let mut before = edit.clone();
  before.effects.scene = Some(Box::new(
    serde_json::from_value(json!({"tracks":[{
      "id":"foreground","placements":[{"id":"item","start_ms":800,"end_ms":1500,
      "source":{"kind":"clip","clip_id":"shared"}}]
    }]}))
    .unwrap(),
  ));
  edit.effects = before.effects.clone();
  edit
    .effects
    .shots
    .entry("item".into())
    .or_default()
    .audio
    .muted = true;
  edit.effects.scene.as_mut().unwrap().tracks[0].placements[0].end_ms = 1900;
  let (lines, groups) = describe(&before, &edit).unwrap();
  assert_eq!(summary(&groups, &lines), "1 shot · 1 layer");
  for group in groups {
    let times = (group.before_ms, group.after_ms);
    match group.subject {
      Subject::Shot { id } if id == "item" => assert_eq!(times, (Some(500), Some(500))),
      Subject::Placement { id } if id == "item" => assert_eq!(times, (Some(1150), Some(1350))),
      other => panic!("{other:?}"),
    }
  }
}
