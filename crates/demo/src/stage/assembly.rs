use super::*;

const SNOW: u32 = 0xf2f7ff;
const WOOD: u32 = 0x8e4330;
const BEAM: u32 = 0x552d31;
const FRAME: u32 = 0x20334b;
const AMBER: u32 = 0xffcd73;
const LIGHT: u32 = 0xffe7aa;
const COPPER: u32 = 0xd99449;
const PAINT: u32 = 0xf13f32;

fn shape(positions: Vec<[f32; 3]>, triangles: Vec<[u32; 3]>) -> Object {
  Object::Geometry(
    Geometry::Indexed {
      vertices: positions
        .into_iter()
        .map(|position| Vertex {
          position,
          normal: None,
          uv: [position[0] + 0.5, position[1] + 0.5],
        })
        .collect(),
      triangles: triangles.into(),
    }
    .into(),
  )
}

pub(super) fn templates() -> Vec<Edit> {
  const SIDES: u32 = 10;
  let mut v = vec![[0., -0.5, 0.], [0., 0.5, 0.]];
  let mut tris = vec![];
  for i in 0..SIDES {
    let (x, z) = (i as f32 * std::f32::consts::TAU / SIDES as f32).sin_cos();
    v.push([x * 0.5, 0.5, z * 0.5]);
    let (a, b) = (2 + i, 2 + (i + 1) % SIDES);
    tris.extend([[0, b, a], [1, a, b]]);
  }
  let roof = shape(
    vec![
      [-0.5, 0.5, 0.5],
      [0., -0.5, 0.5],
      [0.5, 0.5, 0.5],
      [-0.5, 0.5, -0.5],
      [0., -0.5, -0.5],
      [0.5, 0.5, -0.5],
    ],
    vec![
      [0, 1, 2],
      [3, 5, 4],
      [0, 3, 1],
      [1, 3, 4],
      [1, 4, 2],
      [2, 4, 5],
      [0, 2, 3],
      [2, 5, 3],
    ],
  );
  vec![
    object("block", "Timber", Object::Geometry(Geometry::Box.into())),
    object(
      "drum",
      "Cylinder",
      Object::Geometry(Geometry::Cylinder.into()),
    ),
    object("round", "Sphere", Object::Geometry(Geometry::Sphere.into())),
    object(
      "face",
      "Sign face",
      Object::Geometry(Geometry::Panel.into()),
    ),
    object("pine", "Fir boughs", shape(v, tris)),
    object("gable", "Gable end", roof),
    object("fir", "Snow fir", fir()),
    object("house", "Summit lodge", lodge()),
    object("car", "Cable car", car()),
    object("pylon", "Lift tower", tower()),
    object("board", "Trail sign", board()),
  ]
}

fn fir() -> Object {
  let mut p = Parts::default();
  p.solid("trunk", "drum", [0., 80., 0.], [19., 63., 19.], BEAM);
  for (i, y, w, h) in [
    (1, 20., 125., 118.),
    (2, -20., 98., 112.),
    (3, -62., 73., 98.),
  ] {
    p.solid(
      &format!("green-{i}"),
      "pine",
      [0., y, 0.],
      [w, h, w],
      0x165250,
    );
    p.solid(
      &format!("snow-{i}"),
      "pine",
      [0., y - 10., 0.],
      [w * 0.91, h * 0.96, w * 0.91],
      SNOW,
    );
  }
  p.instance([130, 240])
}

