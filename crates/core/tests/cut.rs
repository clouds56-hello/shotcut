use review_core::*;
use serde_json::json;

fn id(name: &str) -> Id {
  name.parse().unwrap()
}

fn room() -> Project {
  let edits = json!([
    {"op":"create","id":"film","name":"Film","object":{
      "kind":"sequence","size":{"width":640,"height":360},"frame_duration":{"ticks":1,"scale":25},
      "shots":[{"id":"one","shot":"intro"},{"id":"two","shot":"wide"},{"id":"three","shot":"detail"}],
      "audio":[{"id":"score","source":"song","span":{"start":{"ticks":0,"scale":1},"duration":{"ticks":6,"scale":1}}}]
    }},
    {"op":"create","id":"intro","name":"Intro","object":{"kind":"shot","source":"turn","size":{"width":640,"height":360},"duration":{"ticks":2,"scale":1}}},
    {"op":"create","id":"wide","name":"Wide","object":{"kind":"shot","source":"room","size":{"width":640,"height":360},"duration":{"ticks":2,"scale":1}}},
    {"op":"create","id":"detail","name":"Detail","object":{"kind":"shot","source":"room","size":{"width":640,"height":360},"duration":{"ticks":2,"scale":1},"camera":{"zoom":2.0}}},
    {"op":"create","id":"room","name":"Room","object":{"kind":"scene_2d","size":{"width":640,"height":360},"duration":{"ticks":2,"scale":1},"layers":[
      {"id":"shelf","source":"art","span":{"start":{"ticks":0,"scale":1},"duration":{"ticks":2,"scale":1}},"transform":{"width":100,"height":50}}
    ]}},
    {"op":"create","id":"turn","name":"Selection","object":{"kind":"clip","source":"video","span":{"start":{"ticks":3,"scale":2},"duration":{"ticks":2,"scale":1}}}},
    {"op":"create","id":"video","name":"Camera","object":{"kind":"media","path":"source.mov","media":{"kind":"video","size":{"width":1280,"height":720},"duration":{"ticks":4,"scale":1}}}},
    {"op":"create","id":"art","name":"Shelf","object":{"kind":"media","path":"shelf.png","media":{"kind":"image","size":{"width":100,"height":50}}}},
    {"op":"create","id":"song","name":"Music","object":{"kind":"media","path":"song.wav","media":{"kind":"audio","duration":{"ticks":6,"scale":1}}}}
  ]);
  Project::default()
    .edit(&serde_json::from_value::<Vec<Edit>>(edits).unwrap())
    .unwrap()
}

#[test]
fn a_real_cut_has_independent_clocks_and_no_implicit_video_layer() {
  let project = room();
  let at = |t| project.frame(&id("film"), Time::millis(t)).unwrap();
  let last = at(1999);
  assert_eq!(last.placement, id("one"));
  assert_eq!(last.picture.sources()[0].at, Time::millis(3499));
  assert_eq!(last.picture.sources()[0].clip, Some(id("turn")));
  let wide = at(2000);
  assert_eq!(wide.placement, id("two"));
  assert_eq!(wide.picture.at, Time::ZERO);
  assert_eq!(wide.picture.sources().len(), 1);
  assert_eq!(wide.picture.sources()[0].media, id("art"));
  assert_eq!(wide.audio[0].input.at, Time::seconds(2));
  assert_eq!(at(4000).picture.camera.zoom, 2.0);
  assert!(project.frame(&id("film"), Time::seconds(6)).is_err());
}

fn batch(value: serde_json::Value) -> Vec<Edit> {
  serde_json::from_value(value).unwrap()
}

