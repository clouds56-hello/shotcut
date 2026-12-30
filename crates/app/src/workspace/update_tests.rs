use super::*;
use crate::{
  Review,
  magnify::Scale,
  model::{Alignment, Audition, Reference, ReferenceSource},
  review::Panel,
  versions::Proposal,
};
use review_core::{Edit, Resolution, Side};
use review_store::{Actor, RebaseTarget};

fn id(s: &str) -> Id {
  s.parse().unwrap()
}

fn viewer(dir: &Path) -> Result<Review> {
  let mut doc = Document::discover(&dir.join("take.changes"))?;
  doc.session.locations = Some(dir.join("locations"));
  Review::new(doc, Preferences::default(), None, None, None, true)
}

fn reopen(path: &Path) -> Result<Review> {
  let (mut copy, prefs) = read(path)?;
  copy.session.locations = Some(path.with_file_name("locations"));
  Review::new(copy, prefs, None, None, None, true)
}

fn fixture(root: &Path) -> Result<(History, WorkingCopy, WorkingCopy)> {
  let h = History::create(root.join("film.review"))?;
  let w = h.checkout(h.head(&id("main"))?, root.join("take.changes"))?;
  let state = w.apply(w.status()?.token, Actor::Agent, &super::tests::fixture()?)?;
  let state = w.publish(
    state.status.token,
    &h,
    &id("main"),
    Actor::Agent,
    "Original",
  )?;
  let other = h.checkout(state.status.base, root.join("second.changes"))?;
  Ok((h, w, other))
}

fn rename(w: &WorkingCopy, name: &str) -> Result<()> {
  w.apply(
    w.status()?.token,
    Actor::Agent,
    &[Edit::Rename {
      id: id("film"),
      name: name.into(),
    }],
  )?;
  Ok(())
}

#[test]
fn handoff_returns_to_the_open_filter_without_writing_the_cut() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?.join("sample");
  review_demo::create_color(&dir)?;
  let path = dir.join("current.workspace");
  let mut view = viewer(&dir)?;
  view.model.seek(Time::millis(5000));
  view.panel = Panel::Color;
  view.expanded_grade = Some(review_core::GradeTarget {
    owner: id("wide"),
    pass: id("valley-air"),
  });
  view.grade_page = crate::review::color::GradePage::Filters;
  let original = fs::read(dir.join("take.changes"))?;
  save_update(&path, &view, Preferences::default(), "abcdef123456")?;
  let resumed = reopen(&path)?;
  assert!(resumed.coloring());
  assert_eq!(resumed.expanded_grade, view.expanded_grade);
  assert_eq!(resumed.grade_page, view.grade_page);
  assert_eq!(resumed.model.at, view.model.at);
  assert!(original == fs::read(dir.join("take.changes"))?);
  Ok(())
}

