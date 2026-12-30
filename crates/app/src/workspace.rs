//! Local presentation settings live in a separate file. No workspace
//! operation changes the working document, its history or any original.
mod resume;
#[cfg(test)]
mod update_tests;
use crate::{
  model::{Mode, Model, Scope},
  timeline::Viewport,
};
use anyhow::{Context, Result, ensure};
use resume::Resume;
use review_agent::Session;
use review_core::{Id, Time};
use review_media::MediaRoot;
use review_render::Observer;
use review_store::{History, WorkingCopy};
use serde::{Deserialize, Serialize};
use std::{
  fs,
  io::Write,
  path::{Path, PathBuf},
};
use uuid::Uuid;

pub struct Document {
  pub session: Session,
  pub resumed: Option<(resume::Presentation, Option<crate::versions::Proposal>)>,
  pub work: WorkingCopy,
  pub model: Model,
  pub media: MediaRoot,
}

impl Document {
  pub fn open(
    working: &Path,
    project: Option<&Path>,
    root: Option<&Path>,
    sequence: Option<Id>,
  ) -> Result<Self> {
    let working = working.canonicalize()?;
    let project = project.map(Path::canonicalize).transpose()?;
    let media = MediaRoot::configured(root.unwrap_or_else(|| working.parent().unwrap()))?;
    let root = media.primary().to_owned();
    let work = WorkingCopy::open(&working)?;
    let history = project.as_deref().map(History::open).transpose()?;
    let model = Model::open(work.state()?, history, sequence)?;
    let session = Session {
      working: Some(working),
      project,
      media_root: Some(root),
      output: None,
      ..Default::default()
    };
    Ok(Self {
      session,
      resumed: None,
      work,
      model,
      media,
    })
  }

