use review_core::*;
use serde_json::{Value, json};

fn id(name: &str) -> Id {
  name.parse().unwrap()
}
fn edit(p: &Project, value: Value) -> Project {
  p.edit(&serde_json::from_value::<Vec<Edit>>(value).unwrap())
    .unwrap()
}
fn film() -> Project {
  let t = Time::millis;
  let size = json!({"width":640,"height":360});
  let stage = |name: &str, start: u64| json!({"id":name,"source":"sign","span":{"start":t(start),"duration":t(500)},"transform":{"width":640,"height":360}});
  edit(
    &Project::default(),
    json!([
      {"op":"create","id":"sign","name":"Welcome","object":{"kind":"title","text":"Welcome","size":size,"font_size":42}},
      {"op":"create","id":"music","name":"Ambient","object":{"kind":"media","path":"music.mp4","media":{"kind":"video","size":size,"has_audio":true,"duration":t(12000)}}},
      {"op":"create","id":"stage","name":"Station","object":{"kind":"scene_2d","size":size,"duration":t(6000),
        "layers":[stage("door",1000),stage("exit",3000)]}},
      {"op":"create","id":"take","name":"View","object":{"kind":"shot","source":"stage","size":size,"offset":t(500),"duration":t(4000),
        "time_map":[{"at":t(0),"input":t(0)},{"at":t(1000),"input":t(500)},{"at":t(1500),"input":t(500)},{"at":t(4000),"input":t(3000)}]}},
      {"op":"create","id":"tail","name":"View","object":{"kind":"shot","source":"stage","size":size,"offset":t(3500),"duration":t(2000)}},
      {"op":"create","id":"film","name":"Assembly","object":{"kind":"sequence","size":size,"frame_duration":t(40),"shots":[
        {"id":"first","shot":"take"},{"id":"out","shot":"tail"},{"id":"again","shot":"take"}
      ],"audio":[{"id":"bells","source":"music","span":{"start":t(0),"duration":t(1000)},"gain":1.0}]}},
      {"op":"create","id":"other","name":"Other assembly","object":{"kind":"sequence","size":size,"frame_duration":t(40),
       "shots":[{"id":"first","shot":"tail"}]}}
    ]),
  )
}
fn compare(p: &Project, q: &Project) -> Vec<ChangedShot> {
  p.changed_shots(q, &id("film"), &p.component_changes(q))
    .unwrap()
}

#[test]
fn repeated_retimed_layers_use_their_occupied_ranges_and_skip_the_gap() {
  let p = film();
  let q = edit(
    &p,
    json!([
      {"op":"set_text","id":"sign","text":"Entrance"},
      {"op":"set_visibility","id":"stage","layer":"door","visible":false},
      {"op":"set_transform","id":"stage","layer":"door","transform":{"width":320,"height":180}}
    ]),
  );
  let changes = p.component_changes(&q);
  let shots = compare(&p, &q);
  assert_eq!(changes.len(), 3);
  assert_eq!(shots.len(), 2);
  for (i, shot) in shots.iter().enumerate() {
    let t = |ms: u64| Time::millis(ms + 6000 * i as u64);
    assert_eq!(shot.placement, id(["first", "again"][i]));
    assert_eq!(shot.components, [0, 1, 2]);
    assert_eq!(shot.before, shot.after);
    let side = shot.after.as_ref().unwrap();
    assert_eq!(side.number, 2 * i + 1);
    assert_eq!(side.ranges.len(), 2);
    assert_eq!(side.ranges[0].start, t(1000));
    assert_eq!(side.ranges[0].end().unwrap(), t(2000));
    assert_eq!(side.ranges[1].start, t(3500));
    assert_eq!(side.ranges[1].end().unwrap(), t(4000));
    assert!(side.covers(t(1000)));
    assert!(!side.covers(t(2000)));
    assert!(!side.covers(t(3000)));
    assert!(side.covers(t(3500)));
    assert_eq!(side.at, Some(t(1480)));
  }
  assert!(
    p.changed_shots(&q, &id("other"), &changes)
      .unwrap()
      .is_empty()
  );
  assert!(p.changed_shots(&q, &id("missing"), &changes).is_err());
}

