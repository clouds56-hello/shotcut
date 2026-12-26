use review_core::*;
use serde_json::json;

fn id(s: &str) -> Id {
  s.parse().unwrap()
}
fn step() -> Time {
  Time::new(1001, 30000).unwrap()
}
fn render() -> Media {
  let frames = FrameSequence {
    size: Size {
      width: 640,
      height: 360,
    },
    frame_duration: step(),
    members: (0..12u64)
      .map(|n| SourceIdentity {
        bytes: n + 1,
        sample_sha256: format!("{n:064x}"),
        sha256: Some(format!("{:064x}", n + 10)),
      })
      .collect(),
  };
  Media {
    path: "sparks/warm.0998.PNG".into(),
    folder: Some(id("renders")),
    identity: frames.identity(),
    media: MediaKind::Frames(frames),
  }
}

fn project(media: Media) -> Result<Project, Error> {
  Project::default().edit(&[Edit::Create {
    id: id("embers"),
    name: "Embers".into(),
    object: Object::Media(media),
  }])
}

#[test]
fn picture_inputs_follow_film_trims_textures_and_the_finishing_clock() -> Result<(), Error> {
  let p = project(render())?;
  let size = json!({"width":640,"height":360});
  let t = Time::millis;
  let layer = |id: &str, source: &str, start: u64, duration: u64| {
    json!({
      "id":id,"source":source,"span":{"start":t(start),"duration":t(duration)},
      "transform":{"width":640,"height":360}
    })
  };
  let mut hidden = layer("disabled", "embers", 0, 250);
  hidden["visible"] = json!(false);
  let mut screen = layer("panel", "display", 0, 1000);
  screen["material"] = json!({"texture":"selected"});
  let changes = json!([
    {"op":"create","id":"display","name":"Screen","object":{"kind":"geometry","shape":"panel"}},
    {"op":"create","id":"rush","name":"Water","object":{"kind":"media","path":"river.mp4","media":{
      "kind":"video","size":size,"duration":t(2000),"has_audio":false}}},
    {"op":"create","id":"inner","name":"River","object":{"kind":"shot","size":size,"duration":t(2000),"source":"rush","post":[
      {"kind":"overlay","layer":layer("late","embers",1500,250)},
      {"kind":"overlay","layer":hidden}
    ]}},
    {"op":"create","id":"selected","name":"Earlier","object":{"kind":"clip","source":"inner","span":{"start":t(500),"duration":t(1000)}}},
    {"op":"create","id":"set","name":"Display","object":{"kind":"scene_3d","size":size,"duration":t(1000),"layers":[screen]}},
    {"op":"create","id":"outer","name":"Seen","object":{"kind":"shot","size":size,"duration":t(1000),"source":"set",
      "time_map":[{"at":t(0),"input":t(0)},{"at":t(1000),"input":t(0)}],
      "post":[{"kind":"overlay","layer":layer("one","embers",650,200)},{"kind":"overlay","layer":layer("two","embers",750,250)}]}},
    {"op":"create","id":"film","name":"Screen","object":{"kind":"sequence","size":size,"frame_duration":t(40),"shots":[
      {"id":"screen","shot":"outer"},{"id":"water","shot":"inner"}]}}
  ]);
  let p = p.edit(&serde_json::from_value::<Vec<Edit>>(changes).unwrap())?;
  let inputs = p.picture_inputs(&id("outer"))?;
  assert_eq!(inputs.len(), 3);
  assert_eq!(inputs[&id("embers")], SourceType::Frames);
  assert_eq!(inputs[&id("display")], SourceType::Geometry);
  assert_eq!(inputs[&id("rush")], SourceType::Video);
  assert_eq!(p.picture_inputs(&id("selected"))?.len(), 1);
  assert_eq!(p.video_windows(&id("outer"))?.len(), 1);
  let overview = p.shot_overview(&id("film"))?;
  assert_eq!(overview.indices(ShotFeature::Frames), [0, 1]);
  assert_eq!(overview.indices(ShotFeature::Video), [0, 1]);
  assert!(overview.indices(ShotFeature::Artwork).is_empty());
  let counts = overview.setup(0).unwrap().inputs.unwrap();
  assert_eq!((counts.frames, counts.video, counts.models), (1, 1, 1));
  assert!(p.picture_inputs(&id("film")).is_err());
  Ok(())
}