#[test]
fn handoff_resumes_a_dirty_comparison_and_checks_both_working_identities() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  let dir = dir.join("sample");
  review_demo::create(&dir)?;
  let h = History::open(dir.join("first-light.review"))?;
  let w = WorkingCopy::open(dir.join("take.changes"))?;
  let other = h.checkout(w.status()?.base, dir.join("second.changes"))?;
  rename(&w, "My edit")?;
  let path = dir.join("current.workspace");
  let mut view = viewer(&dir)?;
  view.model.seek(Time::millis(4175));
  view.model.pin_scene(Some(id("crossing")), None)?;
  view.panel = Panel::Color;
  view.library.search("tree line".into());
  view.library.refine(
    crate::model::Scope::Clips,
    crate::library::Selection {
      score: crate::library::Score::AtLeast(90),
      camera: Some(true),
      order: review_core::SourceOrder::Quality,
      ..Default::default()
    },
  );
  view.library.group_mut(crate::model::Scope::Clips).drawer = crate::library::Drawer::Quality;
  view.scopes_open = true;
  view.show_warnings = true;
  view.proxies.enabled = false;
  view.image_zoom.select(Scale::Double, Some([0.6, 0.2]))?;
  view
    .model
    .visibility
    .hidden
    .insert((id("crossing"), id("cabin")));
  view.model.mode = Mode::Camera;
  view.model.alignment = Alignment::Timeline;
  view.audition = Audition::A;
  let active = dir.join("take.changes");
  view.model.reference = Some(crate::alternatives::open_snapshot(
    &active,
    "second.changes".into(),
    other.status()?,
  )?);
  assert!(view.model.audio_pair());
  let files = || {
    ["take.changes", "second.changes", "first-light.review"].map(|f| fs::read(dir.join(f)).unwrap())
  };
  let before = files();
  let prefs = Preferences {
    viewport: Viewport::new(4., 0.32)?,
    ..Default::default()
  };
  // A lost reply can only be recovered from this exact outgoing session.
  view.update_instance = Some(Uuid::new_v4());
  let receipt = save_update(&path, &view, prefs, "abcdef123456")?;
  let saved: serde_json::Value = serde_json::from_reader(fs::File::open(&path)?)?;
  assert_eq!(saved["resume"]["handoff"], receipt);
  assert_eq!(
    receipt["update_instance"],
    serde_json::json!(view.update_instance)
  );
  assert_eq!(receipt["token"], saved["resume"]["token"]);
  assert_eq!(receipt["at"], saved["selection"]["source_at"]);
  assert_eq!(receipt["working_id"], saved["selection"]["working_id"]);
  assert_eq!(receipt["replacement"], "abcdef123456");
  let next = reopen(&path)?;
  assert!(next.model.status.dirty);
  assert_eq!(next.model.status.token, w.status()?.token);
  assert_eq!(next.model.at, Time::millis(4175));
  assert_eq!(
    next.model.scene_lanes.as_ref().unwrap().tracks.scene,
    id("crossing")
  );
  assert_eq!(next.model.viewport.start, prefs.viewport.start);
  assert_eq!(next.library.query, "tree line");
  assert_eq!(
    next.library.group(crate::model::Scope::Clips).selection,
    view.library.group(crate::model::Scope::Clips).selection
  );
  assert_eq!(
    next.library.group(crate::model::Scope::Clips).drawer,
    crate::library::Drawer::Quality
  );
  assert_eq!(
    next.library.group(crate::model::Scope::Clips).ids,
    [id("summit")]
  );
  assert_eq!(next.model.alignment, Alignment::Timeline);
  assert_eq!(next.audition, Audition::A);
  assert!(next.scopes_open && next.show_warnings && !next.proxies.enabled);
  assert!(next.panel == Panel::Color && next.model.visibility == view.model.visibility);
  assert_eq!(next.image_zoom, view.image_zoom);
  assert!(
    matches!(next.model.reference.unwrap().source,ReferenceSource::Working{status,..} if status==other.status()?)
  );
  assert_eq!(before, files());
  // A recording can have a different clock from both its parent clip
  // and the placement parked on the timeline.
  let source_path = dir.join("inspect.workspace");
  let mut source = viewer(&dir)?;
  source.model.seek(Time::millis(5300));
  source.model.select_source(Some(id("summit")))?;
  source.model.seek(Time::millis(400));
  source
    .model
    .inspect_input(id("ridge"), Time::millis(2200))?;
  source.model.mode = Mode::Scene;
  source.model.observer.yaw = 39.;
  source.model.guides = false;
  save_update(&source_path, &source, prefs, "abcdef123456")?;
  let mut restored = read(&source_path)?.0.model;
  assert_eq!(restored.mode, Mode::Scene);
  assert_eq!(restored.observer.yaw, 39.);
  assert!(!restored.guides);
  assert_eq!(restored.source, Some(id("ridge")));
  assert_eq!(restored.current(), Time::millis(2200));
  restored.back()?;
  assert_eq!(restored.source, Some(id("summit")));
  assert_eq!(restored.current(), Time::millis(400));
  restored.back()?;
  assert_eq!(restored.current(), Time::millis(5300));
  let saved = fs::read(&path)?;
  assert!(!String::from_utf8_lossy(&saved).contains("My edit"));
  rename(&other, "Changed elsewhere")?;
  assert!(save_update(&path, &view, prefs, "abcdef123456").is_err());
  assert_eq!(saved, fs::read(&path)?);
  let (fallback, _) = read(&path)?;
  assert!(fallback.model.reference.is_none());
  assert_eq!(fallback.model.status.token, w.status()?.token);
  assert_eq!(fallback.model.at, view.model.at);
  assert!(
    crate::alternatives::open_snapshot(&active, "../second.changes".into(), other.status()?)
      .is_err()
  );
  assert_eq!(h.head(&id("main"))?, w.status()?.base);
  save(&path, &view.active_session()?, &view.model, prefs)?;
  assert!(
    serde_json::from_slice::<serde_json::Value>(&fs::read(&path)?)?
      .get("resume")
      .is_none()
  );
  Ok(())
}