#[test]
fn shared_space_and_independent_cameras_have_distinct_edit_scopes() {
  let base = room();
  let moved=base.edit(&batch(json!([
    {"op":"set_transform","id":"room","layer":"shelf","transform":{"x":20,"width":100,"height":50}}
  ]))).unwrap();
  let camera=moved.edit(&batch(json!([
    {"op":"set_camera","id":"detail","camera":{"x":20,"zoom":3.0,"projection":{"kind":"perspective","distance":500}}}
  ]))).unwrap();
  let picture = |p: &Project, name: &str| p.picture(&id(name), Time::ZERO).unwrap();
  for name in ["wide", "detail"] {
    assert_ne!(picture(&base, name), picture(&moved, name));
    assert_eq!(
      picture(&moved, name).content,
      picture(&camera, name).content
    );
  }
  assert_eq!(picture(&base, "intro"), picture(&camera, "intro"));
  assert_eq!(picture(&moved, "wide"), picture(&camera, "wide"));
  assert_ne!(picture(&moved, "detail"), picture(&camera, "detail"));
  assert_eq!(camera.users(&id("room")), vec![&id("detail"), &id("wide")]);
  assert_eq!(camera.diff(&base).len(), 2);
  let restore = camera.restore(&id("detail"), Some(base.get(&id("detail")).unwrap()));
  assert_eq!(camera.edit(&restore).unwrap(), moved);
  let reordered = camera
    .edit(&batch(json!([
      {"op":"reorder","id":"film","order":["three","one","two"]}
    ])))
    .unwrap();
  let cuts = reordered.cuts(&id("film")).unwrap();
  assert_eq!(cuts[0].placement, id("three"));
  assert_eq!(cuts[0].shot, id("detail"));
  assert_eq!(cuts[1].span.start, Time::seconds(2));
  assert_eq!(
    reordered.frame(&id("film"), Time::ZERO).unwrap().picture,
    picture(&camera, "detail")
  );
  assert_eq!(
    serde_json::from_slice::<Project>(&serde_json::to_vec(&reordered).unwrap()).unwrap(),
    reordered
  );
}

#[test]
fn a_filmed_clip_keeps_its_camera_and_clock_and_cannot_reference_itself() {
  let base = room();
  let clip = json!({"op":"create","id":"insert","name":"Filmed","object":{
    "kind":"clip","source":"detail","span":{"start":{"ticks":1,"scale":2},"duration":{"ticks":1,"scale":1}}
  }});
  let shot = |source: &str| {
    json!({"op":"replace","id":source,"object":{
      "kind":"shot","source":"insert","size":{"width":640,"height":360},"duration":{"ticks":1,"scale":1}
    }})
  };
  let filmed = base
    .edit(&batch(
      json!([clip,shot("intro"),{"op":"replace","id":"film","object":{
        "kind":"sequence","size":{"width":640,"height":360},"frame_duration":{"ticks":1,"scale":25},
        "shots":[{"id":"one","shot":"intro"}]
      }}]),
    ))
    .unwrap();
  let picture = filmed.picture(&id("intro"), Time::millis(250)).unwrap();
  let Content::Filmed { picture: inner, .. } = picture.content else {
    panic!("lost filmed input")
  };
  assert_eq!(
    *inner,
    base.picture(&id("detail"), Time::millis(750)).unwrap()
  );
  let clip_at = Time::millis(250);
  let inspected = filmed.inspection_picture(&id("insert"), clip_at).unwrap();
  assert_eq!(inspected, *inner);
  assert_eq!(
    inspected,
    filmed
      .inspection_picture(&id("detail"), Time::millis(750))
      .unwrap()
  );
  assert!(matches!(
    filmed
      .inspection_picture(&id("intro"), clip_at)
      .unwrap()
      .content,
    Content::Filmed { .. }
  ));
  assert!(matches!(
    filmed
      .source_picture(&id("insert"), clip_at)
      .unwrap()
      .content,
    Content::Filmed { .. }
  ));
  assert!(
    filmed
      .inspection_picture(&id("insert"), Time::millis(1000))
      .is_err()
  );
  let uses = filmed.occurrences(&id("art")).unwrap();
  assert_eq!(uses.len(), 1);
  assert_eq!(uses[0].layers, [id("shelf")]);
  assert_eq!(uses[0].offset, Time::millis(500));
  assert_eq!(
    uses[0].sequence_time(Time::millis(750)).unwrap(),
    Some(Time::millis(250))
  );
  let err = base
    .edit(&batch(json!([clip, shot("detail")])))
    .unwrap_err();
  assert!(
    matches!(err,Error::Cycle(ref path) if path.contains("detail") && path.contains("insert"))
  );
}