#[test]
fn names_keep_their_links_without_swallowing_a_short_picture_change() {
  let p = film();
  let labels = edit(
    &p,
    json!([
      {"op":"rename","id":"sign","name":"Direction"},
      {"op":"rename","id":"take","name":"First shot"},
      {"op":"set_layer_name","id":"stage","layer":"exit","name":"Outbound"}
    ]),
  );
  assert!(compare(&p, &labels).is_empty());
  for c in p.component_changes(&labels) {
    assert!(!p.change_uses(&c).unwrap().is_empty());
  }
  let q = edit(
    &labels,
    json!([{"op":"set_visibility","id":"stage","layer":"door","visible":false}]),
  );
  let all = p.component_changes(&q);
  let i = all
    .iter()
    .position(|c| c.at.part == Part::Visibility)
    .unwrap();
  let affected = compare(&p, &q);
  assert_eq!(affected.len(), 2);
  assert_eq!(affected[0].components, [i]);
  assert_eq!(
    affected[0].after.as_ref().unwrap().ranges,
    [Span {
      start: Time::seconds(1),
      duration: Time::seconds(1)
    }]
  );
}

#[test]
fn changing_an_input_outside_the_trim_does_not_mark_the_shot() {
  let p = film();
  let q = edit(
    &p,
    json!([{"op":"set_visibility","id":"stage","layer":"door","visible":false}]),
  );
  let rows = compare(&p, &q);
  assert_eq!(rows.len(), 2);
  let uses = q.change_uses(&p.component_changes(&q)[0]).unwrap();
  for (row, usage) in rows.iter().zip(uses) {
    assert!(!usage.enabled);
    assert_eq!(row.placement, usage.placement);
    assert_eq!(row.after.as_ref().unwrap().ranges, [usage.span]);
  }
}

#[test]
fn sequence_and_sound_properties_remain_available_outside_the_shot_list() {
  let p = film();
  let q = edit(
    &p,
    json!([
      {"op":"set_mix","id":"film","placement":"bells","gain":0.4},
      {"op":"rename","id":"music","name":"Bells"},
      {"op":"set_post","id":"film","post":[{"kind":"exposure","stops":1.}]},
      {"op":"rename","id":"film","name":"New assembly"}
    ]),
  );
  assert_eq!(p.component_changes(&q).len(), 4);
  assert!(compare(&p, &q).is_empty());
  assert!(compare(&p, &p).is_empty());
  let empty = Project::default();
  assert_eq!(compare(&p, &empty).len(), 3);
  assert!(compare(&p, &empty).iter().all(|row| row.after.is_none()));
  assert!(compare(&empty, &p).iter().all(|row| row.before.is_none()));
}

#[test]
fn swaps_follow_the_participants_and_removals_use_the_old_position() {
  let p = film();
  let change = |order: &[usize]| {
    let mut seq = p.sequence(&id("film")).unwrap().clone();
    seq.shots = order.iter().map(|&i| seq.shots[i].clone()).collect();
    p.edit(&[Edit::Replace {
      id: id("film"),
      object: Object::Sequence(seq),
    }])
    .unwrap()
  };
  let q = change(&[1, 0, 2]);
  let moves = compare(&p, &q);
  assert_eq!(moves.len(), 2);
  assert_eq!(moves[0].placement, id("out"));
  assert_eq!(moves[0].before.as_ref().unwrap().number, 2);
  assert_eq!(moves[0].after.as_ref().unwrap().number, 1);
  let removed = compare(&p, &change(&[0, 2]));
  assert_eq!(removed.len(), 1);
  assert!(removed[0].after.is_none());
  assert_eq!(removed[0].destination().unwrap().2, Time::seconds(5));
}

#[test]
fn a_transition_uses_its_middle_and_the_hard_cut_uses_its_boundary() {
  let p = film();
  let q = edit(
    &p,
    json!([{"op":"set_transition","id":"film","placement":"out",
    "transition":{"from":"first","duration":Time::millis(800)}}]),
  );
  let rows = compare(&p, &q);
  assert_eq!(rows.len(), 1);
  let row = &rows[0];
  assert_eq!(row.placement, id("out"));
  let left = row.before.as_ref().unwrap();
  let right = row.after.as_ref().unwrap();
  assert_eq!(left.ranges[0].duration, Time::millis(40));
  assert_eq!(left.at, Some(Time::seconds(4)));
  assert_eq!(right.ranges[0].duration, Time::millis(800));
  assert_eq!(right.at, Some(Time::millis(3600)));
}