#[test]
fn handoff_preserves_an_earlier_film_and_its_parked_position() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  let (h, w, _) = fixture(&dir)?;
  let path = dir.join("current.workspace");
  let joined = w.apply(
    w.status()?.token,
    Actor::Agent,
    &[Edit::SetTransition {
      id: id("film"),
      placement: id("two"),
      transition: Some(serde_json::from_value(
        serde_json::json!({"from":"one","duration":Time::seconds(1)}),
      )?),
    }],
  )?;
  let revision = w
    .publish(
      joined.status.token,
      &h,
      &id("main"),
      Actor::Agent,
      "Dissolve",
    )?
    .status
    .base;
  let (_, project) = h.snapshot(revision)?;
  let mut new = super::tests::fixture()?.pop().unwrap();
  let Edit::Create { id: key, .. } = &mut new else {
    unreachable!()
  };
  *key = id("live");
  w.apply(
    w.status()?.token,
    Actor::Agent,
    &[Edit::Remove { id: id("film") }, new],
  )?;
  let mut view = viewer(&dir)?;
  let m = &mut view.model;
  m.seek(Time::millis(6250));
  m.mode = Mode::Scene;
  m.observer.yaw = 43.;
  m.viewport = Viewport::new(4., 0.58)?;
  m.reference = Some(Reference {
    project: project.into(),
    source: ReferenceSource::Revision { revision },
  });
  m.visit_reference(id("film"), Time::millis(2725))?;
  m.inspect_side(id("one"))?;
  m.set_shot_loop(true)?;
  m.navigation.lens_curves = true;
  m.mode = Mode::Canvas;
  m.observer.yaw = -15.;
  m.viewport = Viewport::default();
  assert!(m.reference_only());
  save_update(&path, &view, Preferences::default(), "abcdef123456")?;
  let mut copy = read(&path)?.0.model;
  assert!(copy.reference_only());
  assert_eq!(copy.sequence, Some(id("film")));
  assert_eq!(copy.at, Time::millis(2725));
  assert!(copy.navigation.lens_curves);
  assert_eq!(copy.shot_loop().unwrap().placement, id("one"));
  assert_eq!(copy.timeline_cut().unwrap().placement, id("one"));
  assert!(copy.inspected_cut().is_none());
  copy.reference = None;
  assert!(copy.constrain_comparison()?);
  assert_eq!(copy.sequence, Some(id("live")));
  assert!(copy.shot_loop().is_none());
  assert_eq!(copy.at, Time::millis(6250));
  assert_eq!(copy.mode, Mode::Scene);
  assert_eq!(copy.observer.yaw, 43.);
  assert_eq!(copy.viewport, Viewport::new(4., 0.58)?);

  // Leave an input in front of the archived film. A live edit and
  // the application handoff must each preserve all three clocks.
  let m = &mut view.model;
  m.select_source(Some(id("shot")))?;
  m.seek(Time::millis(1425));
  m.inspect_input(id("art"), Time::ZERO)?;
  m.refresh(w.apply(
    m.status.token,
    Actor::Agent,
    &[Edit::Rename {
      id: id("shot"),
      name: "New title".into(),
    }],
  )?)?;
  assert_eq!(m.timeline_cut().unwrap().placement, id("one"));
  let token = m.status.token;
  save_update(&path, &view, Preferences::default(), "abcdef123456")?;
  let mut input = read(&path)?.0.model;
  assert_eq!(input.source, Some(id("art")));
  assert_eq!(input.current(), Time::ZERO);
  assert!(input.inspect_side(id("two")).is_err());
  input.back()?;
  assert_eq!(input.source, Some(id("shot")));
  assert_eq!(input.current(), Time::millis(1425));
  input.back()?;
  assert!(input.source.is_none() && input.reference_only());
  assert_eq!(input.current(), Time::millis(2725));
  assert_eq!(input.timeline_cut().unwrap().placement, id("one"));
  assert_eq!(input.timeline_label(&id("shot")), "Shot");
  input.reference = None;
  assert!(input.constrain_comparison()?);
  assert_eq!(input.sequence, Some(id("live")));
  assert_eq!(input.at, Time::millis(6250));
  assert_eq!(input.timeline_label(&id("shot")), "New title");
  assert_eq!(input.observer.yaw, 43.);
  assert_eq!(w.status()?.token, token);
  Ok(())
}

#[test]
fn handoff_recreates_a_merge_preview_without_applying_its_choices() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  let (h, w, other) = fixture(&dir)?;
  let path = dir.join("current.workspace");
  rename(&w, "Local")?;
  rename(&other, "Published")?;
  let branch = id("main");
  other.publish(
    other.status()?.token,
    &h,
    &branch,
    Actor::Agent,
    "Alternate",
  )?;
  let target = RebaseTarget {
    token: w.status()?.token,
    head: h.head(&branch)?,
    branch,
  };
  let pending = w.plan_rebase(&h, &target, &[])?;
  assert_eq!(pending.result.unresolved, 1);
  let choice = Resolution {
    at: pending.result.changes[0].at.clone(),
    take: Side::Working,
  };
  let mut view = viewer(&dir)?;
  let mut choices = vec![];
  for combined in [false, true] {
    let proposal = Proposal::new(w.plan_rebase(&h, &target, &choices)?, None);
    view.model.reference = Some(proposal.reference());
    view.versions.proposal = Some(proposal);
    save_update(&path, &view, Preferences::default(), "abcdef123456")?;
    let mut restored = read(&path)?.0;
    let (_, plan) = restored.resumed.take().unwrap();
    let plan = plan.unwrap();
    assert_eq!(plan.resolutions(), choices);
    assert_eq!(plan.show_combined, combined);
    assert_eq!(plan.unresolved, usize::from(!combined));
    assert_eq!(w.status()?.token, target.token);
    assert_eq!(h.head(&target.branch)?, target.head);
    choices.push(choice.clone());
  }
  rename(&w, "Edited during launch")?;
  let doc = read(&path)?.0;
  assert!(doc.resumed.is_none() && doc.model.reference.is_none());
  assert_eq!(doc.model.status, w.status()?);
  Ok(())
}