#[test]
fn invalid_batches_never_leak_partial_edits() {
  let base = room();
  let original = serde_json::to_vec(&base).unwrap();
  for edit in [
    json!({"op":"remove","id":"video"}),
    json!({"op":"reorder","id":"film","order":["one","one","three"]}),
    json!({"op":"set_camera","id":"room","camera":{"zoom":2}}),
    json!({"op":"set_camera","id":"wide","camera":{"zoom":0}}),
    json!({"op":"replace","id":"intro","object":{"kind":"shot","source":"song","size":{"width":2,"height":2},"duration":{"ticks":2,"scale":1}}}),
    json!({"op":"replace","id":"turn","object":{"kind":"clip","source":"video","span":{"start":{"ticks":3,"scale":1},"duration":{"ticks":2,"scale":1}}}}),
    json!({"op":"replace","id":"art","object":{"kind":"media","path":"../bad.png","media":{"kind":"image","size":{"width":2,"height":2}}}}),
  ] {
    let edits = batch(json!([{"op":"rename","id":"film","name":"Changed"},edit]));
    assert!(base.edit(&edits).is_err(), "{edit}");
    assert_eq!(serde_json::to_vec(&base).unwrap(), original);
  }
  let mut value = serde_json::to_value(&base).unwrap();
  value["objects"]["room"]["object"]["camera"] = json!({"zoom":2});
  assert!(serde_json::from_value::<Project>(value).is_err());
  assert!(serde_json::from_str::<Project>(r#"{"objects":{}}"#).is_ok());
}

#[test]
fn invalid_reload_or_duplicate_identity_is_rejected() {
  let duplicate = r#"{"objects":{
    "a":{"name":"First","object":{"kind":"media","path":"a.png","media":{"kind":"image","size":{"width":8,"height":8}}}},
    "a":{"name":"Last","object":{"kind":"media","path":"a.png","media":{"kind":"image","size":{"width":8,"height":8}}}}
  }}"#;
  assert!(serde_json::from_str::<Project>(duplicate).is_err());
  let mut value = serde_json::to_value(room()).unwrap();
  value["objects"]["intro"]["object"]["source"] = json!("absent");
  assert!(serde_json::from_value::<Project>(value).is_err());
}

#[test]
fn shared_and_embedded_motion_use_the_same_curve_and_resolve_local_time() {
  let base = room();
  let animation = json!({"duration":{"ticks":2,"scale":1},"channels":[
    {"property":"x","keys":[{"at":{"ticks":0,"scale":1},"value":0.,"easing":"smooth"},{"at":{"ticks":2,"scale":1},"value":64.}]}
  ]});
  let mut value = serde_json::to_value(&base).unwrap();
  let objects = &mut value["objects"];
  let mut asset = animation.clone();
  asset["kind"] = json!("animation");
  objects["move"] = json!({"name":"Drift","object":asset});
  for shot in ["wide", "detail"] {
    objects[shot]["object"]["motion"] = json!({"kind":"asset","id":"move"})
  }
  objects["room"]["object"]["layers"][0]["motion"] = json!({"kind":"inline","animation":animation});
  let scene: Project = serde_json::from_value(value.clone()).unwrap();
  for shot in ["wide", "detail"] {
    let evaluated = scene.picture(&id(shot), Time::millis(500)).unwrap();
    assert_eq!(evaluated.camera.x, 10.);
    let Content::Scene { layers, .. } = evaluated.content else {
      panic!()
    };
    assert_eq!(layers[0].transform.x, 10.);
    assert_eq!(scene.shot(&id(shot)).unwrap().camera.x, 0.);
  }
  assert_eq!(scene.users(&id("move")).len(), 2);
  let bad =
    &mut value["objects"]["room"]["object"]["layers"][0]["motion"]["animation"]["channels"][0];
  bad["property"] = json!("zoom");
  bad["keys"][0]["value"] = json!(1.);
  let error = serde_json::from_value::<Project>(value).unwrap_err();
  assert!(error.to_string().contains("incompatible animation target"));
}

