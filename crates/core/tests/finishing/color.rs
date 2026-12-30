use super::*;

fn project() -> Project {
  edit()
    .edit(&batch(json!([
      {"op":"create","name":"Silver","id":"table","object":{
        "kind":"media","path":"prints/blue.cube","folder":"card",
        "media":{"kind":"lut_3d","cube":{"edge":17,"min":[0,0,0],"max":[1,1,1]}},
        "identity":{"bytes":100,"sample_sha256":"a".repeat(64),"sha256":"b".repeat(64)}
      }},
      {"op":"insert_post","id":"first","index":1,"effect":{"kind":"grade","id":"sky","grade":{
        "exposure":-0.3,"lut":{"source":"table","amount":0.5}
      }}},
      {"op":"insert_post","id":"film","index":0,"effect":{"kind":"grade","id":"print","grade":{
        "power":[1,1.1,1],"lut":{"source":"table","space":"linear"}
      }}}
    ])))
    .unwrap()
}

#[test]
fn follow_a_static_table_through_a_join_a_nested_clip_and_the_final_pass() -> Result<(), Error> {
  let p = project();
  let film = id("film");
  let table = id("table");
  let uses = p.occurrences(&table)?;
  assert_eq!(p.source_uses(None)?.count(&table), uses.len());
  assert_eq!(uses.len(), 3);
  let at = Time::millis(2700);
  for occurrence in &uses {
    assert_eq!(occurrence.input_time(at)?, Some(Time::ZERO));
    assert_eq!(
      occurrence.sequence_time(Time::ZERO)?,
      Some(occurrence.span.start)
    );
    assert_eq!(occurrence.sequence_time(Time::millis(1))?, None);
    assert_eq!(occurrence.input_time(occurrence.span.end()?)?, None);
  }
  let nested = uses.iter().find(|o| o.placement == id("two")).unwrap();
  assert_eq!(nested.layers, [id("pip")]);
  assert_eq!(nested.layer_owners, [id("last")]);
  assert_eq!(nested.post, Some(id("first")));
  assert_eq!(nested.grade, Some(id("sky")));
  assert_eq!(
    nested.span,
    Span {
      start: Time::millis(2500),
      duration: Time::millis(1500)
    }
  );
  let print = uses.iter().find(|o| o.post == Some(film.clone())).unwrap();
  assert_eq!(print.placement, id("print"));
  assert_eq!(print.span.duration, Time::seconds(5));
  let f = p.frame(&film, at)?;
  let grades = f.grade_uses();
  assert_eq!(grades.len(), 3);
  assert_eq!(grades[0].placement, Some(id("one")));
  assert_eq!(grades[0].pass, id("sky"));
  assert_eq!(grades[0].at, at);
  assert_eq!(grades[1].layers, [id("pip")]);
  assert_eq!(grades[1].layer_owners, nested.layer_owners);
  assert_eq!(grades[1].placement, Some(id("two")));
  assert_ne!(grades[0].at, grades[1].at);
  assert_eq!(grades[2].placement, None);
  assert_eq!(grades[2].pass, id("print"));
  assert!(
    grades
      .iter()
      .all(|g| g.table.as_ref() == Some(&table) && !g.neutral)
  );
  for (ms, count) in [(2000, 2), (2499, 2), (2500, 3), (3000, 2), (4000, 1)] {
    assert_eq!(
      p.frame(&film, Time::millis(ms))?.grade_uses().len(),
      count,
      "at {ms} ms"
    );
  }
  assert_eq!(f.sources().iter().filter(|s| s.media == table).count(), 3);
  assert_eq!(
    f.post[0].grade().unwrap().1.active_table().unwrap().space,
    TableSpace::Linear
  );
  assert_eq!(
    f.transition.unwrap().picture.post[1]
      .grade()
      .unwrap()
      .1
      .active_table()
      .unwrap()
      .space,
    TableSpace::Srgb
  );
  assert!(matches!(
    p.source_at(&table, Time::ZERO)?,
    Content::Chart { .. }
  ));
  assert!(p.source_sound(&table)?.is_none());
  let q = p.edit(&batch(json!([
    {"op":"set_grade","id":"first","pass":"sky","grade":{"lut":{"source":"table","amount":0}}}
  ])))?;
  assert_eq!(
    q.frame(&film, at)?
      .sources()
      .iter()
      .filter(|s| s.media == table)
      .count(),
    1
  );
  assert_eq!(q.source_uses(Some(&film))?.count(&table), 3);
  assert_eq!(
    q.occurrences(&table)?.iter().filter(|o| !o.enabled).count(),
    2
  );
  Ok(())
}

