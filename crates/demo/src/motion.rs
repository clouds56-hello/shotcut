//! The two downhill passes use one movement on differently sized riders.
//! Boots and upper bodies provide independent targets for the knees. Each
//! pole has a grip pivot and tracks a point at the tail of its ski.
use super::*;
mod artwork;

const CENTER: [f64; 2] = [0.5; 2];
const SLOPE: f64 = 0.16;

fn turns(strength: f64) -> Object {
  let beats = [
    (0u64, 0.),
    (650, 0.9),
    (1550, 0.05),
    (2250, 0.8),
    (3110, 0.),
    (4030, 1.),
    (4850, 0.16),
    (5470, 0.86),
    (6375, 0.),
    (7200, 0.68),
  ];
  let role = |name: &str, p: Property, shift: u64, rest: f64, range: f64| {
    let values =
      beats.map(|(ms, level)| (ms.saturating_sub(shift), rest + strength * level * range));
    let mut channel = curve(p, Easing::Smooth, &values);
    channel.target = Some(id(name));
    channel
  };
  Object::Animation(Animation {
    duration: Time::millis(7200),
    channels: vec![
      role("stance", Property::Y, 0, 0., 12.),
      role("stance", Property::Rotation, 80, 0., 6.),
      role("grip", Property::X, 135, 0., -12.),
      role("grip", Property::Y, 20, 0., 12.),
      role("powder", Property::Opacity, 0, 0.38, 0.62),
      role("powder", Property::Width, 0, 0.72, 0.36),
    ],
  })
}

struct Rider<'a> {
  tag: &'a str,
  scale: f64,
  layers: Vec<Layer>,
  rig: Rig,
}

impl Rider<'_> {
  fn key(&self, part: &str) -> Id {
    id(&format!("{}-{part}", self.tag))
  }
  fn point(&self, part: &str, uv: [f64; 2]) -> Anchor {
    Anchor {
      space: Default::default(),
      depth: 0.5,
      layer: self.key(part),
      uv,
    }
  }
  fn part(&mut self, name: &str, source: &str, position: [f64; 2], size: [f64; 2], angle: f64) {
    let [x, y] = position.map(|n| self.scale * n);
    let [width, height] = size.map(|n| self.scale * n);
    self.layers.push(Layer {
      controls: None,
      name: None,
      blend: Default::default(),
      blend_space: Default::default(),
      time_map: Default::default(),
      material: None,
      id: self.key(name),
      transform: Transform {
        x,
        y,
        z: 0.,
        width,
        height,
        rotation: angle,
        ..Default::default()
      },
      ..plane(source, 0., width, 0.)
    });
  }
  fn pin(&mut self, part: &str, parent: &str, uv: [f64; 2], pivot: [f64; 2]) {
    self.rig.constraints.push(Constraint::Parent {
      layer: self.key(part),
      target: self.point(parent, uv),
      pivot,
    });
  }
  fn limb(
    &mut self,
    parts: [&str; 2],
    sources: [&str; 2],
    size: [[f64; 2]; 2],
    anchors: [Anchor; 2],
    bend: Bend,
  ) {
    for i in 0..2 {
      self.part(parts[i], sources[i], [0., 0.], size[i], 0.);
    }
    let [root, goal] = anchors;
    self.rig.constraints.push(Constraint::TwoBoneIk {
      upper: self.key(parts[0]),
      lower: self.key(parts[1]),
      root,
      goal,
      bend,
    });
  }
}

