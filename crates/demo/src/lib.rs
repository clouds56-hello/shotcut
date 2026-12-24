//! Build an original project with the same public API as any other client.
//! The establishing shot is a selection from a real compressed recording.
//! The other two shots share a live six-plane space and an animated rig.
#![forbid(unsafe_code)]
mod art;
mod color;
mod composition;
mod mix;
mod motion;
mod music;
mod stage;
mod tempo;

use anyhow::{Context, Result};
use review_agent::{MovieOptions, Origin};
use review_core::*;
use review_media::{Engine, MediaRoot, export, save_png};
use review_store::{Actor, History, Snapshot, Status, WorkingCopy};
use std::{fs, path::Path};

const SPACE: Size = Size {
  width: 1600,
  height: 900,
};
const OUTPUT: Size = Size {
  width: 1280,
  height: 720,
};
const TRIP: u64 = 6500;

fn id(s: &str) -> Id {
  s.parse().expect("constant project ID")
}
fn object(key: &str, name: &str, object: Object) -> Edit {
  Edit::Create {
    id: id(key),
    name: name.into(),
    object,
  }
}
fn media(root: &MediaRoot, key: &str, name: &str, path: &str) -> Result<Edit> {
  Ok(object(key, name, Object::Media(root.import(path, true)?)))
}

fn curve(property: Property, easing: Easing, values: &[(u64, f64)]) -> Channel {
  Channel {
    target: None,
    property,
    keys: values
      .iter()
      .map(|&(ms, value)| Key {
        at: Time::millis(ms),
        value,
        easing,
      })
      .collect(),
  }
}

fn local(ms: u64, channels: Vec<Channel>) -> Option<Motion> {
  Some(Motion::Inline {
    animation: Animation {
      duration: Time::millis(ms),
      channels,
    },
  })
}

fn plane(source: &str, z: f64, width: f64, y: f64) -> Layer {
  Layer {
    controls: None,
    name: None,
    blend: Default::default(),
    blend_space: Default::default(),
    time_map: Default::default(),
    material: None,
    id: id(source),
    source: id(source),
    span: Span {
      start: Time::ZERO,
      duration: Time::millis(TRIP),
    },
    offset: Time::ZERO,
    transform: Transform {
      x: 0.,
      y,
      z,
      width,
      height: width * 9. / 16.,
      rotation: 0.,
      ..Default::default()
    },
    opacity: 1.,
    visible: true,
    motion: None,
    mesh: None,
  }
}

fn landscape() -> Vec<Layer> {
  let mut clouds = plane("clouds", -180., 1840., 0.);
  clouds.mesh = Some(Mesh {
    columns: 4,
    rows: 3,
    amount: 0.,
    offsets: vec![
      [0., 0.],
      [0.02, 0.016],
      [-0.03, -0.006],
      [0., 0.],
      [0., 0.],
      [0.04, -0.01],
      [-0.02, 0.013],
      [0., 0.],
      [0., 0.],
      [0., 0.],
      [0., 0.],
      [0., 0.],
    ]
    .into(),
  });
  clouds.motion = local(
    TRIP,
    vec![
      curve(
        Property::Deformation,
        Easing::Smooth,
        &[(0, 0.), (3300, 1.), (TRIP, 0.15)],
      ),
      curve(Property::X, Easing::Linear, &[(0, -38.), (TRIP, 38.)]),
    ],
  );
  vec![
    plane("sky", -240., 1900., 0.),
    clouds,
    plane("peaks", -100., 1780., 0.),
    plane("forest", 120., 1800., 63.),
  ]
}

fn scene(layers: Vec<Layer>) -> Object {
  Object::Scene2D(Stage {
    rig: Default::default(),
    size: SPACE,
    duration: Time::millis(TRIP),
    layers,
  })
}

fn shot(source: &str, start: u64, duration: u64, zoom: f64, motion: Option<Motion>) -> Object {
  Object::from(Shot {
    time_map: Default::default(),
    focus_target: None,
    tracking: None,
    source: id(source),
    size: OUTPUT,
    offset: Time::millis(start),
    duration: Time::millis(duration),
    camera: Camera {
      zoom,
      projection: Projection::Perspective { distance: 3600. },
      ..Default::default()
    },
    motion,
    post: vec![],
  })
}

