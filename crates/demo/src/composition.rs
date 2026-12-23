//! A second cut of the same trip. Each window references its real inputs.
//! The same editable lettering appears in two different coordinate systems.
use super::*;

pub(super) fn lettering(
  key: &str,
  label: &str,
  text: &str,
  size: Size,
  em: f64,
  tracking: f64,
) -> Edit {
  object(
    key,
    label,
    Object::Title(Title {
      text: text.into(),
      size,
      font: "HelveticaNeue-Bold".into(),
      font_size: em,
      align: Alignment::Center,
      color: [1., 0.975, 0.91, 1.],
      line_height: 1.2,
      tracking,
    }),
  )
}

fn layer(key: &str, source: &str, start: u64, duration: u64, transform: Transform) -> Layer {
  Layer {
    controls: None,
    name: None,
    blend: Default::default(),
    blend_space: Default::default(),
    time_map: Default::default(),
    material: None,
    id: id(key),
    source: id(source),
    span: Span {
      start: Time::millis(start),
      duration: Time::millis(duration),
    },
    transform,
    ..plane(source, 0., transform.width, 0.)
  }
}

fn filmed(key: &str, label: &str, source: &str, start: u64) -> Edit {
  object(
    key,
    label,
    Object::Clip(Clip {
      source: id(source),
      span: Span {
        start: Time::millis(start),
        duration: Time::millis(2500),
      },
      description: "A filmed view in the four-way split.".into(),
      moments: Vec::new(),
      suggested_camera: None,
      image_quality: None,
    }),
  )
}

fn opening(edits: &mut Vec<Edit>) {
  let title = Size {
    width: 1050,
    height: 192,
  };
  let caption = Size {
    width: 660,
    height: 56,
  };
  edits.push(lettering(
    "heading",
    "Main title",
    "First Light",
    title,
    142.,
    0.,
  ));
  edits.push(lettering(
    "subtitle",
    "Location",
    "W E S T   R I D G E",
    caption,
    25.,
    4.,
  ));
  let mut name = layer(
    "letters",
    "heading",
    0,
    2500,
    Transform {
      y: -18.,
      ..Transform::full(title)
    },
  );
  name.motion = local(
    2500,
    vec![
      curve(Property::Y, Easing::Smooth, &[(0, 0.), (1900, -23.)]),
      curve(Property::Opacity, Easing::Smooth, &[(0, 0.35), (450, 1.)]),
    ],
  );
  let mut sub = layer(
    "location",
    "subtitle",
    375,
    2125,
    Transform {
      y: 91.,
      ..Transform::full(caption)
    },
  );
  sub.motion = local(
    2125,
    vec![curve(
      Property::Opacity,
      Easing::Smooth,
      &[(0, 0.), (500, 1.)],
    )],
  );
  edits.push(Edit::SetPost {
    id: id("opening"),
    post: vec![
      Effect::Blur { sigma: 9.0.into() },
      Effect::Exposure {
        stops: (-1.15).into(),
      },
      Effect::Overlay {
        layer: Box::new(name),
      },
      Effect::Overlay {
        layer: Box::new(sub),
      },
    ],
  });
}

fn windows(edits: &mut Vec<Edit>) {
  let mut vista = landscape();
  // The sign is behind the tree line. Its shift comes from the taking camera.
  let mut sign = layer(
    "sign",
    "heading",
    1000,
    2000,
    Transform {
      x: -32.,
      y: -15.,
      z: 48.,
      width: 1180.,
      height: 216.,
      rotation: -3.,
      ..Default::default()
    },
  );
  sign.motion = local(
    2000,
    vec![curve(
      Property::Opacity,
      Easing::Smooth,
      &[(0, 0.), (300, 1.)],
    )],
  );
  vista.push(sign);
  edits.push(object("vista", "Ridge sign", scene(vista)));
  let pan = local(
    2500,
    vec![
      curve(Property::X, Easing::Smooth, &[(0, 108.), (2500, -92.)]),
      curve(Property::Y, Easing::Linear, &[(0, 80.), (2500, 0.)]),
    ],
  );
  edits.push(object(
    "sign",
    "From the trail",
    shot("vista", 500, 2500, 1.18, pan),
  ));
  edits.push(Edit::SetPost {
    id: id("sign"),
    post: vec![
      Effect::Saturation { amount: 0.3.into() },
      Effect::Exposure {
        stops: (-0.55).into(),
      },
    ],
  });
  edits.push(filmed("wide-view", "Across the valley", "wide", 500));
  edits.push(filmed("near-view", "Close to the car", "detail", 250));
  edits.push(filmed("sign-view", "Above the trees", "sign", 0));
  let mut layers = vec![];
  for (name, source, x, y) in [
    ("nw", "ridge", -320., -180.),
    ("ne", "near-view", 320., -180.),
    ("sw", "wide-view", -320., 180.),
    ("se", "sign-view", 320., 180.),
  ] {
    layers.push(layer(
      name,
      source,
      0,
      2500,
      Transform {
        x,
        y,
        width: 634.,
        height: 354.,
        z: 0.,
        rotation: 0.,
        ..Default::default()
      },
    ));
  }
  edits.push(object(
    "windows",
    "Four views",
    Object::Scene2D(Stage {
      rig: Default::default(),
      size: OUTPUT,
      duration: Time::millis(2500),
      layers,
    }),
  ));
  edits.push(object(
    "split",
    "Valley in four",
    shot("windows", 0, 2500, 1., None),
  ));
}