#[test]
fn change_one_named_setting_without_replacing_the_table_or_other_keys() -> Result<(), Error> {
  let base = project();
  let set = |property: &str, value: f64| {
    json!({
      "op":"set_grade_value","id":"first","pass":"sky","property":property,"value":value
    })
  };
  let key = |second, value| {
    let mut edit = set("grain", value);
    edit["at"] = json!(Time::seconds(second));
    edit
  };
  let changed = base.edit(&batch(json!([
    set("sharpen", 0.3),
    set("vignette", 0.75),
    key(2, 0.8),
    key(0, 0.),
    key(1, 0.5),
    key(1, 0.4)
  ])))?;
  let owner = id("first");
  let pass = id("sky");
  let grade = changed.get(&owner)?.object.grade(&pass).unwrap();
  let old = base.get(&owner)?.object.grade(&pass).unwrap();
  assert_eq!(old.lut, grade.lut);
  assert_eq!(old.exposure, grade.exposure);
  assert_eq!(grade.curves[0].keys.len(), 3);
  assert_eq!(grade.sampled(Time::millis(500)).grain, 0.2);
  assert_eq!(grade.sharpen, 0.3);
  assert_eq!(grade.vignette, 0.75);
  let summary = base.reconcile(&changed, &base, &[])?;
  let labels = summary.changes[0].working.as_deref().unwrap();
  for label in ["Sharpen", "Vignette", "Grain"] {
    assert!(labels.contains(label), "{labels}");
  }
  let mut missing = set("exposure", 0.1);
  missing["pass"] = json!("removed");
  for invalid in [
    key(100, 0.),
    set("grain", 0.),
    key(0, -1.),
    set("vignette", 1.1),
    set("sharpen", -0.1),
    missing,
  ] {
    assert!(
      changed
        .edit(&batch(json!([set("tint", 0.2), invalid])))
        .is_err()
    );
    assert_eq!(changed.get(&owner)?.object.grade(&pass).unwrap().tint, 0.);
  }
  let repeated = changed.frame(&id("film"), Time::millis(2700))?;
  let occurrences = repeated
    .grade_uses()
    .into_iter()
    .filter(|usage| usage.pass == pass)
    .collect::<Vec<_>>();
  assert_eq!(occurrences.len(), 2);
  assert_ne!(
    grade.sampled(occurrences[0].at).grain,
    grade.sampled(occurrences[1].at).grain
  );
  Ok(())
}

#[test]
fn a_named_grade_survives_reordering_and_explains_only_changed_controls() -> Result<(), Error> {
  let p = project();
  let film = id("film");
  let set = |red: f64| {
    json!({"op":"set_grade","id":"film","pass":"print","grade":{
      "power":[red,1.1,1],"lut":{"source":"table","space":"linear"}
    }})
  };
  let a = p.edit(&batch(json!([set(1.65)])))?;
  let b = p.edit(&batch(json!([
    {"op":"move_post","id":"film","from":0,"to":1},
    {"op":"insert_post","id":"film","index":1,"effect":{"kind":"contrast","amount":0.9}}
  ])))?;
  let merged = p.reconcile(&a, &b, &[])?;
  assert_eq!(merged.changes.len(), 2);
  let entry = merged
    .changes
    .iter()
    .find(|c| c.at.part == Part::Grade)
    .unwrap();
  assert_eq!(entry.at.item, Some(id("print")));
  assert_eq!(entry.working.as_deref(), Some("R power 1.65"));
  assert_eq!(a.component_uses(&entry.at)?.len(), 2);
  let result = merged.preview.unwrap();
  let stack = &result.sequence(&film)?.post;
  assert_eq!(stack[0].overlay().unwrap().id, id("line"));
  assert_eq!(stack[2].grade().unwrap().1.power, [1.65, 1.1, 1.]);
  let competing = b.edit(&batch(json!([set(0.65)])))?;
  let review = p.reconcile(&a, &competing, &[])?;
  assert_eq!(review.unresolved, 1);
  let c = review
    .changes
    .iter()
    .find(|c| c.source == ChangeSource::Conflict)
    .unwrap();
  assert_eq!(c.at, entry.at);
  let choice = Resolution {
    at: c.at.clone(),
    take: Side::Published,
  };
  let chosen = p.reconcile(&a, &competing, &[choice])?.preview.unwrap();
  assert_eq!(chosen, competing);
  let remove = p.edit(&batch(json!([{"op":"remove_post","id":"film","index":0}])))?;
  assert_eq!(p.reconcile(&a, &remove, &[])?.unresolved, 1);
  Ok(())
}