fn cut(shots: &[(&str, &str)], audio: Vec<Sound>) -> Object {
  Object::Sequence(Sequence {
    post: Vec::new(),
    size: OUTPUT,
    frame_duration: Time::new(1, 24).unwrap(),
    shots: shots
      .iter()
      .map(|&(place, shot)| Placement {
        transition: None,
        id: id(place),
        shot: id(shot),
      })
      .collect(),
    audio,
  })
}

fn recording(dir: &Path, root: &MediaRoot, assets: &[Edit]) -> Result<()> {
  let mut batch = assets.to_vec();
  let pan = local(
    3000,
    vec![
      curve(Property::X, Easing::Linear, &[(0, -174.), (3000, -76.)]),
      curve(Property::Y, Easing::Smooth, &[(0, -56.), (3000, 0.)]),
      curve(Property::Zoom, Easing::Smooth, &[(0, 1.46), (3000, 1.24)]),
    ],
  );
  batch.extend([
    object("valley", "Morning valley", scene(landscape())),
    object("pan", "Dawn", shot("valley", 0, 3000, 1., pan)),
    object("recording", "Ridge", cut(&[("single", "pan")], vec![])),
  ]);
  let project = Project::default().edit(&batch)?;
  export(
    root.clone(),
    &project,
    &id("recording"),
    &dir.join("ridge.mp4"),
    false,
  )?;
  Ok(())
}

fn summit_camera() -> CameraSuggestion {
  // The summit drifts to the left while the original camera pulls back.
  // Leave some sky at the top and bring the forest into the lower third.
  let key = |ms, center, zoom, roll| FramingKey {
    at: Time::millis(ms),
    center,
    zoom,
    roll,
    easing: Easing::Smooth,
  };
  let peak = |ms, bounds| SubjectGuide {
    at: Time::millis(ms),
    bounds: Some(bounds),
  };
  CameraSuggestion {
    gate: None,
    keys: vec![
      key(0, [0.348, 0.345], 1.72, -1.6),
      key(950, [0.379, 0.393], 1.46, -0.5),
      key(2500, [0.486, 0.478], 1.08, 0.),
    ],
    guides: vec![
      peak(0, [0.216, 0.079, 0.369, 0.352]),
      peak(1150, [0.202, 0.072, 0.348, 0.322]),
      peak(2500, [0.192, 0.068, 0.337, 0.303]),
    ],
    note: "Start near the peak. Ease back to reveal the trees.".into(),
  }
}

fn crossing(batch: &mut Vec<Edit>) {
  let mut layers = landscape();
  let mut cabin = plane("cabin", 0., 320., 0.);
  cabin.transform.height = 304.;
  cabin.motion = Some(Motion::Asset { id: id("ride") });
  let trees = layers.pop().unwrap();
  layers.extend([plane("cables", 0., 1600., 0.), cabin, trees]);
  // The hanger rolls along the upper cable. The cabin center is 139 pixels lower.
  let y = |x: f64| 0.11 * x - 66.;
  let ride = Animation {
    duration: Time::millis(TRIP),
    channels: vec![
      curve(Property::X, Easing::Linear, &[(0, -390.), (TRIP, 440.)]),
      curve(
        Property::Y,
        Easing::Linear,
        &[(0, y(-390.)), (TRIP, y(440.))],
      ),
      curve(
        Property::Rotation,
        Easing::Smooth,
        &[(0, -0.6), (2100, 0.7), (4650, -0.5), (TRIP, 0.4)],
      ),
    ],
  };
  let wide = local(
    3500,
    vec![
      curve(Property::X, Easing::Smooth, &[(0, -60.), (3500, 0.)]),
      curve(Property::Zoom, Easing::Smooth, &[(0, 1.12), (3500, 1.18)]),
    ],
  );
  let tracking = local(
    3000,
    vec![
      curve(Property::X, Easing::Linear, &[(0, 68.), (3000, 372.)]),
      curve(Property::Y, Easing::Linear, &[(0, -42.), (3000, -6.)]),
    ],
  );
  batch.extend([
    object("ride", "Cable traverse", Object::Animation(ride)),
    object("crossing", "Alpine crossing", scene(layers)),
    object(
      "wide",
      "Over the valley",
      shot("crossing", 0, 3500, 1., wide),
    ),
    object(
      "detail",
      "On the lift",
      shot("crossing", 3500, 3000, 1.52, tracking),
    ),
  ]);
}