fn lodge() -> Object {
  let mut p = Parts::default();
  p.block("foundation", [0., 117., 0.], [260., 30., 185.], 0x686782);
  p.block("timber", [0., 42., 0.], [254., 152., 180.], WOOD);
  p.solid(
    "gable",
    "gable",
    [0., -77., 0.],
    [254., 88., 180.],
    0x9d4a32,
  );
  for (side, sign) in [("east", 1.), ("west", -1.)] {
    for (name, y, h, d, color) in [
      ("eave", -73., 14., 222., BEAM),
      ("roof", -84., 12., 217., 0x234c5d),
      ("snow", -95., 14., 216., SNOW),
    ] {
      p.block(
        &format!("{side}-{name}"),
        [sign * 73., y, 0.],
        [188., h, d],
        color,
      )
      .transform
      .rotation = sign * 34.;
    }
    for (i, x) in [37., 117.].into_iter().enumerate() {
      p.block(
        &format!("{side}-beam-{i}"),
        [sign * x, 39., 91.],
        [10., 152., 11.],
        BEAM,
      );
    }
    p.block(
      &format!("{side}-awning"),
      [sign * 73., 46., 104.],
      [79., 8., 31.],
      SNOW,
    );
    p.block(
      &format!("{side}-sill"),
      [sign * 73., 49., 104.],
      [82., 9., 33.],
      BEAM,
    );
    for (row, y) in [(0, 3.), (1, 81.)] {
      let k = format!("{side}-window-{row}");
      let x = sign * 74.;
      p.block(&k, [x, y, 94.], [66., 50., 8.], BEAM);
      p.glow(
        &format!("{k}-glass"),
        [x, y, 99.],
        [55., 39., 5.],
        if row == 0 { LIGHT } else { AMBER },
      );
      p.block(&format!("{k}-mullion"), [x, y, 102.], [4., 42., 5.], BEAM);
      p.block(&format!("{k}-rail"), [x, y - 6., 102.], [57., 4., 5.], BEAM);
    }
    for (i, z) in [-39., 35.].into_iter().enumerate() {
      p.block(
        &format!("{side}-bay-{i}"),
        [129. * sign, 40., z],
        [8., 80., 45.],
        FRAME,
      );
      p.glow(
        &format!("{side}-panes-{i}"),
        [134. * sign, 40., z],
        [5., 66., 35.],
        AMBER,
      );
      p.block(
        &format!("{side}-bar-{i}"),
        [137. * sign, 35., z],
        [5., 4., 40.],
        BEAM,
      );
    }
  }
  p.block("chimney", [65., -116., -35.], [35., 110., 41.], WOOD);
  p.block("stack", [65., -168., -35.], [44., 9., 48.], FRAME);
  p.block("cap", [65., -175., -35.], [42., 7., 46.], SNOW);
  p.block("crossbeam", [0., -33., 91.], [265., 12., 14.], BEAM);
  p.block("porch", [0., 25., 109.], [84., 10., 60.], SNOW);
  p.block("door", [0., 78., 97.], [55., 94., 14.], 0x10464f);
  p.glow("porch-light", [0., 62., 105.], [28., 37., 6.], LIGHT);
  p.block("step", [0., 125., 112.], [81., 12., 44.], BEAM);
  p.block("threshold", [0., 117., 111.], [72., 7., 30.], SNOW);
  let dial = p.solid("clock", "drum", [0., -68., 95.], [43., 10., 43.], AMBER);
  dial.transform.pitch = 90.;
  dial.material.as_mut().unwrap().unlit = true;
  p.block("hours", [-5., -70., 102.], [13., 3., 2.], FRAME)
    .transform
    .rotation = 15.;
  p.block("minutes", [0., -74., 102.], [3., 14., 2.], FRAME);
  p.instance([340, 360])
}

fn car() -> Object {
  let mut p = Parts::default();
  p.block("underframe", [0., 88., 0.], [119., 10., 68.], FRAME);
  p.block("sill", [0., 76., 0.], [144., 19., 82.], PAINT);
  p.block("stripe", [0., 64., 0.], [145., 6., 84.], AMBER);
  p.block("shell", [0., 34., 0.], [146., 54., 82.], PAINT);
  p.block("eaves", [0., 5., 0.], [154., 10., 90.], FRAME);
  p.block("snow", [0., -2., 0.], [152., 7., 88.], SNOW);
  p.block("hanger", [0., -44., 0.], [10., 84., 12.], FRAME);
  p.block("clamp", [0., -86., 0.], [52., 8., 11.], FRAME);
  for (side, sign) in [("port", -1.), ("starboard", 1.)] {
    for (i, x) in [-46., 0., 46.].into_iter().enumerate() {
      let k = format!("{side}-glass-{i}");
      p.block(
        &format!("{k}-frame"),
        [x, 35., sign * 41.],
        [42., 45., 4.],
        FRAME,
      );
      p.glow(
        &k,
        [x, 35., sign * 43.],
        [36., 38., 2.],
        if i == 1 { LIGHT } else { AMBER },
      );
      p.block(
        &format!("{k}-transom"),
        [x, 25., sign * 45.],
        [37., 3., 2.],
        FRAME,
      );
    }
    p.block(
      &format!("{side}-end"),
      [sign * 73., 35., 0.],
      [6., 44., 70.],
      FRAME,
    );
    p.glow(
      &format!("{side}-pane"),
      [sign * 76., 35., 0.],
      [2., 37., 64.],
      LIGHT,
    );
    p.block(
      &format!("{side}-bar"),
      [sign * 77., 35., 0.],
      [3., 39., 4.],
      FRAME,
    );
    p.glow(
      &format!("{side}-lamp"),
      [sign * 73., 75., 0.],
      [5., 10., 19.],
      LIGHT,
    );
    p.solid(
      &format!("{side}-wheel"),
      "drum",
      [sign * 19., -96., 0.],
      [18., 14., 18.],
      FRAME,
    )
    .transform
    .pitch = 90.;
    p.solid(
      &format!("{side}-hub"),
      "drum",
      [sign * 19., -96., 0.],
      [8., 16., 8.],
      COPPER,
    )
    .transform
    .pitch = 90.;
  }
  p.instance([200, 210])
}