#[test]
fn bad_table_bindings_and_invalid_controls_fail_without_damaging_the_stack() {
  let p = project();
  let saved = p.clone();
  for grade in [
    json!({"amount":1.001}),
    json!({"exposure":17}),
    json!({"temperature":1.1}),
    json!({"tint":-1.1}),
    json!({"shadows":1.1}),
    json!({"highlights":-1.1}),
    json!({"glow":1.1}),
    json!({"glow":-0.1}),
    json!({"contrast":-1}),
    json!({"power":[1,0,1]}),
    json!({"slope":[1,1,9]}),
    json!({"offset":[0,-3,0]}),
    json!({"lut":{"source":"table","amount":2}}),
    json!({"lut":{"source":"words"}}),
    json!({"lut":{"source":"missing"}}),
  ] {
    let updates = batch(json!([
      {"op":"move_post","id":"film","from":1,"to":0},
      {"op":"set_grade","id":"film","pass":"print","grade":grade}
    ]));
    assert!(p.edit(&updates).is_err());
    assert_eq!(p, saved);
  }
  for invalid in [
    json!({"op":"set_grade","id":"film","pass":"unknown","grade":{}}),
    json!({"op":"move_post","id":"film","from":0,"to":2}),
    json!({"op":"remove_post","id":"film","index":2}),
    json!({"op":"insert_post","id":"film","index":0,"effect":{"kind":"grade","id":"line","grade":{}}}),
    json!({"op":"insert_post","id":"film","index":0,"effect":{"kind":"grade","id":"print","grade":{}}}),
    json!({"op":"create","id":"clip","name":"Invalid","object":{"kind":"clip","source":"table",
      "span":{"start":Time::ZERO,"duration":Time::seconds(1)}}}),
    json!({"op":"create","id":"shot","name":"Invalid","object":{"kind":"shot","source":"table",
      "duration":Time::seconds(2),"size":{"width":160,"height":90}}}),
    json!({"op":"create","id":"lut","name":"Invalid","object":{"kind":"media","path":"bad.cube",
      "media":{"kind":"lut_3d","cube":{"edge":17,"min":[0,0,0],"max":[1,1,1]}}}}),
  ] {
    assert!(p.edit(&batch(json!([invalid]))).is_err(), "{invalid}");
  }
  for extra in [
    json!({"gain":2}),
    json!({"lut":{"source":"table","space":"auto"}}),
  ] {
    assert!(serde_json::from_value::<Grade>(extra).is_err());
  }
}

#[test]
fn display_controls_follow_one_pass_in_history_and_render_plans() -> Result<(), Error> {
  let p = project();
  let patch = |grade| batch(json!([{"op":"set_grade","id":"film","pass":"print","grade":grade}]));
  let base = p.edit(&patch(json!({})))?;
  let next = base.edit(&patch(
    json!({"space":"display","temperature":0.5,"tint":-0.1,
    "shadows":0.15,"highlights":-0.2,"glow":0.25}),
  ))?;
  let frame = next.frame(&id("film"), Time::ZERO)?;
  let (_, grade) = frame.post[0].grade().unwrap();
  assert_eq!(grade.space, GradeSpace::Display);
  assert_eq!(
    [
      grade.temperature,
      grade.tint,
      grade.shadows,
      grade.highlights,
      grade.glow
    ],
    [0.5, -0.1, 0.15, -0.2, 0.25]
  );
  assert!(!grade.neutral());
  let report = base.reconcile(&next, &base, &[])?;
  let label = report.changes[0].working.as_deref().unwrap();
  for name in [
    "Display",
    "Temperature",
    "Tint",
    "Shadows",
    "Highlights",
    "Glow",
  ] {
    assert!(label.contains(name), "{label}");
  }
  assert!(!label.contains("Contrast"));
  assert_eq!(next.edit(&patch(json!({})))?, base);
  Ok(())
}