fn badge(dir: &Path, root: &MediaRoot, edits: &mut Vec<Edit>) -> Result<Vec<Effect>> {
  let size = Size {
    width: 296,
    height: 52,
  };
  let mut plate = tiny_skia::Pixmap::new(size.width, size.height).context("create time plate")?;
  plate.fill(tiny_skia::Color::from_rgba8(13, 26, 48, 215));
  let mut stripe = tiny_skia::Paint::default();
  stripe.set_color_rgba8(253, 185, 114, 255);
  plate.fill_rect(
    tiny_skia::Rect::from_xywh(0., 0., 5., 52.).unwrap(),
    &stripe,
    tiny_skia::Transform::identity(),
    None,
  );
  plate.save_png(dir.join("plate.png"))?;
  edits.push(media(root, "plate", "Time plate", "plate.png")?);
  edits.push(lettering(
    "stamp",
    "Time and place",
    "06:42    /    WEST RIDGE",
    size,
    18.,
    1.6,
  ));
  edits.push(object(
    "caption-cue",
    "Fade the time in",
    Object::Animation(Animation {
      duration: Time::millis(4550),
      channels: vec![curve(
        Property::Opacity,
        Easing::Smooth,
        &[(0, 0.), (330, 1.), (4150, 1.), (4550, 0.)],
      )],
    }),
  ));
  Ok(
    ["plate", "stamp"]
      .into_iter()
      .map(|name| {
        let mut item = layer(
          name,
          name,
          3250,
          4550,
          Transform {
            x: -436.,
            y: 284.,
            ..Transform::full(size)
          },
        );
        item.motion = Some(Motion::Asset {
          id: id("caption-cue"),
        });
        Effect::Overlay {
          layer: Box::new(item),
        }
      })
      .collect(),
  )
}

pub(super) fn edits(dir: &Path, root: &MediaRoot, base: &Project) -> Result<Vec<Edit>> {
  let mut edits = vec![];
  opening(&mut edits);
  windows(&mut edits);
  let mut film = base.sequence(&id("film"))?.clone();
  film.post = badge(dir, root, &mut edits)?;
  film.shots.insert(
    1,
    Placement {
      id: id("panes"),
      shot: id("split"),
      transition: None,
    },
  );
  for (i, previous, ms, blend) in [
    (1, "dawn", 500, Blend::Dissolve),
    (
      2,
      "panes",
      1000,
      Blend::Wipe {
        direction: Direction::Right,
        feather: 0.045,
      },
    ),
    (3, "valley", 1000, Blend::Dissolve),
  ] {
    film.shots[i].transition = Some(Transition {
      from: id(previous),
      duration: Time::millis(ms),
      blend,
      easing: Easing::Smooth,
    });
  }
  edits.push(Edit::Replace {
    id: id("film"),
    object: Object::Sequence(film),
  });
  Ok(edits)
}

pub(super) fn change_focus(project: &Project) -> Result<Vec<Edit>> {
  let detail = id("detail");
  let mut movement = project
    .animation(
      project
        .shot(&detail)?
        .motion
        .as_ref()
        .context("missing passenger pan")?,
    )?
    .clone();
  // Let the dissolve finish before shifting attention from the snowy
  // ridgeline to the people passing in front of it.
  movement.channels.extend([
    curve(
      Property::FocusDistance,
      Easing::Smooth,
      &[(1100, 3700.), (1960, 3600.)],
    ),
    curve(
      Property::Aperture,
      Easing::Smooth,
      &[(0, 420.), (1050, 670.), (2460, 485.)],
    ),
  ]);
  Ok(vec![
    Edit::SetLens {
      id: id("wide"),
      lens: Some(Lens {
        aperture: 110.,
        focus_distance: 3600.,
      }),
      target: Some(Anchor {
        space: Default::default(),
        depth: 0.5,
        layer: id("cabin"),
        uv: [0.5, 0.5],
      }),
    },
    object(
      "focus-pull",
      "Ridge to gondola",
      Object::Animation(movement),
    ),
    Edit::SetLens {
      id: detail.clone(),
      lens: Some(Lens {
        aperture: 420.,
        focus_distance: 3700.,
      }),
      target: None,
    },
    Edit::SetMotion {
      id: detail,
      layer: None,
      motion: Some(Motion::Asset {
        id: id("focus-pull"),
      }),
    },
  ])
}
