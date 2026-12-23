use super::*;
use crate::workspace::Document;
use review_core::Edit;

fn id(s: &str) -> Id {
  s.parse().unwrap()
}

fn fixture() -> Result<Arc<Project>> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?.join("preview");
  review_demo::create_composition(&dir)?;
  Ok(Document::discover(&dir.join("take.changes"))?.model.project)
}

fn solo(project: &Project, owner: &str, layer: &str) -> Result<Visibility> {
  let mut settings = Visibility::default();
  settings.preview(
    project,
    id(owner),
    id(layer),
    LayerScope::Layer,
    LayerMode::Solo,
  )?;
  Ok(settings)
}

#[test]
fn keep_the_actual_cut_and_only_the_selected_picture_during_an_overlap() -> Result<()> {
  let project = fixture()?;
  let settings = solo(&project, "windows", "nw")?;
  for ms in [2000, 2250, 3000, 3990, 4500] {
    let mut frame = project.frame(&id("film"), Time::millis(ms))?;
    let original = frame.clone();
    let status = settings.frame(&project, &mut frame);
    if matches!(ms, 2000 | 4500) {
      assert_eq!(status, Some(SoloFrame::Outside));
      assert_eq!(frame, original);
      continue;
    }
    assert_eq!(status, Some(SoloFrame::Applied));
    assert_eq!(
      frame.transition.as_ref().map(|t| t.progress),
      original.transition.as_ref().map(|t| t.progress)
    );
    assert_eq!(frame.audio, original.audio);
    assert_eq!(frame.sources().len(), 1, "overlap at {ms}");
    assert_eq!(frame.sources()[0].media, id("ridge"));
    assert!(frame.post.iter().all(|effect| effect.overlay().is_none()));
    for (_, picture) in frame.pictures() {
      assert!(picture.post.iter().all(|effect| effect.overlay().is_none()));
    }
  }
  Ok(())
}

#[test]
fn follow_a_subject_into_a_filmed_insert_and_leave_its_own_effects() -> Result<()> {
  let project = fixture()?;
  let mut settings = solo(&project, "vista", "sign")?;
  let mut frame = project.frame(&id("film"), Time::seconds(3))?;
  assert_eq!(
    settings.frame(&project, &mut frame),
    Some(SoloFrame::Applied)
  );
  let Content::Scene { layers, .. } = &frame.picture.content else {
    unreachable!()
  };
  assert_eq!(layers.len(), 1);
  assert_eq!(layers[0].layer, id("se"));
  let Content::Filmed { picture, .. } = &layers[0].content else {
    unreachable!()
  };
  assert_eq!(picture.post.len(), 2);
  assert_eq!(frame.sources().len(), 1);
  assert_eq!(frame.sources()[0].media, id("heading"));
  settings.preview(
    &project,
    id("windows"),
    id("se"),
    LayerScope::Layer,
    LayerMode::Hidden,
  )?;
  let mut frame = project.frame(&id("film"), Time::seconds(3))?;
  assert_eq!(
    settings.frame(&project, &mut frame),
    Some(SoloFrame::Outside)
  );
  assert!(frame.sources().iter().any(|s| s.media == id("ridge")));
  let mut picture = project.picture(&id("sign"), Time::millis(250))?;
  assert_eq!(
    settings.picture(&project, &mut picture, Mode::Camera),
    Some(SoloFrame::Empty)
  );
  assert!(picture.sources().is_empty());
  Ok(())
}

#[test]
fn keep_an_overlay_that_carries_the_subject_and_respect_overlay_solo() -> Result<()> {
  let p = fixture()?;
  let opening = id("opening");
  let mut post = p.shot(&opening)?.post.clone();
  let mut insert = p
    .get(&id("windows"))?
    .object
    .layer(&id("se"))
    .unwrap()
    .clone();
  for name in ["left", "right"] {
    insert.id = id(name);
    post.push(Effect::Overlay {
      layer: Box::new(insert.clone()),
    });
  }
  let project = p.edit(&[Edit::SetPost {
    id: opening.clone(),
    post,
  }])?;
  let direct = || project.picture(&opening, Time::seconds(1));
  let mut pic = direct()?;
  let settings = solo(&project, "vista", "sign")?;
  assert_eq!(
    settings.picture(&project, &mut pic, Mode::Camera),
    Some(SoloFrame::Applied)
  );
  let kept = pic
    .post
    .iter()
    .filter_map(Effect::overlay)
    .map(|l| l.layer.clone())
    .collect::<Vec<_>>();
  assert_eq!(kept, [id("left"), id("right")]);
  assert_eq!(pic.sources().len(), 2);
  assert!(pic.sources().iter().all(|s| s.media == id("heading")));
  let mut pic = direct()?;
  let settings = solo(&project, "opening", "location")?;
  assert_eq!(
    settings.picture(&project, &mut pic, Mode::Camera),
    Some(SoloFrame::Applied)
  );
  assert_eq!(pic.sources().len(), 2);
  assert_eq!(pic.sources()[0].media, id("ridge"));
  assert_eq!(pic.sources()[1].media, id("subtitle"));
  Ok(())
}