#[test]
fn keyed_passes_use_shot_and_output_clocks_even_inside_an_insert() -> Result<(), Error> {
  let base = project();
  let keys = json!([{"at":Time::ZERO,"value":0},{"at":Time::seconds(3),"value":1}]);
  let p = base.edit(&batch(json!([
    {"op":"insert_post","id":"first","index":0,"effect":{"kind":"blur","sigma":{"keys":keys}}},
    {"op":"set_grade","id":"first","pass":"sky","grade":{
      "space":"display","curves":[{"property":"glow","keys":keys},{"property":"exposure","keys":[
        {"at":Time::ZERO,"value":-1,"easing":"hold"},{"at":Time::seconds(2),"value":0}
      ]}]}},
    {"op":"insert_post","id":"film","index":0,"effect":{"kind":"exposure","stops":{"keys":keys}}}
  ])))?;
  let inspect = |pic: &Picture, exposure: f64, expected: f64| {
    let Effect::Blur { sigma } = pic.post[0] else {
      panic!()
    };
    assert!((sigma - expected).abs() < 1e-10);
    let (_, grade) = pic.post[2].grade().unwrap();
    assert_eq!(grade.exposure, exposure);
    assert!((grade.glow - expected).abs() < 1e-10);
    assert!(grade.curves.is_empty());
  };
  inspect(&p.picture(&id("first"), Time::millis(1500))?, -1., 0.5);
  let frame = p.frame(&id("film"), Time::seconds(3))?;
  let Content::Filmed { picture, .. } = &frame.picture.post[0].overlay().unwrap().content else {
    panic!()
  };
  assert_eq!(picture.at, Time::millis(1750));
  inspect(picture, -1., 1.75 / 3.);
  assert!(matches!(frame.post[0], Effect::Exposure { stops: 1. }));
  inspect(&p.picture(&id("first"), Time::seconds(2))?, 0., 2. / 3.);
  let serialized = serde_json::to_string(&p.get(&id("first"))?.object).unwrap();
  let restored: Object = serde_json::from_str(&serialized).unwrap();
  assert_eq!(p.get(&id("first"))?.object, restored);
  let change = base.reconcile(&p, &base, &[])?;
  assert!(change.changes.iter().any(|c| {
    c.working
      .as_deref()
      .is_some_and(|v| v.contains("Glow") && v.contains("Key"))
  }));
  Ok(())
}

#[test]
fn post_curves_validate_shape_limits_and_owner_duration() {
  let p = project();
  for keys in [
    json!([]),
    json!([{"at":Time::ZERO,"value":1},{"at":Time::ZERO,"value":2}]),
    json!([{"at":Time::seconds(4),"value":1}]),
    json!([{"at":Time::ZERO,"value":-1}]),
    json!([{"at":Time::ZERO,"value":257}]),
  ] {
    let blur = json!({"kind":"blur","sigma":{"keys":keys}});
    assert!(
      p.edit(&batch(
        json!([{"op":"insert_post","id":"first","index":0,"effect":blur}])
      ))
      .is_err()
    );
    let curve = json!({"property":"glow","keys":keys});
    assert!(
      p.edit(&batch(
        json!([{"op":"set_grade","id":"first","pass":"sky","grade":{"curves":[curve]}}])
      ))
      .is_err()
    );
  }
  let curve = json!({"property":"saturation","keys":[{"at":Time::ZERO,"value":1}]});
  assert!(
    p.edit(&batch(
      json!([{"op":"set_grade","id":"film","pass":"print","grade":{"curves":[curve,curve]}}])
    ))
    .is_err()
  );
  assert!(
    serde_json::from_value::<Effect>(json!({"kind":"blur","sigma":{"keys":[],"speed":1}})).is_err()
  );
}