  /// The picker identifies a working file. Attach only a unique matching
  /// sibling history and otherwise keep the copy detached and usable.
  pub fn discover(working: &Path) -> Result<Self> {
    let mut doc =
      Self::open(working, None, None, None).context("Choose a V2 working file (.changes)")?;
    let root = doc.session.media_root.as_ref().unwrap();
    let histories = fs::read_dir(root)?
      .flatten()
      .map(|entry| entry.path())
      .filter(|path| path.extension().is_some_and(|e| e == "review"))
      .filter_map(|path| {
        let history = History::open(&path).ok()?;
        let info = history.info().ok()?;
        (info.project == doc.model.status.project
          && info.revisions.iter().any(|r| r.id == doc.model.status.base))
        .then_some((path, history, info))
      })
      .take(2)
      .collect::<Vec<_>>();
    if histories.len() == 1 {
      let (path, history, info) = histories.into_iter().next().unwrap();
      doc.session.project = Some(path);
      doc.model.history = Some(history);
      doc.model.info = Some(info);
    }
    Ok(doc)
  }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
  working_id: Uuid,
  sequence: Option<Id>,
  placement: Option<Id>,
  local: Time,
  sequence_at: Time,
  source: Option<Id>,
  source_at: Time,
  scope: Scope,
  mode: Mode,
  observer: [f64; 3],
  #[serde(default)]
  navigation: crate::model::Navigation,
  #[serde(default)]
  expanded_layer: Option<(Id, Id)>,
  #[serde(default)]
  pinned_scene: Option<Id>,
  #[serde(default)]
  pinned_branch: Option<Id>,
  #[serde(default)]
  frame_layer: bool,
  #[serde(default)]
  hide_guides: bool,
  #[serde(default)]
  motion_trails: bool,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  motion_point: Option<crate::model::MotionPoint>,
  viewport: [f32; 2],
  panels: [bool; 3],
  #[serde(default)]
  quality: crate::preview::Quality,
  muted: bool,
  looping: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Workspace {
  working: PathBuf,
  project: Option<PathBuf>,
  media_root: Option<PathBuf>,
  #[serde(skip_serializing_if = "Option::is_none")]
  initial_at: Option<Time>,
  selection: Option<Selection>,
  #[serde(skip_serializing_if = "Option::is_none")]
  resume: Option<Resume>,
}

#[derive(Clone, Copy, Default)]
pub struct Preferences {
  pub viewport: Viewport,
  pub panels: Option<[bool; 3]>,
  pub quality: crate::preview::Quality,
  pub muted: bool,
  pub looping: bool,
}

pub fn read(path: &Path) -> Result<(Document, Preferences)> {
  open(path, true)
}

// A direct host argument may grant a service for one process. Persistent
// connections belong in the private folder store, outside recovery files.
fn check_workspace_root(root: Option<&Path>) -> Result<()> {
  if let Some(path) = root {
    ensure!(
      review_media::RemoteAddress::from_host(path)?.is_none(),
      "Use Source folders to connect a service in a workspace"
    );
  }
  Ok(())
}

fn open(path: &Path, resume: bool) -> Result<(Document, Preferences)> {
  ensure!(
    path.extension().is_some_and(|e| e == "workspace"),
    "expected a .workspace file"
  );
  let base = path.parent().context("workspace needs a parent folder")?;
  let state: Workspace = serde_json::from_slice(&fs::read(path)?)?;
  let working = base.join(&state.working);
  let project = state.project.map(|p| base.join(p)).filter(|p| p.is_file());
  check_workspace_root(state.media_root.as_deref())?;
  let root = state.media_root.map(|p| base.join(p));
  let mut doc = Document::open(&working, project.as_deref(), root.as_deref(), None)?;
  let mut prefs = Preferences::default();
  if let Some(at) = state.initial_at {
    doc.model.seek(at);
  }
  if let Some(s) = state.selection
    && s.working_id == doc.model.status.id
  {
    let m = &mut doc.model;
    if let Some(id) = &s.sequence
      && m.project.sequence(id).is_ok()
    {
      m.select_sequence(id.clone())?;
    }
    let anchor = s
      .placement
      .filter(|_| s.sequence == m.sequence)
      .map(|id| (id, s.local));
    m.restore_anchor(anchor, s.sequence_at);
    if let Some(id) = s.source {
      if m.select_source(Some(id.clone())).is_ok() {
        m.seek(s.source_at);
      } else {
        // Reconcile after restoring the whole route. More than one level
        // can disappear while the workspace is closed.
        m.source = Some(id);
      }
    }
    m.navigation = s.navigation;
    m.expanded_layer = s.expanded_layer;
    m.frame_layer = s.frame_layer;
    m.scope = s.scope;
    m.guides = !s.hide_guides;
    m.motion_trails = s.motion_trails;
    m.motion_point = s.motion_point;
    m.reconcile_navigation()?;
    if let Some(scene) = s.pinned_scene
      && s.sequence == m.sequence
    {
      m.restore_lanes(scene, s.pinned_branch);
    }
    m.mode = s.mode;
    let restore = |pose: &mut Observer, [yaw, pitch, zoom]: [f64; 3]| {
      let current = Observer {
        yaw,
        pitch,
        zoom,
        ..*pose
      };
      if current.valid() {
        *pose = current;
      }
    };
    restore(&mut m.observer, s.observer);
    prefs = Preferences {
      viewport: Viewport::new(s.viewport[0], s.viewport[1]).unwrap_or_default(),
      panels: Some(s.panels),
      quality: s.quality,
      muted: s.muted,
      looping: s.looping,
    };
    m.viewport = prefs.viewport;
    if let Some(transfer) = state.resume {
      if !resume {
        transfer.restore_text(&mut doc);
      } else if let Err(e) = transfer.restore(&mut doc) {
        eprintln!("Could not restore the previous comparison: {e:#}");
        return open(path, false);
      }
    }
  }
  Ok((doc, prefs))
}

pub fn save(path: &Path, session: &Session, m: &Model, prefs: Preferences) -> Result<()> {
  persist(path, session, m, prefs, None)
}

pub fn save_update(
  path: &Path,
  view: &crate::Review,
  prefs: Preferences,
  replacement: &str,
) -> Result<serde_json::Value> {
  let resume = Resume::capture(view, prefs.viewport, replacement);
  // Commit the exact response in the same atomic write as the checked
  // workspace. A timeout during that write must not lose the receipt.
  let receipt = serde_json::to_value(&resume.handoff)?;
  persist(
    path,
    &view.active_session()?,
    &view.model,
    prefs,
    Some(resume),
  )?;
  Ok(receipt)
}

fn persist(
  path: &Path,
  session: &Session,
  m: &Model,
  prefs: Preferences,
  resume: Option<Resume>,
) -> Result<()> {
  ensure!(
    path.extension().is_some_and(|e| e == "workspace"),
    "expected a .workspace file"
  );
  let parent = path
    .parent()
    .context("workspace needs a directory")?
    .canonicalize()?;
  let relative = |p: &PathBuf| p.strip_prefix(&parent).unwrap_or(p).to_owned();
  let bookmark = m.bookmark();
  let (placement, local) = bookmark.anchor.unzip();
  let selection = Selection {
    working_id: m.status.id,
    sequence: bookmark.sequence,
    placement,
    local: local.unwrap_or_default(),
    sequence_at: bookmark.at,
    source: m.source.clone(),
    source_at: m.current(),
    scope: m.scope,
    mode: m.mode,
    hide_guides: !m.guides,
    motion_trails: m.motion_trails,
    motion_point: m.motion_point.clone(),
    observer: [m.observer.yaw, m.observer.pitch, m.observer.zoom],
    navigation: m.navigation.clone(),
    expanded_layer: m.expanded_layer.clone(),
    pinned_scene: m.scene_lanes.as_ref().map(|l| l.tracks.scene.clone()),
    pinned_branch: m.scene_lanes.as_ref().and_then(|l| l.tracks.branch.clone()),
    frame_layer: m.frame_layer,
    viewport: [prefs.viewport.zoom, prefs.viewport.start],
    panels: prefs.panels.unwrap_or([true, true, false]),
    quality: prefs.quality,
    muted: prefs.muted,
    looping: prefs.looping,
  };
  check_workspace_root(session.media_root.as_deref())?;
  let workspace = Workspace {
    working: relative(session.working.as_ref().context("no working file")?),
    project: session.project.as_ref().map(relative),
    media_root: session.media_root.as_ref().map(relative),
    initial_at: None,
    selection: Some(selection),
    resume,
  };
  let mut file = tempfile::Builder::new()
    .suffix(".workspace")
    .tempfile_in(parent)?;
  serde_json::to_writer_pretty(&mut file, &workspace)?;
  writeln!(file)?;
  file.as_file().sync_all()?;
  if let Some(transfer) = &workspace.resume {
    // Resolve every identity and both playheads before replacing the last usable workspace.
    let (restored, presentation) = read(file.path())?;
    ensure!(
      transfer.matches(&restored, m)
        && presentation.viewport.zoom == prefs.viewport.zoom
        && presentation.viewport.start == prefs.viewport.start,
      "Could not preserve the current inspection"
    );
  }
  file.persist(path)?;
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;
  use review_core::{Edit, Project};
  use review_store::Actor;
  use serde_json::json;

  fn id(s: &str) -> Id {
    s.parse().unwrap()
  }
  pub(super) fn fixture() -> Result<Vec<Edit>> {
    let size = json!({"width":1920,"height":1080});
    let edits = json!([
      {"op":"create","id":"art","name":"Still","object":{"kind":"media","path":"ridge.png","media":{"kind":"image","size":size}}},
      {"op":"create","id":"shot","name":"Shot","object":{"kind":"shot","size":size,"duration":{"ticks":3,"scale":1},"source":"art"}},
      {"op":"create","id":"film","name":"Main","object":{"kind":"sequence","size":size,"frame_duration":{"ticks":1,"scale":24},
        "shots":[{"id":"one","shot":"shot"},{"id":"two","shot":"shot"},{"id":"three","shot":"shot"}]}},
    ]);
    let batch: Vec<Edit> = serde_json::from_value(edits)?;
    Project::default().edit(&batch)?;
    Ok(batch)
  }

  #[test]
  fn inspect_nested_inputs_across_reorder_removal_and_reopen() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let history = History::create(root.join("cut.review"))?;
    let working = root.join("take.changes");
    let workspace = root.join("local.workspace");
    let work = history.checkout(history.head(&id("main"))?, &working)?;
    let mut batch = fixture()?;
    for (asset, shape) in [("arch", "cylinder"), ("post", "box")] {
      batch.push(serde_json::from_value(json!({
        "op":"create","id":asset,"name":asset,
        "object":{"kind":"geometry","shape":shape}
      }))?);
    }
    let first = work.apply(work.status()?.token, Actor::Agent, &batch)?;
    let mut doc = Document::discover(&working)?;
    let m = &mut doc.model;
    m.seek(Time::millis(4125));
    let here = Time::millis(1750);
    m.inspect_input(id("shot"), here)?;
    m.inspect_input(id("arch"), Time::ZERO)?;
    m.set_pose(Observer {
      yaw: 160.,
      pitch: 33.,
      ..m.pose()
    });
    m.inspect_input(id("post"), Time::ZERO)?;
    assert_eq!(m.pose().yaw, Model::asset_pose().yaw);
    m.set_pose(Observer {
      yaw: 11.,
      ..m.pose()
    });
    let unchanged = fs::read(&working)?;
    save(&workspace, &doc.session, m, Preferences::default())?;
    let mut reopened = read(&workspace)?.0.model;
    assert_eq!(reopened.pose().yaw, 11.);
    reopened.back()?;
    assert_eq!(reopened.pose().yaw, 160.);
    reopened.back()?;
    assert_eq!(reopened.current(), here);
    assert!(unchanged == fs::read(&working)?);
    let update = work.apply(
      first.status.token,
      Actor::Agent,
      &[
        Edit::Reorder {
          id: id("film"),
          order: ["three", "one", "two"].map(id).into(),
        },
        Edit::Remove { id: id("post") },
        Edit::Remove { id: id("arch") },
      ],
    )?;
    let before = fs::read(&working)?;
    let touched = m.refresh(update)?;
    assert!(touched.picture && touched.clock);
    let mut restored = read(&workspace)?.0.model;
    for v in [m, &mut restored] {
      assert_eq!(v.source.as_ref(), Some(&id("shot")));
      assert_eq!(v.current(), here);
      v.inspect_input(id("art"), Time::ZERO)?;
      v.select_source(Some(id("shot")))?;
      assert_eq!(v.parent_id(), None);
      v.back()?;
      assert!(v.source.is_none());
      assert_eq!(v.current(), Time::millis(7125));
    }
    assert!(before == fs::read(&working)?);
    Ok(())
  }

