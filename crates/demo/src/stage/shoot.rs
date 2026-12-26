use super::*;

fn view(start: u64, length: u64, distance: f64, moves: &[(Property, f64, f64)]) -> Shot {
  let keys = moves
    .iter()
    .map(|&(property, from, to)| curve(property, Easing::Smooth, &[(0, from), (length, to)]))
    .collect();
  Shot {
    time_map: Default::default(),
    source: id("station"),
    offset: Time::millis(start),
    duration: Time::millis(length),
    size: OUTPUT,
    camera: Camera {
      projection: Projection::Perspective { distance },
      ..Default::default()
    },
    tracking: None,
    focus_target: None,
    motion: local(length, keys),
    post: vec![],
  }
}

fn hanger() -> Anchor {
  Anchor {
    space: Default::default(),
    layer: id("lift"),
    uv: [0.5, 0.59],
    depth: 0.5,
  }
}

pub(super) fn edits() -> Vec<Edit> {
  let arrival = view(
    0,
    3000,
    1550.,
    &[
      (Property::Zoom, 0.79, 1.22),
      (Property::Yaw, -27., -10.),
      (Property::Pitch, 18., 10.),
      (Property::X, -47., -68.),
      (Property::Y, 55., -35.),
    ],
  );
  let mut passing = view(
    3000,
    3000,
    1250.,
    &[
      (Property::Zoom, 1.81, 1.93),
      (Property::Yaw, 23., -21.),
      (Property::Pitch, 6., 14.),
    ],
  );
  passing.tracking = Some(Tracking {
    target: hanger(),
    screen: [0.46, 0.54],
  });
  let departure = view(
    6000,
    3000,
    1550.,
    &[
      (Property::Zoom, 1.54, 0.78),
      (Property::Yaw, 9., 31.),
      (Property::Pitch, 8., 21.),
      (Property::X, 78., 42.),
      (Property::Y, -52., 59.),
    ],
  );
  vec![
    object("arrival", "The station", Object::from(arrival)),
    object("passing", "Over the trail", Object::from(passing)),
    object("departure", "Last lift", Object::from(departure)),
    object(
      "film",
      "Blue hour",
      cut(
        &[
          ("wide", "arrival"),
          ("follow", "passing"),
          ("pull-back", "departure"),
        ],
        vec![Sound {
          balance: 0.,
          low_cut_hz: 0,
          envelope: Default::default(),
          id: id("music"),
          source: id("bells"),
          offset: Time::ZERO,
          span: FULL,
          gain: 0.8,
        }],
      ),
    ),
  ]
}

pub(super) fn light() -> Vec<Edit> {
  let moon = Light {
    id: id("moon"),
    color: [0.54, 0.81, 1.],
    intensity: 0.58.into(),
    contribution: Default::default(),
    source: Emitter::Directional {
      toward: [-0.52, -1., 0.25],
    },
  };
  let sunset = Light {
    id: id("sunset"),
    color: [1., 0.42, 0.19],
    intensity: 0.66.into(),
    contribution: Default::default(),
    source: Emitter::Directional {
      toward: [1., -0.46, 0.33],
    },
  };
  let porch = Light {
    id: id("door"),
    color: [1., 0.42, 0.08],
    intensity: 2.0.into(),
    contribution: Default::default(),
    source: Emitter::Point {
      position: [62., 36., 84.],
      radius: 67.,
    },
  };
  let front = Light {
    id: id("lantern"),
    color: [1., 0.57, 0.24],
    intensity: 1.4.into(),
    contribution: Default::default(),
    source: Emitter::Point {
      position: [-85., -47., 333.],
      radius: 134.,
    },
  };
  vec![
    Edit::SetLighting {
      id: id("station"),
      lighting: Lighting {
        use_parent: false,
        ambient: [0.106, 0.151, 0.32],
        lights: vec![moon, sunset, porch, front],
      },
    },
    Edit::SetLens {
      id: id("passing"),
      lens: Some(Lens {
        aperture: 16.,
        focus_distance: 1100.,
      }),
      target: Some(hanger()),
    },
  ]
}
