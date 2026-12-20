use anyhow::{Result, ensure};
use review_core::{Content, Edit, Id, Projection, Time};
use review_media::{Engine, MediaRoot};
use review_store::{History, WorkingCopy};

mod support;

fn id(k: &str) -> Id {
  k.parse().unwrap()
}

#[test]
fn crossing_stays_on_the_cable_through_all_three_takes() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().join("blue-hour");
  review_demo::create_spatial(&dir)?;
  let history = History::open(dir.join("first-light.review"))?;
  let current = WorkingCopy::open(dir.join("take.changes"))?.state()?;
  let checkpoints = history.info()?.checkpoints;
  let p = history.revision(checkpoints[&id("winter")])?;
  let initial = history.revision(checkpoints[&id("assembly")])?;
  assert_eq!(current.project, p);
  let film = id("film");
  assert_eq!(p.duration(&film)?, Some(Time::seconds(9)));
  assert_eq!(initial.sound_regions(&film)?, p.sound_regions(&film)?);
  let step = p.sequence(&film)?.frame_duration;
  let mut clearance = 1_f64;
  let mut last = None;
  for n in 0..216 {
    let expected = step.times(n)?;
    let frame = p.frame(&film, expected)?;
    let pic = &frame.picture;
    let Content::Scene {
      at,
      layers,
      lighting: Some(lights),
      ..
    } = &pic.content
    else {
      panic!("the miniature was flattened")
    };
    assert_eq!(*at, expected);
    assert_eq!(lights.lights.len(), 4);
    let part = |key: &str| layers.iter().find(|l| l.layer == id(key)).unwrap();
    let cable = part("haul-rope").transform;
    let car = part("lift");
    let t = car.transform;
    if let Some(x) = last {
      let increment: f64 = t.x - x;
      ensure!(
        (increment - 944. / 216.).abs() < 1e-6,
        "jump of {increment} in frame {n}"
      );
    }
    last = Some(t.x);
    let Content::Scene {
      layers: parts,
      lighting: Some(local),
      ..
    } = &car.content
    else {
      panic!("no cabin")
    };
    ensure!(local.use_parent);
    for side in ["port-wheel", "starboard-wheel"] {
      let wheel = parts
        .iter()
        .find(|p| p.layer == id(side))
        .unwrap()
        .transform;
      let top = t.y + wheel.y - wheel.depth / 2.;
      ensure!((top - cable.y).abs() < 1e-8 && t.z + wheel.z == cable.z);
    }
    let bounds = car.inspection_box();
    for x in [0., 1.] {
      for y in [0., 1.] {
        for z in [0., 1.] {
          let point = bounds.point3([x, y, z]);
          let [u, v] = pic
            .camera
            .project(point, pic.content.size(), pic.size)
            .unwrap();
          clearance = clearance.min(u).min(v).min(1. - u).min(1. - v);
        }
      }
    }
    if (72..144).contains(&n) {
      let target = pic.target.unwrap();
      let [u, v] = pic
        .camera
        .project(target, pic.content.size(), pic.size)
        .unwrap();
      ensure!((u - 0.46).abs() < 1e-6 && (v - 0.54).abs() < 1e-6);
      let Projection::Perspective { distance } = pic.camera.projection else {
        unreachable!()
      };
      let expected = distance - pic.camera.local(target)[2];
      let focus = pic.camera.lens.unwrap().focus_distance;
      ensure!((focus - expected).abs() < 1e-6, "lost focus at {n}");
    } else {
      assert!(pic.camera.lens.is_none() && pic.target.is_none());
    }
  }
  println!("minimum cable car clearance {:.2}%", clearance * 100.);
  ensure!(clearance > 0.025, "cabin clipped or too close to the frame");
  let mut engine = Engine::new(MediaRoot::new(&dir)?)?;
  let altered = p.edit(&[Edit::SetText {
    id: id("letters"),
    text: "SOUTH  01".into(),
  }])?;
  let at = Time::millis(6250);
  let cold = engine.pixels(&p, &film, at)?;
  let before = engine.pixels(&p, &film, at)?;
  // The first Metal pipeline invocation can round a few channels one
  // level differently. Require an exact match across subsequent edits.
  let mut rounded = 0;
  for (a, b) in cold.rgba.iter().zip(&before.rgba) {
    ensure!(a.abs_diff(*b) <= 1);
    rounded += usize::from(a != b);
  }
  ensure!(rounded < 32, "{rounded} cold-start channel differences");
  let changed = engine.pixels(&altered, &film, at)?;
  let mut ink = 0;
  for (index, (a, b)) in before
    .rgba
    .as_chunks::<4>()
    .0
    .iter()
    .zip(changed.rgba.as_chunks::<4>().0.iter())
    .enumerate()
  {
    if a != b {
      let (x, y) = (index % 1280, index / 1280);
      ensure!(x < 500 && y > 415, "unrelated change at {x},{y}");
      ink += 1;
    }
  }
  ensure!(ink > 1000, "expected new lettering on the sign");
  ensure!(engine.pixels(&p, &film, at)?.rgba == before.rgba);
  support::verify_movie(
    &dir,
    &mut engine,
    &p,
    &[
      0, 16, 42, 68, 71, 72, 73, 93, 108, 132, 143, 144, 145, 160, 197, 215,
    ],
  )
}