#[derive(Clone, Copy, PartialEq)]
enum Edition {
  Crossing,
  Composition,
  Motion,
  Tempo,
  Mix,
  Color,
}

fn polish_crossing() -> Vec<Edit> {
  vec![
    Edit::SetCamera {
      id: id("detail"),
      camera: Camera {
        zoom: 2.42,
        projection: Projection::Perspective { distance: 3600. },
        ..Default::default()
      },
    },
    Edit::SetPost {
      id: id("wide"),
      post: vec![
        Effect::Contrast {
          amount: 1.07.into(),
        },
        Effect::Saturation {
          amount: 1.15.into(),
        },
      ],
    },
    Edit::SetPost {
      id: id("detail"),
      post: vec![
        Effect::Exposure { stops: 0.08.into() },
        Effect::Saturation {
          amount: 1.06.into(),
        },
      ],
    },
  ]
}

fn build(dir: &Path, edition: Edition) -> Result<()> {
  let composed = matches!(
    edition,
    Edition::Composition | Edition::Tempo | Edition::Mix | Edition::Color
  );
  let skiing = edition == Edition::Motion;
  art::generate(dir, !skiing)?;
  music::generate(dir)?;
  let root = MediaRoot::new(dir)?;
  let mut batch = vec![];
  for (key, name) in [
    ("sky", "Daybreak"),
    ("clouds", "Cloud drift"),
    ("peaks", "Snow line"),
    ("forest", "Fir trees"),
  ]
  .into_iter()
  .chain(
    (!skiing)
      .then_some([("cables", "Lift cables"), ("cabin", "Red gondola")])
      .into_iter()
      .flatten(),
  ) {
    batch.push(media(&root, key, name, &format!("{key}.png"))?);
  }
  recording(dir, &root, &batch)?;
  batch.push(media(&root, "bells", "Morning bells", "bells.wav")?);
  batch.push(media(&root, "ridge", "First light on snow", "ridge.mp4")?);
  let selection = Clip {
    source: id("ridge"),
    span: Span {
      start: Time::millis(250),
      duration: Time::millis(2500),
    },
    description: "A gentle pull back from the summit into the valley.".into(),
    moments: vec![
      Moment {
        at: Time::ZERO,
        text: "Snow in the first light".into(),
      },
      Moment {
        at: Time::millis(1900),
        text: "The tree line comes into view".into(),
      },
    ],
    suggested_camera: Some(summit_camera()),
    image_quality: Some(94),
  };
  batch.push(object(
    "summit",
    "Dawn over the ridge",
    Object::Clip(selection),
  ));
  batch.push(object(
    "opening",
    "First light",
    shot("summit", 0, 2500, 1., None),
  ));
  if skiing {
    motion::build(dir, &root, &mut batch)?;
  } else {
    crossing(&mut batch);
  }
  batch.push(object(
    "film",
    "First Light",
    cut(
      &[
        ("dawn", "opening"),
        ("valley", "wide"),
        (if skiing { "pursuit" } else { "passengers" }, "detail"),
      ],
      vec![Sound {
        balance: 0.,
        low_cut_hz: 0,
        envelope: Default::default(),
        id: id("music"),
        source: id("bells"),
        offset: Time::ZERO,
        gain: 0.87,
        span: Span {
          start: Time::ZERO,
          duration: Time::seconds(9),
        },
      }],
    ),
  ));
  if skiing {
    batch.push(motion::join());
  }
  let mut session = Session::open(dir)?;
  session.save(
    "assembly",
    if skiing {
      "Film two riders in a shared scene"
    } else {
      "Assemble the dawn crossing"
    },
    &batch,
  )?;
  let second = if skiing {
    session.save(
      "follow",
      "Follow the leading skier and refine both turns",
      &motion::follow(),
    )?
  } else {
    session.save(
      "close-up",
      "Follow the passengers closer and warm the crossing",
      &polish_crossing(),
    )?
  };
  if composed {
    let edits = composition::edits(dir, &root, &second.project)?;
    let cut = session.save(
      "four-views",
      "Add the opening titles and four views of the ridge",
      &edits,
    )?;
    session.save(
      "focus",
      "Pull focus from the ridge to the passengers",
      &composition::change_focus(&cut.project)?,
    )?;
  }
  if matches!(edition, Edition::Tempo | Edition::Mix | Edition::Color) {
    session.save(
      "tempo",
      "Hold the passengers, then catch up with the lift",
      &tempo::timing(),
    )?;
  }
  if matches!(edition, Edition::Mix | Edition::Color) {
    let sound = mix::build(dir, &root)?;
    session.save(
      "mix",
      "Make room in the score for the lift passing overhead",
      &sound,
    )?;
  }
  if edition == Edition::Color {
    let grades = color::build(dir, &root)?;
    session.save(
      "color",
      "Cool the shaded valley and carry the sunrise across the cut",
      &grades,
    )?;
  }
  session.render(dir, root, if composed { 3000 } else { 6950 })
}

