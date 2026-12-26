use review_core::{Id, Project, ShotFeature, Time};
use serde_json::json;

fn id(v: &str) -> Id {
  v.parse().unwrap()
}

fn example() -> Project {
  let size = json!({"width":640,"height":360});
  let duration = Time::seconds(2);
  let span = json!({"start":Time::ZERO,"duration":duration});
  let layer = |id: &str, z: f64, visible: bool| {
    json!({
      "id":id,"source":"art","span":span,"visible":visible,
      "transform":{"width":200,"height":100,"z":z}
    })
  };
  let shot = |source: &str| json!({"kind":"shot","source":source,"size":size,"duration":duration});
  let mut close = shot("flat");
  close["camera"] = json!({"projection":{"kind":"perspective","distance":800},"lens":{"focus_distance":730,"aperture":0}});
  serde_json::from_value(json!({"objects":{
    "art":{"name":"Sign","object":{"kind":"media","path":"art.png","media":{"kind":"image","size":size}}},
    "flat":{"name":"Cards","object":{"kind":"scene_2d","size":size,"duration":duration,"layers":[
      layer("near",30.,true),layer("logo",30.,true),layer("back",-10.,false)
    ]}},
    "stage":{"name":"Set","object":{"kind":"scene_3d","size":size,"duration":duration,"layers":[
      layer("a",0.,true),layer("b",-0.,true)
    ]}},
    "close":{"name":"Near","object":close},
    "wide":{"name":"Wide","object":shot("stage")},
    "print":{"name":"Filmed","object":{"kind":"clip","source":"wide","span":span}},
    "insert":{"name":"Insert","object":shot("print")},
    "film":{"name":"Sequence","object":{"kind":"sequence","size":size,"frame_duration":Time::millis(40),"shots":[
      {"id":"one","shot":"close"},{"id":"two","shot":"wide","transition":{"from":"one","duration":Time::millis(400)}},
      {"id":"three","shot":"close"},{"id":"four","shot":"insert"}
    ]}}
  }})).unwrap()
}

#[test]
fn the_direct_scene_camera_and_lens_have_independent_properties() {
  let p = example();
  let f = id("film");
  let view = p.shot_overview(&f).unwrap();
  let n = |feature| view.indices(feature);
  assert_eq!(n(ShotFeature::Scene3D), [1]);
  assert_eq!(n(ShotFeature::Artwork), [0, 1, 2, 3]);
  for i in 0..4 {
    let count = view.setup(i).unwrap().inputs.unwrap();
    assert_eq!(count.images, 1);
    assert!(count.artwork_only());
  }
  assert!(n(ShotFeature::Video).is_empty());
  assert!(n(ShotFeature::Frames).is_empty());
  for feature in [
    ShotFeature::MultipleZ,
    ShotFeature::Perspective,
    ShotFeature::Lens,
  ] {
    assert_eq!(n(feature), [0, 2]);
  }
  let s = view.setup(0).unwrap().scene.unwrap();
  assert_eq!(
    (s.spatial, s.layers, s.z_levels, s.z_range),
    (false, 3, 2, Some([-10., 30.]))
  );
  let stage = view.setup(1).unwrap().scene.unwrap();
  assert!(stage.spatial);
  assert_eq!(stage.z_levels, 1);
  assert!(view.setup(3).unwrap().scene.is_none());
  assert!(view.setup(4).is_none());
  let original = serde_json::to_value(&p).unwrap();
  assert_eq!(original.as_object().unwrap().len(), 1);
  assert_eq!(serde_json::from_value::<Project>(original).unwrap(), p);
}

#[test]
fn filter_rows_round_trip_through_the_original_numbers_after_an_edit() {
  let p = example();
  let f = id("film");
  let setup = p.shot_overview(&f).unwrap();
  let all = setup.rows(None);
  let lenses = setup.rows(Some(ShotFeature::Lens));
  assert_eq!((all.len(), all.index(3), all.row(4)), (4, Some(3), None));
  assert_eq!(
    (lenses.len(), lenses.index(1), lenses.row(2)),
    (2, Some(2), Some(1))
  );
  assert_eq!((lenses.row(1), lenses.index(2)), (None, None));
  let next = p
    .edit(&[serde_json::from_value(json!({"op":"set_lens","id":"close","lens":null})).unwrap()])
    .unwrap();
  let changed = next.shot_overview(&f).unwrap();
  assert!(changed.rows(Some(ShotFeature::Lens)).is_empty());
  assert_eq!(changed.counts()[&ShotFeature::Perspective], 2);
  assert_eq!(setup.counts()[&ShotFeature::Lens], 2);
  assert_eq!(p.cut_list(&f).unwrap(), next.cut_list(&f).unwrap());
}

fn nested(offset_instances: bool) -> Project {
  let mut data = serde_json::to_value(example()).unwrap();
  let mut source = "art".to_string();
  for depth in (0..16).rev() {
    let duration = Time::seconds(2 << depth);
    let instance = |id, offset| {
      json!({
        "id":id, "source":source, "span":{"start":Time::ZERO,"duration":duration},
        "offset":offset, "transform":{"width":40,"height":40}
      })
    };
    let pair = [
      instance("left", Time::ZERO),
      instance(
        "right",
        if offset_instances {
          duration
        } else {
          Time::ZERO
        },
      ),
    ];
    source = format!("pair-{depth}");
    data["objects"][&source] = json!({"name":source,"object":{
      "kind":"scene_2d","size":{"width":80,"height":40},"duration":duration,"layers":pair
    }});
  }
  data["objects"]["close"]["object"]["source"] = json!(source);
  serde_json::from_value(data).unwrap()
}

#[test]
fn identical_subtrees_are_shared_and_an_exhausted_walk_never_reports_partial_inputs() {
  let film = id("film");
  let same = nested(false);
  assert_eq!(same.picture_inputs(&id("close")).unwrap().len(), 1);
  let shifted = nested(true);
  assert!(shifted.picture_inputs(&id("close")).is_err());
  let overview = shifted.shot_overview(&film).unwrap();
  assert_eq!(overview.rows(None).len(), 4);
  assert_eq!(overview.indices(ShotFeature::Artwork), [1, 3]);
  assert!(overview.setup(0).unwrap().inputs.is_none());
  assert!(overview.setup(2).unwrap().inputs.is_none());
}