#[test]
fn an_update_restores_comment_comparison_and_text_without_copying_the_edit_graph() -> Result<()> {
  use crate::review::discussion::{SendState, Target, Writing};
  use review_core::PointRequest;
  use review_store::{Origin, RenderSource};

  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  let (history, work, _other) = fixture(&dir)?;
  rename(&work, "Changed elsewhere")?;
  let path = dir.join("from-comment.workspace");
  let mut view = viewer(&dir)?;
  let selection = PointRequest {
    sequence: id("film"),
    placement: Some(id("two")),
    at: Time::seconds(4),
    layer: None,
  };
  let m = &mut view.model;
  let source = RenderSource {
    project_id: m.status.project,
    base: m.status.base,
    project: (*m.project).clone(),
  };
  let origin = Origin::Working {
    token: m.status.token,
  };
  let thread = history.comment(
    &source,
    &origin,
    &selection,
    Actor::Agent,
    "Check this exact frame",
  )?;
  let point = Box::new(thread.subject.point);
  m.reference = Some(Reference {
    source: ReferenceSource::Thread {
      id: thread.id,
      base: m.status.base,
      point: point.clone(),
    },
    project: m.project.clone(),
  });
  m.alignment = Alignment::Placement;
  m.seek(selection.at);
  view.panel = Panel::Comments;
  view.comments.select(Some(thread.id));
  let text = "Private unsent text";
  view.comments.draft = Some(Writing {
    target: Target::Reply {
      id: thread.id,
      version: 1,
    },
    text: text.into(),
  });
  let files = || ["take.changes", "film.review"].map(|name| fs::read(dir.join(name)).unwrap());
  let before = files();
  save_update(&path, &view, Preferences::default(), "abcdef123456")?;
  let restored = reopen(&path)?;
  assert!(restored.reading_comments());
  assert!(
    matches!(restored.model.reference.unwrap().source,ReferenceSource::Thread{id,..} if id==thread.id)
  );
  assert_eq!(restored.comments.inbox.location.selected, Some(thread.id));
  assert_eq!(restored.comments.draft.unwrap().text, text);
  assert_eq!(files(), before);
  assert!(!fs::read_to_string(&path)?.contains("ridge.png"));
  assert!(
    files()
      .iter()
      .all(|b| !String::from_utf8_lossy(b).contains(text))
  );
  view.comments.select(None);
  let status = &view.model.status;
  view.comments.draft = Some(Writing {
    target: Target::Picture {
      token: status.token,
      base: status.base,
      generation: status.generation,
      dirty: true,
      point,
      name: "Shot".into(),
      changed_view: false,
    },
    text: text.into(),
  });
  save_update(&path, &view, Preferences::default(), "abcdef123456")?;
  let draft = reopen(&path)?;
  assert!(draft.comments.send_state(&draft.model) == SendState::Ready);
  assert_eq!(files(), before);
  rename(&work, "Later title")?;
  let later = files();
  let resumed = reopen(&path)?;
  assert!(resumed.model.reference.is_none());
  assert!(resumed.comments.send_state(&resumed.model) == SendState::Missing);
  assert_eq!(resumed.comments.draft.unwrap().text, text);
  assert_eq!(files(), later);
  Ok(())
}

#[test]
fn handoff_keeps_the_lens_and_observer_separate_on_every_clock() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let dir = temp.path().canonicalize()?;
  let (_, work, _) = fixture(&dir)?;
  let clip = serde_json::from_value(serde_json::json!({
    "op":"create","id":"excerpt","name":"In the room","object":{"kind":"clip","source":"shot",
      "span":{"start":Time::millis(750),"duration":Time::millis(1500)}}
  }))?;
  work.apply(work.status()?.token, Actor::Agent, &[clip])?;
  let mut view = viewer(&dir)?;
  let path = dir.join("observe.workspace");
  let docs = || -> Result<_> {
    Ok((
      fs::read(dir.join("take.changes"))?,
      fs::read(dir.join("film.review"))?,
    ))
  };
  let before = docs()?;
  let m = &mut view.model;
  m.seek(Time::millis(4250));
  m.set_view_mode(Mode::Canvas)?;
  m.observer.yaw = 18.;
  m.inspect_input(id("excerpt"), Time::millis(250))?;
  m.set_view_mode(Mode::Scene)?;
  m.set_pose(Observer {
    yaw: -75.,
    ..m.pose()
  });
  m.guides = false;
  m.motion_trails = true;
  m.inspect_input(id("shot"), Time::millis(1000))?;
  m.set_view_mode(Mode::Scene)?;
  m.set_pose(Observer {
    yaw: 61.,
    ..m.pose()
  });
  m.guides = true;
  save_update(&path, &view, Preferences::default(), "abcdef123456")?;
  let mut loaded = read(&path)?.0.model;
  assert_eq!(loaded.view_mode(), Mode::Scene);
  assert_eq!(loaded.pose().yaw, 61.);
  assert!(loaded.guides && loaded.motion_trails);
  assert_eq!(loaded.current(), Time::millis(1000));
  loaded.back()?;
  assert_eq!(loaded.view_mode(), Mode::Scene);
  assert_eq!(loaded.pose().yaw, -75.);
  assert!(!loaded.guides && loaded.motion_trails);
  assert_eq!(loaded.current(), Time::millis(250));
  assert_eq!(loaded.inspected_timing().unwrap().local, Time::millis(1000));
  loaded.back()?;
  assert_eq!(loaded.view_mode(), Mode::Canvas);
  assert_eq!(loaded.pose().yaw, 18.);
  assert!(loaded.guides && !loaded.motion_trails);
  assert_eq!(loaded.current(), Time::millis(4250));
  ensure!(docs()? == before);
  Ok(())
}