#[test]
fn inspect_sources_and_follow_indirect_and_shared_uses() {
  let project = room();
  let before = project.clone();
  assert_eq!(
    project.dependents(&id("art")).unwrap(),
    ["room", "wide", "detail", "film"]
      .map(id)
      .into_iter()
      .collect()
  );
  assert_eq!(
    project.affected_by(["art", "song", "wide", "removed"].map(id)),
    ["art", "room", "wide", "detail", "song", "film", "removed"]
      .map(id)
      .into_iter()
      .collect()
  );
  let Content::Media { input, .. } = project.source_at(&id("turn"), Time::millis(250)).unwrap()
  else {
    panic!()
  };
  assert_eq!(input.media, id("video"));
  assert_eq!(input.at, Time::millis(1750));
  assert!(project.source_at(&id("turn"), Time::seconds(2)).is_err());
  assert!(project.source_at(&id("song"), Time::ZERO).is_err());
  assert!(project.source_sound(&id("turn")).unwrap().is_none());
  assert_eq!(
    project
      .source_sound(&id("song"))
      .unwrap()
      .unwrap()
      .span
      .duration,
    Time::seconds(6)
  );
  assert_eq!(project, before);
}

#[test]
fn trace_clips_and_sounds_through_trims_and_repeated_placements() {
  let project=room().edit(&batch(json!([
    {"op":"create","id":"stage","name":"Stage","object":{"kind":"scene_2d",
      "size":{"width":640,"height":360},"duration":{"ticks":3,"scale":1},"layers":[
       {"id":"before","source":"turn","span":{"start":{"ticks":0,"scale":1},"duration":{"ticks":1,"scale":2}},"transform":{"width":320,"height":180}},
       {"id":"pane","source":"turn","span":{"start":{"ticks":1,"scale":2},"duration":{"ticks":3,"scale":2}},"offset":{"ticks":1,"scale":4},"transform":{"width":320,"height":180}},
       {"id":"hidden","source":"turn","span":{"start":{"ticks":3,"scale":2},"duration":{"ticks":1,"scale":1}},"visible":false,"transform":{"width":320,"height":180}}
    ]}},
    {"op":"create","id":"test","name":"Test","object":{"kind":"shot","source":"stage","offset":{"ticks":1,"scale":1},"duration":{"ticks":1,"scale":1},"size":{"width":640,"height":360}}},
    {"op":"create","id":"other","name":"Other","object":{"kind":"sequence","size":{"width":640,"height":360},"frame_duration":{"ticks":1,"scale":25},
      "shots":[{"id":"a","shot":"test"},{"id":"b","shot":"test"}],
      "audio":[{"id":"voice","source":"song","span":{"start":{"ticks":1,"scale":2},"duration":{"ticks":1,"scale":1}},"offset":{"ticks":2,"scale":1}}]
    }}
  ]))).unwrap();
  let video = project.occurrences(&id("video")).unwrap();
  assert_eq!(video.len(), 5);
  assert_eq!(video[0].sequence, id("film"));
  assert_eq!(video[0].offset, Time::millis(1500));
  for (i, placement) in ["a", "b"].into_iter().enumerate() {
    let active = &video[i * 2 + 1];
    assert_eq!(active.placement, id(placement));
    assert_eq!(active.layers, [id("pane")]);
    assert_eq!(active.offset, Time::millis(2250));
    assert_eq!(active.span.duration, Time::seconds(1));
    let t = active.sequence_time(Time::millis(2500)).unwrap().unwrap();
    assert_eq!(t, Time::millis(i as u64 * 1000 + 250));
    let frame = project.frame(&active.sequence, t).unwrap();
    assert_eq!(frame.picture.sources()[0].at, Time::millis(2500));
    assert!(active.sequence_time(Time::millis(3250)).unwrap().is_none());
    assert!(active.sequence_time(Time::millis(2249)).unwrap().is_none());
    let disabled = &video[i * 2 + 2];
    assert!(!disabled.enabled);
    assert_eq!(disabled.layers, [id("hidden")]);
    assert_eq!(disabled.span.duration, Time::millis(500));
  }
  let sounds = project.occurrences(&id("song")).unwrap();
  assert_eq!(sounds.len(), 2);
  assert!(sounds[1].shot.is_none());
  assert_eq!(
    sounds[1].sequence_time(Time::millis(2400)).unwrap(),
    Some(Time::millis(900))
  );
  assert!(project.occurrences(&id("missing")).is_err());
}

