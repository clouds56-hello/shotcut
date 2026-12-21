use review_core::*;
use serde_json::{Value, json};

fn id(s: &str) -> Id {
  s.parse().unwrap()
}
fn apply(p: &Project, edits: Value) -> Project {
  p.edit(&serde_json::from_value::<Vec<Edit>>(edits).unwrap())
    .unwrap()
}
fn film() -> Project {
  let size = json!({"width":320,"height":180});
  let d = Time::seconds(4);
  let half = Time::seconds(2);
  let span = json!({"start":Time::ZERO,"duration":d});
  apply(
    &Project::default(),
    json!([
      {"op":"create","id":"ink","name":"Words","object":{"kind":"title","size":size,"text":"Wind","font_size":30}},
      {"op":"create","id":"card","name":"Inlay","object":{"kind":"scene_2d","size":size,"duration":d,"layers":[
        {"id":"words","source":"ink","span":span,"transform":size}
      ]}},
      {"op":"create","id":"spread","name":"Book","object":{"kind":"scene_2d","size":size,"duration":d,"layers":[
        {"id":"left","source":"card","span":span,"transform":size},
        {"id":"right","source":"card","visible":false,"span":span,"transform":size,
          "time_map":[{"at":Time::ZERO,"input":Time::ZERO},{"at":d,"input":half}]}
      ]}},
      {"op":"create","id":"open","name":"Two copies","object":{"kind":"shot","size":size,"source":"spread","duration":d}},
      {"op":"create","id":"close","name":"One copy","object":{"kind":"shot","size":size,"source":"card","duration":half}},
      {"op":"create","id":"film","name":"Pages","object":{"kind":"sequence","size":size,"frame_duration":{"ticks":1,"scale":24},
        "shots":[{"id":"a","shot":"open"},{"id":"b","shot":"close","transition":{"from":"a","duration":{"ticks":1,"scale":1}}},{"id":"c","shot":"open"}]}}
    ]),
  )
}

#[test]
fn the_selected_transition_side_and_nested_use_survive_a_reorder() {
  let p = film();
  let at = Time::new(7, 2).unwrap();
  let mut ask = PointRequest {
    sequence: id("film"),
    at,
    placement: None,
    layer: Some(ReviewLayer {
      scene: id("card"),
      layer: id("words"),
      via: None,
      post: None,
    }),
  };
  let b = p.review_point(&ask).unwrap();
  assert_eq!(b.side, ShotSide::Incoming);
  assert_eq!(b.placement, id("b"));
  assert_eq!(b.local, Time::millis(500));
  assert_eq!(b.scene_at, Some(b.local));
  assert_eq!(b.layer.as_ref().unwrap().via, Some(vec![]));
  ask.placement = Some(id("a"));
  let error = p.review_point(&ask).unwrap_err();
  assert!(error.to_string().contains("more than once"));
  ask.layer.as_mut().unwrap().via = Some(vec![id("right")]);
  let a = p.review_point(&ask).unwrap();
  assert_eq!(a.side, ShotSide::Outgoing);
  assert_eq!(a.local, at);
  assert_eq!(a.scene_at, Some(Time::new(7, 4).unwrap()));
  assert_eq!(p.review_point(&a.request()).unwrap(), a);
  let mut seq = p.sequence(&id("film")).unwrap().clone();
  seq.shots[1].transition = None;
  seq.shots.rotate_left(1);
  let changed = p
    .edit(&[Edit::Replace {
      id: id("film"),
      object: Object::Sequence(seq.clone()),
    }])
    .unwrap();
  let moved = a.locate(&changed).unwrap();
  assert_eq!(moved.at, Time::new(19, 2).unwrap());
  assert_eq!(moved.side, ShotSide::Single);
  assert_eq!(moved.local, at);
  assert_eq!(moved.scene_at, a.scene_at);
  assert_eq!(b.locate(&changed).unwrap().at, b.local);
  seq.shots[2].shot = id("close");
  let short = p
    .edit(&[Edit::Replace {
      id: id("film"),
      object: Object::Sequence(seq.clone()),
    }])
    .unwrap();
  assert!(a.locate(&short).is_err());
  seq.shots.pop();
  let gone = p
    .edit(&[Edit::Replace {
      id: id("film"),
      object: Object::Sequence(seq),
    }])
    .unwrap();
  assert!(a.locate(&gone).is_err());
  ask.placement = Some(id("c"));
  assert!(p.review_point(&ask).is_err());
  ask.placement = Some(id("a"));
  ask.at = Time::seconds(4);
  assert!(p.review_point(&ask).is_err());
  ask.at = at;
  ask.layer.as_mut().unwrap().layer = id("gone");
  assert!(p.review_point(&ask).is_err());
}