#[test]
fn keep_folded_limbs_and_motion_links_between_review_builds() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let dir = temp.path().canonicalize()?.join("project");
  review_demo::create_motion(&dir)?;
  let mut view = viewer(&dir)?;
  let docs =
    || ["first-light.review", "take.changes"].map(|name| fs::read(dir.join(name)).unwrap());
  let before = docs();
  let path = dir.join("motion.workspace");
  let m = &mut view.model;
  m.seek(Time::seconds(7));
  let scene = id("downhill");
  m.select_part((scene.clone(), id("lead-sleeve")));
  m.binding_details(scene.clone(), id("echo-turns"), true)?;
  m.layer_branch(scene.clone(), id("lead-coat"), false)?;
  use crate::model::{LayerMode, LayerScope};
  m.visibility.preview(
    &m.project,
    scene.clone(),
    id("lead-coat"),
    LayerScope::Branch,
    LayerMode::Hidden,
  )?;
  m.visibility.preview(
    &m.project,
    scene.clone(),
    id("lead-skis"),
    LayerScope::Branch,
    LayerMode::Solo,
  )?;
  m.pin_scene(Some(scene.clone()), Some(id("lead-skis")))?;
  let folded = m.part_status().unwrap();
  assert_eq!(folded["root"], "lead-skis");
  assert!(
    !folded["open"]
      .as_array()
      .unwrap()
      .contains(&serde_json::json!("lead-coat"))
  );
  assert_eq!(folded["bindings"][0], "echo-turns");
  save_update(&path, &view, Preferences::default(), "abcdef123456")?;
  let mut resume = reopen(&path)?;
  assert_eq!(resume.model.part_status().unwrap(), folded);
  let lanes = &resume.model.scene_lanes.as_ref().unwrap().tracks;
  assert_eq!(lanes.branch, Some(id("lead-skis")));
  assert_eq!(lanes.layers.len(), 20);
  assert!(resume.model.visibility == view.model.visibility);
  let mask = resume.model.visibility.mask(&resume.model.project, &scene);
  assert!(mask.visible(&id("lead-glove")));
  assert!(!mask.visible(&id("lead-helmet")) && !mask.visible(&id("echo-glove")));
  resume.model.layer_tree(scene.clone(), false)?;
  assert!(
    resume
      .model
      .layer_branch(scene.clone(), id("lead-skis"), false)
      .is_err()
  );
  assert!(
    resume
      .model
      .binding_details(scene, id("missing"), true)
      .is_err()
  );
  save_update(&path, &resume, Preferences::default(), "abcdef123456")?;
  let stack = read(&path)?.0.model.part_status().unwrap();
  assert_eq!(stack["tree"], false);
  assert_eq!(stack["shown"], stack["total"]);
  ensure!(before == docs());
  Ok(())
}

#[test]
fn solve_a_disabled_root_and_ignore_missing_groups_on_the_other_side() -> Result<()> {
  use crate::model::{LayerMode, LayerScope};
  let temp = tempfile::tempdir()?;
  let dir = temp.path().canonicalize()?.join("project");
  review_demo::create_motion(&dir)?;
  let mut view = viewer(&dir)?;
  let m = &mut view.model;
  let scene = id("downhill");
  let root = id("lead-skis");
  let at = Time::seconds(2);
  let p = m.project.edit(&[Edit::SetVisibility {
    id: scene.clone(),
    layer: root.clone(),
    visible: false,
  }])?;
  let mask = &mut m.visibility;
  let solo = |v: &mut crate::model::Visibility, scope| {
    v.preview(&p, scene.clone(), root.clone(), scope, LayerMode::Solo)
  };
  assert!(solo(mask, LayerScope::Layer).is_err());
  mask.preview(
    &p,
    scene.clone(),
    id("lead-glove"),
    LayerScope::Branch,
    LayerMode::Hidden,
  )?;
  mask.preview(
    &p,
    scene.clone(),
    id("lead-coat"),
    LayerScope::Branch,
    LayerMode::Hidden,
  )?;
  solo(mask, LayerScope::Branch)?;
  let mut picture = p.source_picture(&scene, at)?;
  let original = picture.clone();
  mask.picture(&p, &mut picture, Mode::Camera);
  let review_core::Content::Scene { layers, links, .. } = picture.content else {
    unreachable!()
  };
  assert!(!layers.is_empty() && !links.is_empty());
  let allowed = |layer: &Id| {
    let part = p.scene_parts(&scene).unwrap().get(layer).unwrap();
    part.root == &root
      && !matches!(
        layer.as_str(),
        "lead-glove" | "lead-coat" | "lead-helmet" | "lead-pole"
      )
  };
  assert!(layers.iter().all(|l| allowed(&l.layer) && l.layer != root));
  assert!(links.iter().all(|l| allowed(&l.layer)));
  assert_eq!(p.source_picture(&scene, at)?, original);
  let other = p.edit(&[Edit::SetRig {
    id: scene.clone(),
    rig: Default::default(),
  }])?;
  let mut other_frame = other.source_picture(&scene, at)?;
  let clean = other_frame.clone();
  mask.picture(&other, &mut other_frame, Mode::Camera);
  assert_eq!(clean, other_frame);
  assert!(mask.solo.is_some());
  mask.reconcile(&other);
  assert!(mask.solo.is_none() && mask.hidden_branches.is_empty());
  Ok(())
}