#[test]
fn input_grades_keep_the_trimmed_clock_and_exclude_the_parked_sequence() -> Result<(), Error> {
  let p = project();
  let clip = p.source_picture(&id("insert"), Time::millis(250))?;
  let direct = p.source_picture(&id("first"), Time::millis(1500))?;
  let uses = clip.grade_uses();
  assert_eq!(uses, direct.grade_uses());
  assert_eq!(uses.len(), 1);
  assert_eq!(uses[0].placement, None);
  assert_eq!(uses[0].at, Time::millis(1500));
  assert_eq!(uses[0].pass, id("sky"));
  let nested = p
    .source_picture(&id("last"), Time::millis(750))?
    .grade_uses();
  assert_eq!(nested.len(), 1);
  assert_eq!(nested[0].layers, [id("pip")]);
  assert_eq!(nested[0].at, uses[0].at);
  Ok(())
}

#[test]
fn a_mix_curve_controls_table_use_at_each_clock() -> Result<(), Error> {
  let base = project();
  let film = id("film");
  let table = id("table");
  let change = |owner: &str, pass: &str, amount: f64, keys: serde_json::Value| {
    json!({
      "op":"set_grade","id":owner,"pass":pass,"grade":{
        "amount":amount,"exposure":-1,"lut":{"source":"table","amount":0.5},
        "curves":[{"property":"amount","keys":keys}]
      }
    })
  };
  let rise = json!([
    {"at":Time::ZERO,"value":0,"easing":"hold"},
    {"at":Time::seconds(1),"value":0},
    {"at":Time::seconds(2),"value":1}
  ]);
  let off = json!([{"at":Time::ZERO,"value":0}]);
  let p = base.edit(&batch(json!([
    change("first", "sky", 0., rise),
    change("film", "print", 1., off)
  ])))?;
  let uses = p.occurrences(&table)?;
  assert_eq!(uses.len(), 3);
  assert!(
    uses
      .iter()
      .all(|u| u.enabled == (u.grade == Some(id("sky"))))
  );
  let sky = p.get(&id("first"))?.object.grade(&id("sky")).unwrap();
  assert!(!sky.neutral() && sky.active_table().is_some());
  let print = p.get(&film)?.object.grade(&id("print")).unwrap();
  assert!(print.neutral() && print.active_table().is_none());
  for (time, amount) in [(0, 0.), (1000, 0.), (1500, 0.5), (2000, 1.)] {
    let pic = p.picture(&id("first"), Time::millis(time))?;
    let (_, pass) = pic.post[1].grade().unwrap();
    assert_eq!(pass.amount, amount);
    assert_eq!(pass.lut.as_ref().unwrap().amount, 0.5);
    assert_eq!(pic.sources().iter().any(|s| s.media == table), amount > 0.);
  }
  // A second placement of the same film is between keys during the join.
  let frame = p.frame(&film, Time::millis(2700))?;
  let grades = frame.grade_uses();
  assert_eq!(grades.len(), 3);
  assert_eq!(grades[0].at, Time::millis(2700));
  assert_eq!(grades[1].at, Time::millis(1450));
  assert!(!grades[0].neutral && !grades[1].neutral && grades[2].neutral);
  assert_eq!(grades[0].amount, 1.);
  assert!((grades[1].amount - 0.45).abs() < 1e-8);
  assert_eq!(grades[2].amount, 0.);
  assert_eq!(
    frame.sources().iter().filter(|s| s.media == table).count(),
    2
  );
  let sample = sky.sampled(grades[1].at);
  assert!((sample.amount - 0.45).abs() < 1e-8);
  assert!(sample.curves.is_empty());
  assert_eq!(sky.amount, 0.);
  for x in [-0.01, 1.01] {
    let invalid = change("first", "sky", 0., json!([{"at":Time::ZERO,"value":x}]));
    assert!(p.edit(&batch(json!([invalid]))).is_err());
  }
  Ok(())
}