#[test]
fn exact_clock_survives_a_half_frame_in_point_and_a_hold() {
  let media = render();
  let zero = Time::ZERO;
  let n = |k| step().times(k).unwrap();
  let half = Time::new(1001, 60000).unwrap();
  let p = project(media.clone()).unwrap();
  let size = json!({"width":640,"height":360});
  let edits = json!([
    {"op":"create","id":"trail","name":"Trail","object":{"kind":"clip","source":"embers","span":{"start":half,"duration":n(7)}}},
    {"op":"create","id":"take","name":"Hold","object":{"kind":"shot","source":"trail","duration":n(5),"size":size,
      "time_map":[{"at":zero,"input":zero},{"at":n(1),"input":n(2)},{"at":n(3),"input":n(2)},{"at":n(5),"input":n(4)}]}},
    {"op":"create","id":"film","name":"Hold test","object":{"kind":"sequence","shots":[{"id":"one","shot":"take"}],"frame_duration":step(),"size":size}}
  ]);
  let p = p
    .edit(&serde_json::from_value::<Vec<Edit>>(edits).unwrap())
    .unwrap();
  let roundtrip: Media = serde_json::from_slice(&serde_json::to_vec(&media).unwrap()).unwrap();
  assert_eq!(media, roundtrip);
  let original = id("embers");
  let clip = id("trail");
  assert_eq!(p.duration(&original).unwrap(), Some(n(12)));
  for i in 0..12 {
    let at = n(i);
    let member = p.render_member(&original, at).unwrap();
    assert_eq!(member.number, 998 + i);
    assert_eq!(member.index, i as usize);
    assert_eq!(member.at, at);
    assert_eq!(member.path, format!("sparks/warm.{:04}.PNG", 998 + i));
    let before = n(i + 1).minus(Time::new(1, 90000).unwrap()).unwrap();
    let (last, still) = media.frame_member(before).unwrap();
    assert_eq!(member, last);
    assert_eq!(still.path, member.path);
    assert_eq!(still.folder, media.folder);
    assert_eq!(still.identity.unwrap().bytes, i + 1);
  }
  assert!(media.frame_member(n(12)).is_none());
  assert!(p.render_member(&original, n(12)).is_err());
  assert_eq!(p.render_member(&clip, Time::ZERO).unwrap().index, 0);
  assert_eq!(p.render_member(&clip, half).unwrap().index, 1);
  assert!(p.render_member(&clip, n(7)).is_err());
  for i in [1, 2, 3] {
    let frame = p.frame(&id("film"), n(i)).unwrap();
    let sample = frame.sources()[0];
    assert_eq!(sample.media, original);
    assert_eq!(
      p.render_member(&sample.media, sample.at).unwrap().number,
      1000
    );
  }
  let index = SourceIndex::new(&p);
  let filter = SourceFilter {
    content: Some(SourceType::Frames),
    ..Default::default()
  };
  let results = index
    .select(
      &SearchTerms::new("png warm.1002"),
      &filter,
      SourceOrder::default(),
      None,
    )
    .unwrap();
  assert_eq!(results.len(), 2);
  for result in &results {
    let member = result.frame.as_ref().unwrap();
    assert_eq!(member.number, 1002);
    assert_eq!(member.at, n(4));
    let at = result.at.unwrap();
    assert_eq!(
      at,
      if *result.id == clip {
        n(4).minus(half).unwrap()
      } else {
        n(4)
      }
    );
    assert_eq!(&p.render_member(result.id, at).unwrap(), member);
  }
  let last = index
    .find(&SearchTerms::new("WARM.1009.png"))
    .collect::<Vec<_>>();
  assert_eq!(last.len(), 1);
  assert_eq!(last[0].id, &original);
  assert_eq!(last[0].at, Some(n(11)));
  assert!(
    index
      .find(&SearchTerms::new("cold.1009.png"))
      .next()
      .is_none()
  );
  let first = index.find(&SearchTerms::new("trail #998")).next().unwrap();
  assert_eq!(first.id, &clip);
  assert_eq!(first.at, Some(Time::ZERO));
  let labels = SourceIndex::with_folder_labels(&p, |_| Some("Warm light"));
  for query in [
    "renders/sparks/warm.1002.png",
    "Warm light/sparks/warm.1002.PNG",
    "＃１００２",
    "1002.PNG",
  ] {
    let matches = labels.find(&SearchTerms::new(query)).collect::<Vec<_>>();
    assert_eq!(matches.len(), 2, "{query}");
    assert!(
      matches
        .iter()
        .all(|hit| hit.frame.as_ref().unwrap().number == 1002)
    );
  }
  for query in [
    "cold/sparks/warm.1002.png",
    "1002",
    "trail #1007",
    "trail warm.1008.png",
  ] {
    assert!(
      labels.find(&SearchTerms::new(query)).next().is_none(),
      "{query}"
    );
  }
  let renamed = p
    .edit(&[Edit::Rename {
      id: original.clone(),
      name: "Embers 1002".into(),
    }])
    .unwrap();
  let by_year = SourceIndex::new(&renamed);
  let hits = by_year.find(&SearchTerms::new("1002")).collect::<Vec<_>>();
  assert!(!hits.is_empty());
  assert!(
    hits
      .iter()
      .all(|hit| hit.frame.is_none() && hit.at.is_none())
  );
}

#[test]
fn member_order_and_full_identities_belong_to_the_render() {
  let good = render();
  let mut renamed = good.clone();
  renamed.path = "renamed-2999.png".into();
  if let MediaKind::Frames(ref mut pass) = renamed.media {
    pass.frame_duration = Time::new(1, 48).unwrap();
  }
  assert!(project(renamed).is_ok());
  for name in [
    "file.png",
    "image.0000.jpg",
    "../a0000.png",
    "a18446744073709551615.png",
  ] {
    let mut broken = good.clone();
    broken.path = name.to_owned();
    assert!(project(broken).is_err(), "{name}");
  }
  for corruption in 0..7 {
    let mut broken = good.clone();
    let MediaKind::Frames(ref mut f) = broken.media else {
      unreachable!()
    };
    let members = std::sync::Arc::make_mut(&mut f.members);
    match corruption {
      0 => members.swap(2, 3),
      1 => members[2].sha256 = None,
      2 => members[2].bytes = u64::MAX,
      3 => f.frame_duration = Time::ZERO,
      4 => f.frame_duration = Time::seconds(u64::MAX),
      5 => f.members = Default::default(),
      _ => broken.identity = None,
    }
    assert!(project(broken).is_err(), "corruption {corruption}");
  }
  assert_eq!(
    NumberedPng::parse("clip/smoke-9999.png")
      .unwrap()
      .member(1)
      .unwrap(),
    "clip/smoke-10000.png"
  );
  assert_eq!(
    NumberedPng::parse("clip/smoke-9999.png").unwrap().label(),
    "smoke"
  );
}