#[test]
fn keep_the_edit_available_when_an_open_timeline_outgrows_its_key_budget() -> Result<()> {
  use serde_json::json;
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?.join("project");
  review_demo::create_motion(&dir)?;
  let Document {
    mut model, work, ..
  } = Document::discover(&dir.join("take.changes"))?;
  let scene = id("downhill");
  model.pin_scene(Some(scene.clone()), None)?;
  let cuts = (0..48)
    .map(|n| json!({"id":format!("cut-{n}"),"shot":"wide"}))
    .collect::<Vec<_>>();
  let keys = (0..=3000)
    .map(|n| json!({"at":Time::millis(n),"value":n as f64/10.}))
    .collect::<Vec<_>>();
  let edits: Vec<Edit> = serde_json::from_value(json!([
    {"op":"replace","id":"film","object":{"kind":"sequence","size":{"width":1280,"height":720},
      "frame_duration":{"ticks":1,"scale":24},"shots":cuts}},
    {"op":"set_motion","id":"downhill","layer":"trail","motion":{"kind":"inline","animation":{
      "duration":Time::millis(6500),"channels":[{"property":"x","keys":keys}]
    }}}
  ]))?;
  let changed = work.apply(model.status.token, Actor::Agent, &edits)?;
  let token = changed.status.token;
  model.refresh(changed)?;
  assert_eq!(model.status.token, token);
  assert_eq!(model.cuts.len(), 48);
  assert!(model.scene_lanes.is_none());
  assert!(
    model
      .lane_notice
      .as_ref()
      .is_some_and(|message| message.contains("motion keys"))
  );
  model.pin_scene(Some(scene.clone()), Some(id("lead-glove")))?;
  assert!(model.lane_notice.is_none());
  assert!(model.pin_scene(Some(scene), None).is_err());
  let tracks = &model.scene_lanes.as_ref().unwrap().tracks;
  assert_eq!(tracks.routes.len(), 48);
  assert_eq!(tracks.layers.len(), 2);
  assert_eq!(work.status()?.token, token);
  Ok(())
}

#[test]
fn handoff_keeps_inactive_tabs_and_a_route_through_all_four_collections() -> Result<()> {
  use crate::library::{Drawer, Selection};
  use gpui::{point, px};
  use review_core::SourceType;
  let tmp = tempfile::tempdir()?;
  let root = tmp.path().canonicalize()?.join("project");
  review_demo::create_composition(&root)?;
  let w = WorkingCopy::open(root.join("take.changes"))?;
  let edit = serde_json::from_value(serde_json::json!({
    "op":"create","id":"next","name":"Other","object":{"kind":"sequence","size":{"width":1280,"height":720},
      "frame_duration":{"ticks":1,"scale":24},"shots":[{"id":"first","shot":"opening"}]}
  }))?;
  w.apply(w.status()?.token, Actor::Agent, &[edit])?;
  let mut app = viewer(&root)?;
  let docs = || ["take.changes", "first-light.review"].map(|s| fs::read(root.join(s)).unwrap());
  let before = docs();
  let path = root.join("handoff.workspace");
  let m = &mut app.model;
  m.seek(Time::millis(6750));
  m.mode = Mode::Scene;
  m.observer.pitch = 21.;
  m.viewport = Viewport::new(8., 0.7)?;
  m.pin_scene(Some(id("crossing")), None)?;
  m.select_part((id("crossing"), id("cabin")));
  let at = m.anchor();
  m.select_sequence(id("next"))?;
  m.seek(Time::millis(1280));
  m.scope = Scope::Assets;
  let browser = &mut app.library;
  browser
    .group(Scope::Assets)
    .scroll
    .0
    .borrow()
    .base_handle
    .set_offset(point(px(0.), px(-231.5)));
  browser.group_mut(Scope::Shots).drawer = Drawer::Usage;
  browser.refine(
    Scope::Scenes,
    Selection {
      content: Some(SourceType::Scene2D),
      ..Default::default()
    },
  );
  browser.follow(m, id("near-view"), Time::millis(500))?;
  use crate::library::{BrowserPage, ShotList, ShotSide};
  browser.page = BrowserPage::Order(ShotSide::B);
  let list = ShotList::open(m, ShotSide::B).unwrap();
  browser.order.prepare(&list);
  browser
    .order
    .filter(Some(review_core::ShotFeature::Perspective));
  browser.order.manual = true;
  browser.order.prepare(&list);
  browser.page.set_inputs(true);
  browser.frame_tree.expand(&id("film"), true);
  browser
    .frame_scroll
    .handle
    .0
    .borrow()
    .base_handle
    .set_offset(point(px(0.), px(-121.5)));
  browser.follow(m, id("detail"), Time::millis(750))?;
  browser.follow(m, id("crossing"), Time::millis(4250))?;
  browser.follow(m, id("cabin"), Time::ZERO)?;
  let saved = browser.browsing();
  app.cinema = true;
  save_update(&path, &app, Preferences::default(), "abcdef123456")?;
  let mut next = reopen(&path)?;
  assert!(next.cinema);
  assert!(!next.showing_frame_inputs());
  next.reveal_editor();
  assert!(next.library.page.inputs());
  assert_eq!(next.library.page.order(), Some(ShotSide::B));
  assert!(next.library.order.manual);
  assert_eq!(
    next.library.order.feature,
    Some(review_core::ShotFeature::Perspective)
  );
  assert!(next.library.browsing() == saved);
  let m = &mut next.model;
  assert_eq!(m.scope, Scope::Assets);
  assert_eq!(m.source, Some(id("cabin")));
  for (scope, source, ms) in [
    (Scope::Scenes, Some("crossing"), 4250),
    (Scope::Shots, Some("detail"), 750),
    (Scope::Clips, Some("near-view"), 500),
    (Scope::Assets, None, 1280),
  ] {
    m.back()?;
    next.library.reconcile(m);
    assert_eq!(m.scope, scope);
    assert_eq!(m.source, source.map(id));
    assert_eq!(m.current(), Time::millis(ms));
    if ms == 500 {
      assert_eq!(next.library.frame_scroll.offset(), 121.5)
    }
  }
  assert_eq!(next.library.group(Scope::Assets).scroll_top(), 231.5);
  assert_eq!(next.library.group(Scope::Shots).drawer, Drawer::Usage);
  m.select_sequence(id("film"))?;
  assert_eq!(m.anchor(), at);
  assert_eq!(m.at, Time::millis(6750));
  assert_eq!(m.observer.pitch, 21.);
  assert_eq!(m.mode, Mode::Scene);
  assert_eq!(m.viewport, Viewport::new(8., 0.7)?);
  assert_eq!(m.expanded_layer, Some((id("crossing"), id("cabin"))));
  assert_eq!(m.scene_lanes.as_ref().unwrap().tracks.scene, id("crossing"));
  assert!(before == docs());
  Ok(())
}

