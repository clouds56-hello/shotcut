use anyhow::{Result, ensure};
use review_core::{Content, Edit, Id, LinkKind, Time};
use review_media::{Engine, MediaRoot};
use review_store::{History, WorkingCopy};
mod support;

fn id(s: &str) -> Id {
  s.parse().unwrap()
}

#[test]
fn both_riders_keep_their_footing_across_the_camera_change_and_final_export() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().join("ski");
  review_demo::create_motion(&dir)?;
  let history = History::open(dir.join("first-light.review"))?;
  let current = WorkingCopy::open(dir.join("take.changes"))?.state()?;
  let checkpoints = history.info()?.checkpoints;
  let p = history.revision(checkpoints[&id("follow")])?;
  let initial = history.revision(checkpoints[&id("assembly")])?;
  assert_eq!(current.project, p);
  let film = id("film");
  assert_eq!(p.duration(&film)?, Some(Time::seconds(9)));
  assert_eq!(initial.sound_regions(&film)?, p.sound_regions(&film)?);
  assert_eq!(p.occurrences(&id("carve"))?.len(), 4);
  let step = p.sequence(&film)?.frame_duration;
  let scene = id("downhill");
  let mut min_headroom = 1f64;
  for n in 60..216 {
    let sequence_at = step.times(n)?;
    let frame = p.frame(&film, sequence_at)?;
    let pic = &frame.picture;
    let Content::Scene { at, links, .. } = &pic.content else {
      panic!("missing skiers")
    };
    assert_eq!(*at, sequence_at.minus(Time::millis(2500))?);
    if let Some(t) = frame.transition {
      assert_eq!(pic.content, t.picture.content);
      assert!(t.picture.target.is_none());
    }
    let pose = p.scene_pose(&scene, *at)?;
    for link in links {
      ensure!(
        link.kind != LinkKind::Unreachable,
        "frame {n} misses {link:?}"
      );
    }
    for (rider, intercept) in [("lead", 192.), ("echo", 109.)] {
      let get = |part: &str| pose.get(&id(&format!("{rider}-{part}"))).unwrap().world;
      let skis = get("skis");
      ensure!((skis.y - 0.16 * skis.x - intercept).abs() < 1e-6);
      for coord in [[0., 0.], [1., 0.], [1., 1.], [0., 1.]] {
        let point = get("helmet").point(coord);
        let [x, y] = pic
          .camera
          .project(point, pic.content.size(), pic.size)
          .unwrap();
        min_headroom = min_headroom.min(y);
        ensure!(
          (0.01..0.99).contains(&x) && (0.01..0.99).contains(&y),
          "frame {n} clips {rider} helmet at {x},{y}"
        );
      }
      if rider == "lead" {
        for x in [0., 1.] {
          let [u, v] = pic
            .camera
            .project(skis.point([x, 0.6]), pic.content.size(), pic.size)
            .unwrap();
          ensure!(
            (0.015..0.985).contains(&u) && (0.015..0.985).contains(&v),
            "frame {n} clips a ski at {u},{v}"
          );
        }
      }
    }
    if let Some(target) = pic.target {
      let [u, v] = pic
        .camera
        .project(target, pic.content.size(), pic.size)
        .unwrap();
      ensure!((u - 0.49).abs() < 1e-6 && (v - 0.525).abs() < 1e-6);
    }
  }
  ensure!(
    min_headroom >= 0.04,
    "only {:.1}% clear above a helmet",
    min_headroom * 100.
  );
  println!("minimum headroom {:.1}%", 100. * min_headroom);
  let changed = p.edit(&[Edit::SetTracking {
    id: id("detail"),
    tracking: None,
  }])?;
  let mut engine = Engine::new(MediaRoot::new(&dir)?)?;
  for n in [83, 139, 188, 210, 83] {
    let at = step.times(n)?;
    let tracked = engine.pixels(&p, &film, at)?;
    let alternate = engine.pixels(&changed, &film, at)?;
    assert_eq!(tracked.rgba == alternate.rgba, n < 138);
    assert!(engine.pixels(&p, &film, at)?.rgba == tracked.rgba);
  }
  support::verify_movie(
    &dir,
    &mut engine,
    &p,
    &[
      0, 59, 60, 72, 104, 137, 138, 139, 142, 147, 148, 165, 191, 214, 215,
    ],
  )
}
