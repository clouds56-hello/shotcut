//! Decode finished pictures as a plain movie so none of the shot,
//! tracking or lens operations under test can run a second time.
use super::*;

fn decode(engine: &mut Engine, video: &mut Video, at: Time) -> Result<review_render::Pixels> {
  let picture = Picture {
    shot: id("movie"),
    size: SIZE,
    at,
    target: None,
    post: vec![],
    camera: Camera::default(),
    content: Content::Media {
      input: Sample {
        media: id("decoded"),
        clip: None,
        at,
      },
      size: SIZE,
    },
  };
  let out = engine
    .renderer
    .render(&picture, SIZE, &mut |gpu, _| video.frame(gpu, at))?;
  engine.renderer.capture(&out)
}

fn single(layer: Vec<Layer>, take: Shot, assets: Vec<(&str, Object)>) -> Result<Project> {
  let mut edits = assets
    .into_iter()
    .map(|(name, object)| Edit::Create {
      id: id(name),
      name: name.to_owned(),
      object,
    })
    .collect::<Vec<_>>();
  let stage = Stage {
    size: SIZE,
    duration: take.duration,
    layers: layer,
    rig: Default::default(),
  };
  let scene = Scene3D {
    stage,
    lighting: Lighting {
      use_parent: false,
      ambient: [1.; 3],
      lights: vec![],
    },
  };
  let sequence = Sequence {
    size: SIZE,
    frame_duration: Time::millis(40),
    shots: vec![Placement {
      id: id("placement"),
      shot: id("take"),
      transition: None,
    }],
    audio: vec![],
    post: vec![],
  };
  for (name, object) in [
    ("stage", Object::Scene3D(scene)),
    ("take", Object::from(take)),
    ("film", Object::Sequence(sequence)),
  ] {
    edits.push(Edit::Create {
      id: id(name),
      name: name.to_owned(),
      object,
    });
  }
  Ok(Project::default().edit(&edits)?)
}

#[test]
fn the_same_detail_stays_in_place_through_a_deformed_surface_export() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let root = MediaRoot::new(dir.path())?;
  let uv = [0.75, 0.7];
  let registration = [129, 82];
  let image = image::RgbaImage::from_fn(SIZE.width, SIZE.height, |x, y| {
    let d = (f64::from(x) + 0.5 - 240.).hypot(f64::from(y) + 0.5 - 126.);
    if d < 9. {
      image::Rgba([245, 44, 12, 255])
    } else {
      image::Rgba([18, 24, 146, 255])
    }
  });
  image.save(dir.path().join("art.png"))?;
  let art = Object::Media(Media {
    folder: None,
    identity: None,
    path: "art.png".into(),
    media: MediaKind::Image { size: SIZE },
  });
  let duration = Time::seconds(1);
  let point = Anchor {
    layer: id("badge"),
    space: AnchorSpace::Surface,
    uv,
    depth: 0.5,
  };
  let badge = Layer {
    id: id("badge"),
    source: id("panel"),
    offset: Time::ZERO,
    span: Span {
      start: Time::ZERO,
      duration,
    },
    time_map: TimeMap::default(),
    transform: Transform {
      width: 320.,
      height: 180.,
      rotation: 8.,
      yaw: -24.,
      pitch: 16.,
      ..Default::default()
    },
    material: Some(Material {
      texture: Some(id("art")),
      ..Default::default()
    }),
    opacity: 1.,
    visible: true,
    mesh: Some(Mesh {
      amount: 0.,
      columns: 2,
      rows: 2,
      offsets: vec![[0., 0.], [0., 0.], [0., 0.], [0.45, -0.25]].into(),
    }),
    motion: Some(Motion::Inline {
      animation: Animation {
        duration,
        channels: vec![Channel {
          property: Property::Deformation,
          target: None,
          keys: vec![
            Key {
              at: Time::ZERO,
              value: 0.,
              easing: Easing::Smooth,
            },
            Key {
              at: duration,
              value: 1.,
              easing: Easing::Linear,
            },
          ],
        }],
      },
    }),
  };
  let take = Shot {
    size: SIZE,
    duration,
    source: id("stage"),
    offset: Time::ZERO,
    post: vec![],
    motion: None,
    time_map: TimeMap::default(),
    camera: Camera {
      projection: Projection::Perspective { distance: 480. },
      lens: Some(Lens {
        aperture: 12.,
        focus_distance: 420.,
      }),
      ..Default::default()
    },
    tracking: Some(Tracking {
      target: point.clone(),
      screen: [129.5 / 320., 82.5 / 180.],
    }),
    focus_target: Some(point),
  };
  let film = single(
    vec![badge],
    take,
    vec![
      ("art", art),
      ("panel", Object::Geometry(Geometry::Panel.into())),
    ],
  )?;
  let sequence = id("film");
  let movie = dir.path().join("tracked.mp4");
  let result = export(root.clone(), &film, &sequence, &movie, true)?;
  assert_eq!(result.frames, 25);
  let mut engine = Engine::new(root)?;
  let mut video = Video::open(&movie)?;
  for ms in [0, 240, 520, 960, 40] {
    let at = Time::millis(ms);
    let expected = engine.pixels(&film, &sequence, at)?;
    let result = decode(&mut engine, &mut video, at)?;
    for picture in [expected, result] {
      let center = picture.pixel(registration[0], registration[1]);
      let edge = picture.pixel(registration[0] - 26, registration[1]);
      assert!(center[0] > 210 && center[2] < 45, "at {ms}: {center:?}");
      assert!(edge[0] < 50 && edge[2] > 110, "at {ms}: {edge:?}");
    }
  }
  Ok(())
}