#[test]
fn handoff_restores_the_angle_comparison_at_the_displayed_cut() -> Result<()> {
  use review_core::{Camera, PanoramaFollow, PanoramaZoom};
  use serde_json::json;
  let temp = tempfile::tempdir()?;
  let dir = temp.path().canonicalize()?;
  let h = History::create(dir.join("film.review"))?;
  let w = h.checkout(h.head(&id("main"))?, dir.join("take.changes"))?;
  let step = Time::new(1, 30)?;
  let size = json!({"width":640,"height":360});
  let duration = Time::seconds(2);
  let s = Time::seconds(1);
  let edits: Vec<Edit> = serde_json::from_value(json!([
    {"op":"create","id":"sphere","name":"Slope","object":{"kind":"media","path":"slope.osv",
      "media":{"kind":"panorama","eye_size":1920,"duration":duration,"frame_duration":step,"has_audio":false,
        "tracking":{"span":{"start":Time::ZERO,"duration":duration},"frames":[
          {"at":Time::ZERO,"heading":0,"yaw":37,"pitch":-2,"people":[]}]}}}},
    {"op":"create","id":"side","name":"Passing","object":{"kind":"shot","source":"sphere","size":size,
      "duration":s,"camera":{"yaw":30,"projection":{"kind":"panorama","horizon":"locked"}}}},
    {"op":"create","id":"back","name":"Reverse","object":{"kind":"shot","source":"sphere","size":size,
      "duration":s,"offset":s,"camera":{"yaw":150,"projection":{"kind":"panorama","horizon":"locked"}}}},
    {"op":"create","id":"film","name":"Descent","object":{"kind":"sequence","size":size,"frame_duration":step,
      "shots":[{"id":"first","shot":"side"},{"id":"second","shot":"back"}]}}
  ]))?;
  w.apply(w.status()?.token, Actor::Agent, &edits)?;
  let mut view = viewer(&dir)?;
  let m = &mut view.model;
  m.select_sequence(id("film"))?;
  let look = crate::model::Look {
    shot: id("side"),
    placement: Some(id("first")),
    through: None,
    held_auto_zoom: Some(PanoramaZoom::default()),
    camera: Camera::default()
      .for_panorama(false)
      .with_follow(Some(PanoramaFollow::Ahead)),
  }
  .bind(m)
  .unwrap();
  m.look = Some(look.clone());
  m.reference = Some(Reference {
    source: ReferenceSource::PanoramaPreview {},
    project: m.project.clone(),
  });
  m.seek(Time::millis(1300));
  let docs = || ["film.review", "take.changes"].map(|file| fs::read(dir.join(file)).unwrap());
  let before = docs();
  let path = dir.join("take.workspace");
  save_update(&path, &view, Preferences::default(), "abcdef123456")?;
  let loaded = read(&path)?.0.model;
  assert!(loaded.panorama_pair() && loaded.preview_pair());
  assert!(loaded.reference.as_ref().unwrap().revision().is_none());
  assert_eq!(loaded.current(), Time::millis(1300));
  let actual = loaded.look.unwrap();
  assert_eq!(actual, look);
  assert!(actual.covers(Some(&id("second")), &id("back")));
  assert_eq!(before, docs());
  Ok(())
}