#[test]
fn transitions_keep_both_shot_clocks_while_music_stays_in_sequence_time() {
  let base = room();
  let transition = json!({"op":"set_transition","id":"film","placement":"two","transition":{
    "from":"one","duration":{"ticks":4,"scale":5},"easing":"smooth"}});
  let music = json!({"op":"set_audio","id":"film","audio":[{"id":"score","source":"song",
    "span":{"start":{"ticks":0,"scale":1},"duration":{"ticks":5,"scale":1}}}]});
  // Shortening picture cannot silently truncate a song.
  let message = base
    .edit(&batch(json!([transition])))
    .unwrap_err()
    .to_string();
  assert!(
    message.contains("audio placement 'score'") && message.contains("set_audio"),
    "{message}"
  );
  let film = id("film");
  let project = base.edit(&batch(json!([transition, music]))).unwrap();
  let cuts = project.cuts(&film).unwrap();
  assert_eq!(cuts[1].span.start, Time::millis(1200));
  assert_eq!(cuts[2].span.start, Time::millis(3200));
  assert_eq!(project.duration(&film).unwrap(), Some(Time::millis(5200)));
  assert_eq!(base.duration(&film).unwrap(), Some(Time::seconds(6)));
  let at = |ms| project.frame(&film, Time::millis(ms)).unwrap();
  assert!(at(1199).transition.is_none());
  let start = at(1200);
  assert_eq!(start.placement, id("two"));
  assert_eq!(start.picture.at, Time::ZERO);
  assert_eq!(start.transition.as_ref().unwrap().progress, 0.);
  assert_eq!(start.sources().len(), 1);
  assert_eq!(start.sources()[0].media, id("video"));
  let positions = |mut frame: Frame| {
    let visible = frame
      .pictures()
      .map(|(id, _)| id.clone())
      .collect::<Vec<_>>();
    assert_eq!(
      visible,
      frame
        .pictures_mut()
        .map(|(id, _)| id.clone())
        .collect::<Vec<_>>()
    );
    visible
  };
  assert_eq!(positions(start), [id("one")]);
  assert_eq!(positions(at(1400)), [id("one"), id("two")]);
  let mut edge = at(1600);
  edge.transition.as_mut().unwrap().progress = 1.;
  assert_eq!(positions(edge), [id("two")]);
  assert_eq!(at(1400).transition.unwrap().progress, 0.15625);
  let middle = at(1600);
  let outgoing = middle.transition.as_ref().unwrap();
  assert_eq!(outgoing.progress, 0.5);
  assert_eq!(outgoing.placement, id("one"));
  assert_eq!(outgoing.picture.at, Time::millis(1600));
  assert_eq!(middle.picture.at, Time::millis(400));
  assert_eq!(middle.sources()[0].at, Time::millis(3100));
  assert_eq!(middle.sources()[1].at, Time::millis(400));
  assert_eq!(middle.audio[0].input.at, Time::millis(1600));
  let end = at(2000);
  assert!(end.transition.is_none());
  assert_eq!(end.picture.at, Time::millis(800));
  assert_eq!(end.audio[0].input.at, Time::seconds(2));
  assert_eq!(at(3200).placement, id("three"));
  assert!(project.frame(&film, Time::millis(5200)).is_err());
  let occurrences = project.occurrences(&id("art")).unwrap();
  assert_eq!(occurrences[0].span.start, Time::millis(1200));
  assert_eq!(occurrences[1].span.start, Time::millis(3200));
  let data = serde_json::to_value(&project).unwrap();
  assert!(data.get("schedules").is_none());
  let loaded: Project = serde_json::from_value(data).unwrap();
  assert_eq!(loaded, project);
  assert_eq!(loaded.frame(&film, Time::millis(1600)).unwrap(), middle);
}