  #[test]
  fn service_roots_cannot_enter_a_workspace_or_its_recovery_record() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let history = History::create(root.join("cut.review"))?;
    let working = root.join("take.changes");
    let work = history.checkout(history.head(&id("main"))?, &working)?;
    work.apply(work.status()?.token, Actor::Agent, &fixture()?)?;
    let doc = Document::open(&working, None, Some(Path::new("s3://sample/rushes")), None)?;
    let path = root.join("local.workspace");
    fs::write(&path, br#"{"working":"take.changes"}"#)?;
    let before = fs::read(&path)?;
    assert!(save(&path, &doc.session, &doc.model, Preferences::default()).is_err());
    assert_eq!(before, fs::read(&path)?);
    fs::write(
      &path,
      br#"{"working":"take.changes","media_root":"s3://sample/rushes"}"#,
    )?;
    assert!(read(&path).is_err());
    Ok(())
  }

  #[test]
  fn missing_root_does_not_fall_back_to_a_same_named_file() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let history = History::create(root.join("cut.review"))?;
    let work = history.checkout(history.head(&id("main"))?, root.join("take.changes"))?;
    work.apply(work.status()?.token, Actor::Agent, &fixture()?)?;
    let path = root.join("local.workspace");
    fs::write(
      &path,
      br#"{"working":"take.changes","media_root":"disconnected"}"#,
    )?;
    fs::write(root.join("ridge.png"), b"another file")?;
    let (doc, _) = read(&path)?;
    let media = doc.media;
    assert!(media.resolve("ridge.png").is_err());
    let report = media.report(&doc.model.project)?;
    assert_eq!(
      report.folder_problem,
      Some(review_media::LinkState::Missing)
    );
    assert_eq!(
      report.sources[&id("art")].state,
      review_media::LinkState::Missing
    );
    fs::create_dir(root.join("disconnected"))?;
    fs::write(root.join("disconnected/ridge.png"), b"original")?;
    assert_eq!(fs::read(media.resolve("ridge.png")?)?, b"original");
    Ok(())
  }

  #[test]
  fn keep_the_inspected_frame_when_the_length_of_a_transition_changes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let history = History::create(root.join("cut.review"))?;
    let working = root.join("take.changes");
    let path = root.join("view.workspace");
    let work = history.checkout(history.head(&id("main"))?, &working)?;
    let overlap = |millis| -> Result<Edit> {
      Ok(serde_json::from_value(json!({
        "op":"set_transition","id":"film","placement":"two",
        "transition":{"from":"one","duration":Time::millis(millis)}
      }))?)
    };
    let mut edits = fixture()?;
    edits.push(overlap(1000)?);
    let state = work.apply(work.status()?.token, Actor::Agent, &edits)?;
    let mut doc = Document::discover(&working)?;
    let m = &mut doc.model;
    m.seek(Time::millis(2750));
    assert_eq!(m.cut().unwrap().placement, id("two"));
    m.inspect_side(id("one"))?;
    m.mode = Mode::Canvas;
    save(&path, &doc.session, m, Preferences::default())?;
    let changed = work.apply(state.status.token, Actor::Agent, &[overlap(500)?])?;
    let unchanged = fs::read(&working)?;
    m.refresh(changed)?;
    let reopened = read(&path)?.0;
    for model in [&*m, &reopened.model] {
      assert_eq!(model.mode, Mode::Canvas);
      assert_eq!(model.at, Time::millis(2750));
      assert_eq!(model.cut().unwrap().placement, id("two"));
      assert_eq!(model.inspected_cut().unwrap().placement, id("one"));
    }
    assert_eq!(unchanged, fs::read(&working)?);
    m.refresh(work.apply(m.status.token, Actor::Agent, &[overlap(125)?])?)?;
    assert_eq!(m.at, Time::millis(2750));
    assert!(m.inspect_outgoing.is_none() && m.overlap().is_none());
    m.seek(Time::millis(2900));
    assert_eq!(m.inspected_cut().unwrap().placement, id("two"));
    Ok(())
  }

  #[test]
  fn preserve_the_second_instance_across_reorder_live_and_after_reopen() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let path = root.join("cut.review");
    let working = root.join("take.changes");
    let workspace = root.join("last.workspace");
    let history = History::create(&path)?;
    let work = history.checkout(history.head(&id("main"))?, &working)?;
    let state = work.apply(work.status()?.token, Actor::Agent, &fixture()?)?;
    fs::write(
      &workspace,
      br#"{"working":"take.changes","initial_at":{"ticks":4,"scale":1}}"#,
    )?;
    assert_eq!(read(&workspace)?.0.model.at, Time::millis(4000));
    let mut doc = Document::discover(&working)?;
    assert!(doc.model.history.is_some());
    let m = &mut doc.model;
    m.seek(Time::millis(4125));
    assert_eq!(m.cut().unwrap().placement, id("two"));
    m.mode = Mode::Scene;
    m.observer.yaw = 65.;
    m.guides = false;
    m.select_source(Some(id("art")))?;
    let prefs = Preferences {
      viewport: Viewport::new(4., 0.36)?,
      quality: crate::preview::Quality::FullHd,
      muted: true,
      looping: true,
      panels: Some([false, true, true]),
    };
    let before = fs::read(&working)?;
    save(&workspace, &doc.session, m, prefs)?;
    assert!(!fs::read_to_string(&workspace)?.contains(root.to_str().unwrap()));
    assert!(before == fs::read(&working)?);
    let update = work.apply(
      state.status.token,
      Actor::Agent,
      &[Edit::Reorder {
        id: id("film"),
        order: ["three", "one", "two"].map(id).into(),
      }],
    )?;
    let expected = Time::millis(7125);
    let refreshed = m.refresh(update)?;
    assert!(!refreshed.picture && !refreshed.clock && !refreshed.waveform);
    assert_eq!(m.at, expected);
    assert_eq!(m.source, Some(id("art")));
    let unchanged = fs::read(&working)?;
    let (saved, settings) = read(&workspace)?;
    assert_eq!(saved.model.at, expected);
    assert_eq!(saved.model.source, Some(id("art")));
    assert_eq!(saved.model.mode, Mode::Scene);
    assert_eq!(saved.model.observer.yaw, 65.);
    assert!(!saved.model.guides);
    assert_eq!(settings.panels, prefs.panels);
    assert_eq!(settings.viewport, prefs.viewport);
    assert!(settings.muted && settings.looping);
    assert_eq!(settings.quality, prefs.quality);
    assert!(unchanged == fs::read(&working)?);
    assert!(save(&working, &doc.session, m, prefs).is_err());
    fs::copy(&path, root.join("duplicate.review"))?;
    assert!(Document::discover(&working)?.model.history.is_none());
    fs::rename(&path, root.join("away"))?;
    let (detached, _) = read(&workspace)?;
    assert_eq!(detached.model.at, expected);
    assert!(detached.model.history.is_none());
    Ok(())
  }
}