fn rider(space: &mut Stage, lead: bool) {
  let mut r = Rider {
    tag: if lead { "lead" } else { "echo" },
    scale: if lead { 1.15 } else { 0.83 },
    layers: Vec::new(),
    rig: Rig::default(),
  };
  let (start, end, base) = if lead {
    (-425., 535., 192.)
  } else {
    (-605., 265., 109.)
  };
  let line = |x| base + SLOPE * x;
  r.part(
    "skis",
    "boards",
    [0., 0.],
    [288., 30.],
    SLOPE.atan().to_degrees(),
  );
  r.layers[0].motion = local(
    TRIP,
    vec![
      curve(Property::X, Easing::Linear, &[(0, start), (TRIP, end)]),
      curve(
        Property::Y,
        Easing::Linear,
        &[(0, line(start)), (TRIP, line(end))],
      ),
    ],
  );
  r.part("far-pole", "pole", [0., 0.], [165., 9.], 0.);
  r.rig.constraints.extend([
    Constraint::Follow {
      layer: r.key("far-pole"),
      target: r.point("far-glove", CENTER),
      pivot: [0., 0.5],
    },
    Constraint::LookAt {
      layer: r.key("far-pole"),
      target: r.point("skis", [0.44, 0.5]),
      offset: 0.,
    },
  ]);
  r.limb(
    ["far-arm", "far-sleeve"],
    ["shadow-limb", "sleeve"],
    [[44., 23.], [42., 20.]],
    [r.point("coat", [0.74, 0.28]), r.point("far-glove", CENTER)],
    Bend::Clockwise,
  );
  r.part("far-glove", "glove", [87., -135.], [25., 25.], -18.);
  r.pin("far-glove", "skis", CENTER, CENTER);
  r.limb(
    ["far-thigh", "far-calf"],
    ["shadow-limb"; 2],
    [[55., 26.], [56., 22.]],
    [
      r.point("coat", [0.59, 0.91]),
      r.point("boots", [0.72, 0.38]),
    ],
    Bend::Counterclockwise,
  );
  r.part("far-knee", "knee", [0., 0.], [26., 26.], 0.);
  r.pin("far-knee", "far-thigh", [1., 0.5], CENTER);
  r.part("boots", "boots", [0., -14.], [79., 35.], 0.);
  r.pin("boots", "skis", CENTER, CENTER);
  r.part(
    "coat",
    if lead { "poppy" } else { "glacier" },
    [-19., -100.],
    [76., 102.],
    22.,
  );
  r.pin("coat", "skis", CENTER, [0.5, 0.92]);
  r.part("helmet", "helmet", [0., 0.], [67., 64.], -21.);
  r.pin("helmet", "coat", [0.58, 0.1], [0.4, 0.84]);
  r.limb(
    ["thigh", "calf"],
    ["thigh", "calf"],
    [[56., 34.], [55., 30.]],
    [r.point("coat", [0.42, 0.9]), r.point("boots", [0.26, 0.45])],
    Bend::Counterclockwise,
  );
  r.part("knee", "knee", [0., 0.], [29., 29.], 0.);
  r.pin("knee", "thigh", [1., 0.5], CENTER);
  r.part("pole", "pole", [0., 0.], [163., 11.], 0.);
  r.rig.constraints.extend([
    Constraint::Follow {
      layer: r.key("pole"),
      target: r.point("glove", CENTER),
      pivot: [0., 0.5],
    },
    Constraint::LookAt {
      layer: r.key("pole"),
      target: r.point("skis", [0.30, 0.5]),
      offset: 0.,
    },
  ]);
  r.limb(
    ["arm", "sleeve"],
    [if lead { "sun-arm" } else { "ice-arm" }, "sleeve"],
    [[44., 27.], [43., 23.]],
    [r.point("coat", [0.52, 0.26]), r.point("glove", CENTER)],
    Bend::Clockwise,
  );
  r.part("elbow", "elbow", [0., 0.], [22., 22.], 0.);
  r.pin("elbow", "arm", [1., 0.5], CENTER);
  r.part("glove", "glove", [69., -120.], [30., 30.], -16.);
  r.pin("glove", "skis", CENTER, CENTER);
  r.part("spray", "powder", [-53., 0.], [205., 69.], 0.);
  r.pin("spray", "skis", CENTER, [1., 0.92]);
  r.rig.bindings.push(Binding {
    id: r.key("turns"),
    span: Span {
      start: Time::ZERO,
      duration: Time::millis(TRIP),
    },
    offset: Time::millis(if lead { 0 } else { 550 }),
    mode: BindingMode::Relative,
    motion: Motion::Asset { id: id("carve") },
    targets: [("stance", "coat"), ("grip", "glove"), ("powder", "spray")]
      .map(|(role, part)| (id(role), r.key(part)))
      .into(),
  });
  space.layers.extend(r.layers);
  space.rig.constraints.extend(r.rig.constraints);
  space.rig.bindings.extend(r.rig.bindings);
}

pub(super) fn build(dir: &Path, root: &MediaRoot, batch: &mut Vec<Edit>) -> Result<()> {
  artwork::create(dir, root, batch)?;
  let mut layers = landscape();
  layers.last_mut().unwrap().transform.z = -30.;
  layers.push(plane("trail", 0., 2200., 0.));
  let mut scene = Stage {
    layers,
    size: SPACE,
    duration: Time::millis(TRIP),
    rig: Rig::default(),
  };
  rider(&mut scene, false);
  rider(&mut scene, true);
  let mut detail = shot("downhill", 3250, 3250, 1.55, None);
  if let Object::Shot(s) = &mut detail {
    s.camera.x = 210.;
    s.camera.y = 105.;
  }
  batch.extend([
    object("carve", "Shift weight", turns(0.55)),
    object("downhill", "Twin tracks", Object::Scene2D(scene)),
    object(
      "wide",
      "Across the slope",
      shot("downhill", 0, 3650, 1.03, None),
    ),
    object("detail", "Alongside", detail),
  ]);
  Ok(())
}

pub(super) fn join() -> Edit {
  Edit::SetTransition {
    id: id("film"),
    placement: id("pursuit"),
    transition: Some(Transition {
      from: id("valley"),
      duration: Time::millis(400),
      blend: Blend::Dissolve,
      easing: Easing::Smooth,
    }),
  }
}

pub(super) fn follow() -> Vec<Edit> {
  vec![
    Edit::Replace {
      id: id("carve"),
      object: turns(1.),
    },
    Edit::SetCamera {
      id: id("detail"),
      camera: Camera {
        zoom: 2.3,
        projection: Projection::Perspective { distance: 3600. },
        ..Default::default()
      },
    },
    Edit::SetTracking {
      id: id("detail"),
      tracking: Some(Tracking {
        target: Anchor {
          space: Default::default(),
          depth: 0.5,
          layer: id("lead-coat"),
          uv: [0.53, 0.74],
        },
        screen: [0.49, 0.525],
      }),
    },
    Edit::SetMotion {
      id: id("detail"),
      layer: None,
      motion: local(
        3250,
        vec![
          curve(
            Property::Zoom,
            Easing::Smooth,
            &[(0, 1.95), (1450, 2.36), (3250, 2.41)],
          ),
          curve(
            Property::Roll,
            Easing::Smooth,
            &[(0, 0.), (1950, 2.), (3250, 1.)],
          ),
        ],
      ),
    },
  ]
}
