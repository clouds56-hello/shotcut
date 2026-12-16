use super::*;
use std::{fs, os::unix::fs::symlink};
use tempfile::tempdir;

#[test]
fn corners_and_constraint_are_in_source_pixels() {
  let camera = Camera {
    zoom: 2.,
    roll_deg: 90.,
    ..Camera::default()
  };
  let tl = camera.corners(16. / 9.)[0];
  assert!((tl[0] - (0.5 - 9. / 64.)).abs() < 1e-9);
  assert!((tl[1] - (0.5 + 4. / 9.)).abs() < 1e-9);
  camera.validate().unwrap();
  let off_screen = Camera {
    center_y: 0.75,
    ..camera
  };
  assert!(off_screen.validate().is_err());
  off_screen.constrained(16. / 9.).validate().unwrap();
  let rotating = Camera {
    roll_deg: 19.,
    ..Camera::default()
  };
  assert!(rotating.validate().is_err());
  assert!(rotating.constrained(16. / 9.).zoom > 1.5);
  for roll in -180..=180 {
    Camera {
      center_x: 0.2,
      center_y: 0.8,
      zoom: 1.2,
      roll_deg: roll as f64,
    }
    .constrained(16. / 9.)
    .validate()
    .unwrap();
  }
}

#[test]
fn reject_ambiguous_or_unbounded_controls() {
  assert_eq!(
    serde_json::from_str::<Layer>("{}").unwrap(),
    Layer::default()
  );
  assert!(serde_json::from_str::<Grade>(r#"{"color":{"luminance":0}}"#).is_err());
  assert!(
    Color {
      temperature: f64::NAN,
      ..Color::default()
    }
    .validate()
    .is_err()
  );
  assert!(
    Camera {
      zoom: 8.01,
      ..Camera::default()
    }
    .validate()
    .is_err()
  );
  assert!(
    Filters {
      grain: 1.01,
      ..Filters::default()
    }
    .validate()
    .is_err()
  );
  let empty = Layer::default();
  assert!(single(&empty, &[]).validate().is_err());
  assert!(size(u32::MAX, u32::MAX).is_err());
}

const INVERT: &str = "TITLE \"Negative\"\nLUT_3D_SIZE 2\n# red fastest\n1 1 1\n0 1 1\n1 0 1\n0 0 1\n1 1 0\n0 1 0\n1 0 0\n0 0 0\n";

#[test]
fn only_well_formed_local_3d_tables() {
  let dir = tempdir().unwrap();
  let path = dir.path().join("test.cube");
  fs::write(
    &path,
    format!("DOMAIN_MIN -1 0 0\nDOMAIN_MAX 1 1 1\n{INVERT}"),
  )
  .unwrap();
  let cube = lut::Cube::load(dir.path(), "test.cube").unwrap();
  assert!(cube.current(&path));
  assert_eq!(cube.min, [-1., 0., 0.]);
  assert_eq!(cube.rgba.len(), 8);
  symlink(&path, dir.path().join("linked.cube")).unwrap();
  for name in [
    "linked.cube",
    "../test.cube",
    "a/test.cube",
    "bad\\name.cube",
    "x.jpg",
    ".cube",
  ] {
    assert!(lut_path(dir.path(), name).is_err());
  }
  for invalid in [
    "LUT_1D_SIZE 2".to_string(),
    "LUT_3D_SIZE 999".into(),
    format!("{INVERT}0 0 0\n"),
    INVERT.replace("0 0 1", "NaN 0 1"),
    format!("DOMAIN_MIN 2 2 2\n{INVERT}"),
  ] {
    fs::write(&path, invalid).unwrap();
    assert!(!cube.current(&path));
    assert!(lut::Cube::load(dir.path(), "test.cube").is_err());
  }
}

const W: u32 = 320;
const H: u32 = 180;

fn input<'a>(layer: &'a Layer, bgra: &'a [u8]) -> Input<'a> {
  Input {
    width: W,
    height: H,
    bgra,
    layer,
  }
}

fn single<'a>(layer: &'a Layer, bgra: &'a [u8]) -> Scene<'a> {
  static DEFAULT: std::sync::LazyLock<Grade> = std::sync::LazyLock::new(Grade::default);
  Scene {
    width: W,
    height: H,
    time_ms: 0,
    first: input(layer, bgra),
    second: None,
    transition: TransitionKind::Cut,
    progress: 0.,
    global: &DEFAULT,
    framing: false,
    guide: None,
  }
}

fn solid(bgra: [u8; 4]) -> Vec<u8> {
  bgra.repeat((W * H) as usize)
}

fn pixel(frame: &[u8], x: u32, y: u32) -> [u8; 4] {
  let i = ((y * W + x) * 4) as usize;
  frame[i..i + 4].try_into().unwrap()
}

fn near(actual: [u8; 4], expected: [u8; 4]) {
  assert!(
    actual.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 2),
    "{actual:?} != {expected:?}"
  );
}

#[test]
#[ignore = "requires a Metal device"]
fn metal_framing_matches_rotated_sampling_and_marks_the_subject() {
  let mut gpu = Compositor::new(Path::new(".")).unwrap();
  let mut ramp = Vec::new();
  for y in 0..H {
    for x in 0..W {
      ramp.extend_from_slice(&[y as u8, (x / 2) as u8, 140, 255]);
    }
  }
  let identity = Layer::default();
  let ungraded = gpu.render(single(&identity, &ramp)).unwrap();
  assert!(ungraded == ramp);
  let boxed = gpu
    .render(Scene {
      height: W,
      ..single(&identity, &ramp)
    })
    .unwrap();
  assert_eq!(pixel(&boxed, 50, 50), [0, 0, 0, 255]);
  near(pixel(&boxed, 120, 120), [50, 60, 140, 255]);
  let mut global = Grade::default();
  global.color.shadows = 1.;
  let lifted = gpu
    .render(Scene {
      height: W,
      global: &global,
      second: Some(input(&identity, &ramp)),
      transition: TransitionKind::Dissolve,
      progress: 0.4,
      ..single(&identity, &ramp)
    })
    .unwrap();
  assert_eq!(pixel(&lifted, 50, 50), [0, 0, 0, 255]);
  assert!(pixel(&lifted, 120, 120)[0] > 50);

  let layer = Layer {
    camera: Camera {
      center_x: 0.58,
      center_y: 0.49,
      zoom: 2.2,
      roll_deg: 24.,
    },
    ..Layer::default()
  };
  let program = gpu.render(single(&layer, &ramp)).unwrap();
  let overlay = gpu
    .render(Scene {
      framing: true,
      guide: Some(Guide {
        x: 0.58,
        top_y: 0.39,
        bottom_y: 0.59,
      }),
      ..single(&layer, &ramp)
    })
    .unwrap();
  let [tl, tr, _, bl] = layer.camera.corners(16. / 9.);
  for (x, y) in [(0, 0), (155, 70), (319, 179), (90, 179)] {
    let source = |i: usize| {
      tl[i]
        + (tr[i] - tl[i]) * (x as f64 + 0.5) / W as f64
        + (bl[i] - tl[i]) * (y as f64 + 0.5) / H as f64
    };
    let sx = (source(0) * W as f64) as u32;
    let sy = (source(1) * H as f64) as u32;
    near(pixel(&program, x, y), pixel(&ramp, sx, sy));
    if y == 179 || y == 0 {
      let [b, g, r, _] = pixel(&overlay, sx, sy);
      assert!(
        b > 135 && g > 180 && r < 105,
        "Missing rotated border {sx}, {sy}"
      );
    }
  }
  assert!(pixel(&overlay, 10, 10)[2] < 50);
  let [b, g, r, _] = pixel(&overlay, 185, 88);
  assert!(r > 240 && g > 165 && b < 50);
}

#[test]
#[ignore = "requires a Metal device"]
fn metal_table_mix_color_spatial_and_temporal_filters() {
  let dir = tempdir().unwrap();
  let mut gpu = Compositor::new(dir.path()).unwrap();
  let gray = solid([160, 160, 160, 255]);
  let src = solid([25, 95, 210, 255]);
  let mut layer = Layer::default();
  layer.grade.filters.lut = Some("test.cube".into());
  assert!(gpu.render(single(&layer, &src)).is_err());
  fs::write(dir.path().join("test.cube"), INVERT).unwrap();
  let table = gpu.render(single(&layer, &src)).unwrap();
  near(pixel(&table, 10, 10), [230, 160, 45, 255]);
  layer.grade.filters.lut_strength = 0.5;
  let half = gpu.render(single(&layer, &src)).unwrap();
  near(pixel(&half, 10, 10), [128, 128, 128, 255]);
  layer.grade.filters = Filters::default();
  layer.grade.color.exposure = 1.;
  let bright = gpu.render(single(&layer, &gray)).unwrap();
  assert!(pixel(&bright, 1, 1)[0] > 210);

  layer.grade.color = Color::default();
  layer.grade.filters.vignette = 1.;
  let vignette = gpu.render(single(&layer, &gray)).unwrap();
  assert!(pixel(&vignette, 10, 10)[0] < 90);
  assert_eq!(pixel(&vignette, W / 2, H / 2)[0], 160);
  layer.grade.filters.vignette = 0.;
  layer.grade.filters.glow = 1.;
  let glow = gpu.render(single(&layer, &gray)).unwrap();
  assert!(pixel(&glow, W / 2, H / 2)[0] > 165);
  layer.grade.filters.glow = 0.;
  layer.grade.filters.sharpen = 1.;
  let mut dot = gray.clone();
  dot[0..4].copy_from_slice(&[80, 80, 80, 255]);
  let sharp = gpu.render(single(&layer, &dot)).unwrap();
  assert!(pixel(&sharp, 0, 0)[0] < 60);
  layer.grade.filters.sharpen = 0.;
  layer.grade.filters.grain = 1.;
  let grain = gpu.render(single(&layer, &gray)).unwrap();
  let repeat = gpu.render(single(&layer, &gray)).unwrap();
  let next = gpu
    .render(Scene {
      time_ms: 80,
      ..single(&layer, &gray)
    })
    .unwrap();
  assert!(grain == repeat && grain != next && grain != gray);
}

#[test]
#[ignore = "requires a Metal device"]
fn metal_all_transitions_and_global_look() {
  use TransitionKind::*;
  let mut gpu = Compositor::new(Path::new(".")).unwrap();
  let a = solid([255, 0, 0, 255]);
  let b = solid([0, 0, 255, 255]);
  let layer = Layer::default();
  let scene = |transition, progress| Scene {
    second: Some(input(&layer, &b)),
    transition,
    progress,
    ..single(&layer, &a)
  };
  for kind in [Cut, Dissolve, Fade, Whip, Blur] {
    assert!(gpu.render(scene(kind, 0.)).unwrap() == a);
    assert!(gpu.render(scene(kind, 1.)).unwrap() == b);
    let midpoint = gpu.render(scene(kind, 0.5)).unwrap();
    match kind {
      Cut => assert!(midpoint == b),
      Dissolve | Blur => near(pixel(&midpoint, 100, 100), [128, 0, 128, 255]),
      Fade => near(pixel(&midpoint, 100, 100), [0, 0, 0, 255]),
      Whip => {
        near(pixel(&midpoint, 50, 50), [255, 0, 0, 255]);
        near(pixel(&midpoint, 260, 50), [0, 0, 255, 255]);
      }
    }
  }
  let mut global = Grade::default();
  global.color.saturation = -1.;
  let out = gpu
    .render(Scene {
      global: &global,
      ..scene(Dissolve, 0.5)
    })
    .unwrap();
  near(pixel(&out, 100, 100), [36, 36, 36, 255]);
}

#[test]
#[ignore = "requires a Metal device"]
fn video_fades_keep_black_opaque_and_respect_the_look_and_transition_order() {
  let mut gpu = Compositor::new(Path::new(".")).unwrap();
  let a = solid([200, 0, 0, 255]);
  let b = solid([0, 0, 200, 255]);
  let layer = |opacity| Layer {
    opacity,
    ..Default::default()
  };
  for invalid in [f64::NAN, -1., 1.1] {
    assert!(gpu.render(single(&layer(invalid), &a)).is_err());
  }
  let plain = layer(1.);
  let dim = layer(0.25);
  let black = layer(0.);
  let mut look = Grade::default();
  look.color.shadows = 1.;
  look.filters.grain = 0.5;
  let cross = gpu
    .render(Scene {
      second: Some(input(&plain, &b)),
      transition: TransitionKind::Dissolve,
      progress: 0.5,
      ..single(&dim, &a)
    })
    .unwrap();
  near(pixel(&cross, 100, 100), [25, 0, 100, 255]);
  let mid = gpu
    .render(Scene {
      global: &look,
      ..single(&dim, &a)
    })
    .unwrap();
  let full = gpu
    .render(Scene {
      global: &look,
      ..single(&plain, &a)
    })
    .unwrap();
  let [blue, green, red, _] = pixel(&full, 90, 85);
  near(pixel(&mid, 90, 85), [blue / 4, green / 4, red / 4, 255]);
  for second in [None, Some(input(&black, &b))] {
    let result = gpu
      .render(Scene {
        second,
        global: &look,
        transition: TransitionKind::Dissolve,
        progress: 0.5,
        ..single(&black, &a)
      })
      .unwrap();
    assert_eq!(result, solid([0, 0, 0, 255]));
  }
}