fn tower() -> Object {
  let mut p = Parts::default();
  p.block("foot", [0., 141., -80.], [54., 48., 56.], 0x686782);
  p.block("cap", [0., 120., -80.], [62., 15., 60.], SNOW);
  p.block("upright", [0., -23., -80.], [23., 282., 23.], FRAME);
  p.block("belt", [0., 76., -80.], [26., 58., 26.], PAINT);
  p.block("brace", [0., -159., -38.], [24., 14., 111.], FRAME);
  p.block("crossbar", [0., -162., 0.], [82., 6., 12.], COPPER);
  for (i, x) in [-30., 0., 30.].into_iter().enumerate() {
    p.solid(
      &format!("roller-{i}"),
      "drum",
      [x, -152., 0.],
      [14., 9., 14.],
      FRAME,
    )
    .transform
    .pitch = 90.;
  }
  p.instance([100, 340])
}

fn board() -> Object {
  let mut p = Parts::default();
  p.block("post", [0., 13., 0.], [12., 104., 11.], BEAM);
  p.block("backing", [0., -29., 0.], [170., 52., 12.], COPPER);
  p.block("plaque", [0., -29., 7.], [164., 46., 4.], 0x0a4c55);
  p.block("snow", [0., -56., 0.], [174., 10., 19.], SNOW);
  let ink = p.put("ink", "face", [0., -29., 10.], [154., 39., 1.]);
  ink.material = Some(Material {
    unlit: true,
    texture: Some(id("letters")),
    ..Default::default()
  });
  p.instance([180, 130])
}

// Keep contact geometry and the motion path in the same units. The
// hanger wheels sit just below the line, the tower rollers above it.
pub(super) const CABLE_Y: f64 = -196.;
pub(super) const LINE_Z: f64 = 192.;
pub(super) const HALF_RUN: f64 = 472.;
pub(super) const SUSPENSION: f64 = 105.;
const GROUND: f64 = 118.;

pub(super) fn station() -> Object {
  let mut p = Parts::default();
  // An inward-facing skydome covers the expanded gate and never hides
  // the set from the external observer, even when orbiting behind it.
  let sky = p.put("sky", "round", [0., -220., 0.], [7900., 6200., 7900.]);
  sky.transform.yaw = 180.;
  sky.material = Some(Material {
    unlit: true,
    faces: Faces::Back,
    texture: Some(id("dusk")),
    ..Default::default()
  });
  for (k, w, y, h, c) in [
    ("footing", 876., 197., 25., FRAME),
    ("plinth", 902., 166., 50., BEAM),
    ("trim", 909., 155., 9., COPPER),
    ("cap", 918., 147., 12., 0x727c9e),
    ("snow", 920., 131., 26., SNOW),
  ] {
    p.solid(k, "drum", [0., y, 0.], [w, h, w], c);
  }

  for (i, x, z, k) in [
    (1, -327., -116., 0.98),
    (2, -200., -230., 1.48),
    (3, -54., -264., 0.94),
    (4, 107., -266., 1.27),
    (5, 258., -188., 1.58),
    (6, 340., -47., 0.92),
    (7, -203., 20., 0.76),
    (8, -261., -68., 1.16),
    (9, 255., 65., 0.73),
    (10, -226., 282., 0.55),
    (11, 225., 267., 0.48),
  ] {
    p.solid(
      &format!("hollow-{i}"),
      "drum",
      [x, GROUND - 0.2, z],
      [106. * k, 1.1, 99. * k],
      0xafc6ea,
    );
    p.put(
      &format!("fir-{i}"),
      "fir",
      [x, GROUND - 110. * k, z],
      [130. * k, 240. * k, k],
    );
  }
  p.put("lodge", "house", [62., -13., -64.], [340., 360., 1.]);
  for (i, x, z, w, h) in [
    (1, -150., -82., 181., 66.),
    (2, 140., 80., 107., 44.),
    (3, -265., 212., 120., 50.),
    (4, 308., 210., 118., 50.),
    (5, 35., -274., 240., 153.),
  ] {
    p.solid(
      &format!("bank-{i}"),
      "round",
      [x, GROUND + 10., z],
      [w, h, w * 0.72],
      SNOW,
    );
  }
  for i in 0..5 {
    p.block(
      &format!("path-{i}"),
      [63. - i as f64 * 5., GROUND - 0.7, 92. + i as f64 * 36.],
      [63., 4., 27.],
      0x868199,
    )
    .transform
    .yaw = -9.;
  }
  p.put("sign", "board", [-101., 64., 264.], [150., 108., 0.84])
    .transform
    .yaw = -12.;
  let tower_y = CABLE_Y + 145.;
  for (k, x) in [("west", -365.), ("east", 365.)] {
    p.put(k, "pylon", [x, tower_y, LINE_Z], [100., 340., 1.]);
  }
  p.block(
    "haul-rope",
    [0., CABLE_Y, LINE_Z],
    [2. * HALF_RUN + 74., 3.6, 3.6],
    FRAME,
  );
  let car = p.put(
    "lift",
    "car",
    [-HALF_RUN, CABLE_Y + SUSPENSION, LINE_Z],
    [200., 210., 1.],
  );
  car.motion = local(
    9000,
    vec![curve(
      Property::X,
      Easing::Linear,
      &[(0, -HALF_RUN), (9000, HALF_RUN)],
    )],
  );
  p.scene(
    Size {
      width: 1152,
      height: 648,
    },
    Lighting::default(),
  )
}