#[test]
fn a_reorder_cannot_transfer_a_blend_and_three_shots_cannot_overlap() {
  let base = room()
    .edit(&batch(json!([
      {"op":"set_audio","id":"film","audio":[]},
      {"op":"set_transition","id":"film","placement":"two","transition":{"from":"one",
        "duration":{"ticks":3,"scale":4},"blend":{"kind":"wipe","direction":"left","feather":0.08}}}
    ])))
    .unwrap();
  let reorder = json!({"op":"reorder","id":"film","order":["one","three","two"]});
  let join = |from: &str, ticks: u64| {
    json!({"op":"set_transition","id":"film","placement":"three",
    "transition":{"from":from,"duration":{"ticks":ticks,"scale":4}}})
  };
  for bad in [
    reorder.clone(),
    join("one", 1),
    join("two", 6),
    join("two", 0),
    join("two", 8),
  ] {
    let message = base.edit(&batch(json!([bad]))).unwrap_err().to_string();
    assert!(
      message.contains("transition") && message.contains("film"),
      "{message}"
    );
  }
  let adjacent = base.edit(&batch(json!([join("two", 5)]))).unwrap();
  let cut = adjacent.frame(&id("film"), Time::seconds(2)).unwrap();
  assert_eq!(cut.placement, id("three"));
  assert_eq!(cut.transition.unwrap().placement, id("two"));
  let ordered = base
    .edit(&batch(
      json!([reorder,{"op":"set_transition","id":"film","placement":"two","transition":null}]),
    ))
    .unwrap();
  assert_eq!(
    ordered.duration(&id("film")).unwrap(),
    Some(Time::seconds(6))
  );
}

#[test]
fn a_fractional_rate_overlap_has_exact_first_and_last_samples() {
  let tick = Time::new(1001, 30000).unwrap();
  let base = room();
  let shot = |i| Placement {
    id: id(&format!("p-{i}")),
    shot: id("intro"),
    transition: (i != 0).then(|| Transition {
      from: id(&format!("p-{}", i - 1)),
      duration: tick.times(7).unwrap(),
      blend: Blend::Dissolve,
      easing: Easing::Linear,
    }),
  };
  let object = Object::Sequence(Sequence {
    post: Vec::new(),
    size: Size {
      width: 640,
      height: 360,
    },
    frame_duration: tick,
    shots: (0..2000).map(shot).collect(),
    audio: vec![],
  });
  let film = id("film");
  let project = base
    .edit(&[Edit::Replace {
      id: film.clone(),
      object,
    }])
    .unwrap();
  let join = Time::seconds(2)
    .minus(tick.times(7).unwrap())
    .unwrap()
    .times(1999)
    .unwrap();
  let frame = project
    .frame(&film, join.plus(tick.times(6).unwrap()).unwrap())
    .unwrap();
  assert_eq!(frame.placement, id("p-1999"));
  assert_eq!(frame.picture.at, tick.times(6).unwrap());
  let previous = frame.transition.unwrap();
  assert_eq!(previous.picture.at, Time::seconds(2).minus(tick).unwrap());
  assert!((previous.progress - 6. / 7.).abs() < 1e-10);
  assert!(
    project
      .frame(&film, join.plus(tick.times(7).unwrap()).unwrap())
      .unwrap()
      .transition
      .is_none()
  );
}