#[test]
fn handoff_keeps_the_camera_pair_overlay_independent_of_scene_visibility() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let dir = temp.path().canonicalize()?.join("movie");
  review_demo::create(&dir)?;
  let mut view = viewer(&dir)?;
  let docs = || -> Result<_> {
    Ok((
      fs::read(dir.join("take.changes"))?,
      fs::read(dir.join("first-light.review"))?,
    ))
  };
  let before = docs()?;
  let path = dir.join("camera.workspace");
  let m = &mut view.model;
  m.seek(Time::millis(750));
  m.guides = false;
  for (source, original) in [
    (ReferenceSource::ShotCameras { guides: true }, false),
    (ReferenceSource::ShotOriginal { guides: true }, true),
  ] {
    view.model.reference = Some(Reference {
      source,
      project: view.model.project.clone(),
    });
    save_update(&path, &view, Preferences::default(), "abcdef123456")?;
    let mut loaded = read(&path)?.0.model;
    assert_eq!(loaded.shot_original_pair(), original);
    assert_eq!(loaded.shot_camera_pair(), !original);
    assert!(loaded.visible_guides());
    assert_eq!(loaded.current(), Time::millis(750));
    loaded.reference = None;
    assert!(!loaded.visible_guides());
  }
  assert_eq!(before, docs()?);
  Ok(())
}

#[test]
fn handoff_keeps_a_suspended_camera_pair_on_its_input_link() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let dir = temp.path().canonicalize()?.join("movie");
  review_demo::create(&dir)?;
  let mut view = viewer(&dir)?;
  let docs =
    || ["first-light.review", "take.changes"].map(|name| fs::read(dir.join(name)).unwrap());
  let before = docs();
  let path = dir.join("linked.workspace");
  let m = &mut view.model;
  m.seek(Time::millis(750));
  m.guides = false;
  m.reference = Some(Reference {
    source: ReferenceSource::ShotOriginal { guides: true },
    project: m.project.clone(),
  });
  view.library.follow(m, id("summit"), Time::millis(750))?;
  assert!(m.shot_pair_expired());
  m.reference = None;
  view.library.follow(m, id("ridge"), Time::seconds(1))?;
  save_update(&path, &view, Preferences::default(), "abcdef123456")?;
  let mut next = reopen(&path)?;
  let m = &mut next.model;
  assert_eq!(m.source, Some(id("ridge")));
  m.back()?;
  assert!(next.library.camera_on_return(m).is_none());
  next.library.reconcile(m);
  m.back()?;
  assert_eq!(m.current(), Time::millis(750));
  assert!(matches!(
    next.library.camera_on_return(m),
    Some(ReferenceSource::ShotOriginal { guides: true })
  ));
  m.mode = Mode::Canvas;
  assert!(next.library.camera_on_return(m).is_none());
  next.library.reconcile(m);
  m.mode = Mode::Camera;
  assert!(next.library.camera_on_return(m).is_none());
  assert_eq!(before, docs());
  Ok(())
}

#[test]
fn restore_a_local_motion_point_and_its_parent_independently() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let dir = temp.path().canonicalize()?.join("project");
  review_demo::create(&dir)?;
  let mut view = viewer(&dir)?;
  let docs =
    || ["first-light.review", "take.changes"].map(|name| fs::read(dir.join(name)).unwrap());
  let before = docs();
  let path = dir.join("point.workspace");
  let m = &mut view.model;
  m.seek(Time::seconds(7));
  m.set_view_mode(Mode::Scene)?;
  m.inspect_point(id("crossing"), id("cabin"), [0.17, 0.43])?;
  m.set_view_mode(Mode::Camera)?;
  assert!(m.guide_view() && !m.visible_guides());
  m.set_guides(true);
  assert!(m.visible_guides());
  m.motion_point.as_mut().unwrap().follow = Some(Scale::Quad);
  assert_eq!(m.point_scale(), Some(Scale::Quad));
  m.set_view_mode(Mode::Scene)?;
  assert_eq!(m.point_scale(), None);
  let parent = m.motion_point.clone();
  m.inspect_input(id("crossing"), Time::seconds(4))?;
  assert!(m.motion_point.is_none());
  m.set_view_mode(Mode::Scene)?;
  m.inspect_point(id("crossing"), id("cables"), [0.78, 0.22])?;
  let child = m.motion_point.clone();
  assert_ne!(child, parent);
  save_update(&path, &view, Preferences::default(), "abcdef123456")?;
  let mut live = reopen(&path)?;
  let m = &mut live.model;
  assert_eq!(m.motion_point, child);
  m.back()?;
  assert_eq!(m.motion_point, parent);
  assert!(m.observing() && m.motion_trails && m.guides);
  assert_eq!(m.selected_part(), Some(&(id("crossing"), id("cabin"))));
  m.set_view_mode(Mode::Camera)?;
  assert!(m.visible_guides());
  assert_eq!(m.point_scale(), Some(Scale::Quad));
  m.set_guides(false);
  m.set_view_mode(Mode::Canvas)?;
  assert!(m.visible_guides());
  assert_eq!(m.point_scale(), Some(Scale::Quad));
  m.motion_point.as_mut().unwrap().input = id("replaced");
  m.reconcile_navigation()?;
  assert!(m.motion_point.is_none());
  assert_eq!(before, docs());
  Ok(())
}