struct Session {
  history: History,
  work: WorkingCopy,
  status: Status,
}

impl Session {
  fn open(dir: &Path) -> Result<Self> {
    let history = History::create_as(dir.join("first-light.review"), Actor::Agent)?;
    let work = history.checkout(history.head(&id("main"))?, dir.join("take.changes"))?;
    let status = work.status()?;
    Ok(Self {
      history,
      work,
      status,
    })
  }

  fn save(&mut self, label: &str, message: &str, edits: &[Edit]) -> Result<Snapshot> {
    let change = self.work.apply(self.status.token, Actor::Agent, edits)?;
    let saved = self.work.publish(
      change.status.token,
      &self.history,
      &id("main"),
      Actor::Agent,
      message,
    )?;
    self.history.checkpoint(&id(label), saved.status.base)?;
    self.status = saved.status.clone();
    Ok(saved)
  }

  fn render(self, dir: &Path, root: MediaRoot, poster_ms: u64) -> Result<()> {
    let revision = self.status.base;
    let film = id("film");
    let project = self.history.revision(revision)?;
    let poster = Engine::new(root)?.pixels(&project, &film, Time::millis(poster_ms))?;
    save_png(&poster, &dir.join("poster.png"))?;
    let exporter = review_agent::Session {
      project: Some(dir.join("first-light.review")),
      media_root: Some(dir.to_owned()),
      output: Some(dir.join("first-light.mp4")),
      ..Default::default()
    };
    exporter.export_movie(
      &film,
      Origin::Revision { revision },
      MovieOptions {
        full: true,
        ..Default::default()
      },
    )?;
    Ok(())
  }
}

/// Film an editable miniature from several angles.
pub fn create_spatial(dir: &Path) -> Result<()> {
  fs::create_dir(dir).context("choose a new directory under an existing parent")?;
  stage::build(dir)
}

/// Reserve a new directory exclusively. Never replace an existing project.
pub fn create(dir: &Path) -> Result<()> {
  fs::create_dir(dir).context("choose a new directory under an existing parent")?;
  build(dir, Edition::Crossing)
}

/// The same project with an additional published composition and its own poster.
pub fn create_composition(dir: &Path) -> Result<()> {
  fs::create_dir(dir).context("choose a new directory under an existing parent")?;
  build(dir, Edition::Composition)
}

/// Two articulated skiers share one movement and two independent cameras.
pub fn create_motion(dir: &Path) -> Result<()> {
  fs::create_dir(dir).context("choose a new directory under an existing parent")?;
  build(dir, Edition::Motion)
}

/// A finished sequence with independently timed camera and subject movement.
pub fn create_tempo(dir: &Path) -> Result<()> {
  fs::create_dir(dir).context("choose a new directory under an existing parent")?;
  build(dir, Edition::Tempo)
}

/// Duck the score as a cable car passes the tower.
pub fn create_mix(dir: &Path) -> Result<()> {
  fs::create_dir(dir).context("choose a new directory under an existing parent")?;
  build(dir, Edition::Mix)
}

/// Match the valley and the close-up, then finish the entire sequence.
pub fn create_color(dir: &Path) -> Result<()> {
  fs::create_dir(dir).context("choose a new directory under an existing parent")?;
  build(dir, Edition::Color)
}
