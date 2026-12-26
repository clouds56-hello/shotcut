use super::*;

fn studio() -> Picture {
  let size = Size {
    width: 320,
    height: 180,
  };
  Picture {
    size,
    shot: id("take"),
    at: Time::ZERO,
    target: None,
    post: vec![],
    camera: Camera {
      projection: Projection::Perspective { distance: 400. },
      ..Default::default()
    },
    content: Content::Scene {
      lighting: Some(Lighting {
        use_parent: false,
        ambient: [1.; 3],
        lights: vec![],
      }),
      scene: id("room"),
      size,
      at: Time::ZERO,
      links: vec![],
      layers: vec![],
    },
  }
}

fn object(name: &str, geom: Geometry, t: Transform, albedo: [f32; 3]) -> Plane {
  Plane {
    blend: Default::default(),
    blend_space: Default::default(),
    layer: id(name),
    mesh: None,
    transform: t,
    opacity: 1.,
    content: Content::Geometry {
      asset: id(name),
      bounds: geom.bounds(),
      geometry: geom.into(),
      material: Material {
        albedo,
        ..Default::default()
      },
      texture: None,
    },
  }
}
fn layers(p: &mut Picture) -> &mut Vec<Plane> {
  let Content::Scene { layers, .. } = &mut p.content else {
    unreachable!()
  };
  layers
}
fn show(r: &mut Renderer, p: &Picture) -> Result<Pixels> {
  let output = r.render(p, p.size, &mut colors)?;
  r.capture(&output)
}

// Two drawings on the same local plane can have different centers.
// Mirroring their parent must not move the eye behind the face.
fn turned_panel(yaw: f64, pitch: f64, x: f64, z: f64, color: &str) -> Picture {
  let mut p = studio();
  let mut under = plane("red", 0., 0., 220.);
  under.transform.height = 120.;
  let mut over = plane(color, x, z, 92.);
  over.transform.height = 64.;
  let mut group = plane("person", 0., 0., 320.);
  group.transform.height = 180.;
  group.transform.yaw = yaw;
  group.transform.pitch = pitch;
  group.transform.rotation = 4.;
  group.content = Content::Scene {
    scene: id("actor"),
    lighting: None,
    size: p.size,
    at: Time::ZERO,
    links: vec![],
    layers: vec![under, over],
  };
  layers(&mut p).push(group);
  p
}

#[test]
fn preserve_paint_order_on_a_turned_nested_drawing() -> Result<()> {
  let mut r = Renderer::new()?;
  for (color, expected) in [("eye", [80, 160, 240, 255]), ("blue", [187, 0, 188, 255])] {
    for (yaw, pitch) in [(180., 0.), (-180., 0.), (0., 180.), (540., 0.), (0., 0.)] {
      for dx in [-15., 15.] {
        let mut p = turned_panel(yaw, pitch, dx, 0., color);
        for projection in [
          Projection::Perspective { distance: 400. },
          Projection::Orthographic,
        ] {
          p.camera.projection = projection;
          let im = show(&mut r, &p)?;
          near(im.pixel(160, 90), expected);
          near(im.pixel(163, 84), expected);
        }
      }
    }
  }
  Ok(())
}

#[test]
fn orbit_a_coplanar_cutout_without_changing_its_paint_order() -> Result<()> {
  let mut r = Renderer::new()?;
  for (yaw, pitch) in [(38., 0.), (-19., 7.), (-154., 9.)] {
    for x in [15., -15.] {
      let p = turned_panel(yaw, pitch, x, 0., "eye");
      let image = show(&mut r, &p)?;
      for y in 85..96 {
        for x in 154..167 {
          near(image.pixel(x, y), [80, 160, 240, 255]);
        }
      }
    }
  }
  Ok(())
}

#[test]
fn a_face_and_an_eye_inside_an_offset_group_share_one_paint_plane() -> Result<()> {
  let mut r = Renderer::new()?;
  for angle in [-180., 180., 38., -38.] {
    for offset in [-14., 14.] {
      let mut shot = turned_panel(angle, 0., offset, 0., "eye");
      let size = shot.size;
      let Content::Scene { layers, .. } = &mut layers(&mut shot)[0].content else {
        unreachable!()
      };
      let mut eye = layers.pop().unwrap();
      let mut group = plane("features", offset, 0., 320.);
      group.transform.height = 180.;
      eye.transform.x = 0.;
      group.content = Content::Scene {
        scene: id("features"),
        size,
        at: Time::ZERO,
        lighting: None,
        links: Vec::new(),
        layers: vec![eye],
      };
      layers.push(group);
      let image = show(&mut r, &shot)?;
      near(image.pixel(160, 90), [80, 160, 240, 255]);
    }
  }
  Ok(())
}

#[test]
fn an_actual_separation_survives_a_full_turn_of_the_parent() -> Result<()> {
  let mut r = Renderer::new()?;
  for (angle, z, show_eye) in [(0., 1., true), (180., 1., false), (180., -1., true)] {
    let p = turned_panel(angle, 0., 15., z, "eye");
    let im = show(&mut r, &p)?;
    near(
      im.pixel(160, 90),
      if show_eye {
        [80, 160, 240, 255]
      } else {
        [255, 0, 0, 255]
      },
    );
  }
  Ok(())
}

#[test]
fn opaque_intersections_depend_on_depth_and_survive_an_orbit() -> Result<()> {
  let mut r = Renderer::new()?;
  let mut p = studio();
  let wall = Transform {
    width: 240.,
    height: 112.,
    depth: 12.,
    yaw: 42.,
    ..Default::default()
  };
  layers(&mut p).extend([
    object("red", Geometry::Box, wall, [1., 0., 0.]),
    object(
      "blue",
      Geometry::Box,
      Transform { yaw: -42., ..wall },
      [0., 0., 1.],
    ),
  ]);
  for projection in [
    Projection::Perspective { distance: 400. },
    Projection::Orthographic,
  ] {
    p.camera.projection = projection;
    let original = show(&mut r, &p)?;
    near(original.pixel(115, 90), [255, 0, 0, 255]);
    near(original.pixel(205, 90), [0, 0, 255, 255]);
    near(original.pixel(10, 10), [0; 4]);
    layers(&mut p).reverse();
    let reversed = show(&mut r, &p)?;
    assert!(original.rgba == reversed.rgba);
    p.camera.yaw = 31.;
    p.camera.pitch = 17.;
    p.camera.roll = 33.;
    let oblique = show(&mut r, &p)?;
    assert!(oblique.rgba != original.rgba);
    for i in 0..2 {
      let pos = layers(&mut p)[i]
        .transform
        .point3([if i == 0 { 0.75 } else { 0.25 }, 0.5, 1.]);
      let [x, y] = p.camera.project(pos, p.size, p.size).unwrap();
      let actual = oblique.pixel((x * 320.) as u32, (y * 180.) as u32);
      assert_eq!(actual[3], 255);
    }
    p.camera = Camera::default();
  }
  Ok(())
}

fn panel() -> Picture {
  let mut p = studio();
  let mut face = plane("card", 0., 0., 280.);
  face.transform.yaw = 52.;
  face.transform.height = 156.;
  layers(&mut p).push(face);
  p
}

fn paint(r: &mut Renderer, p: &Picture, brush: impl Fn(u32, u32) -> [u8; 4]) -> Result<Pixels> {
  let size = Size {
    width: 256,
    height: 192,
  };
  let mut pixels = vec![];
  for y in 0..size.height {
    for x in 0..size.width {
      pixels.extend(brush(x, y));
    }
  }
  let out = r.render(p, p.size, &mut |gpu, _| gpu.upload(size, &pixels))?;
  r.capture(&out)
}

#[test]
fn a_tilted_texture_keeps_perspective_correct_uvs_and_clips_at_the_eye() -> Result<()> {
  let mut r = Renderer::new()?;
  let mut p = panel();
  let ramp = paint(&mut r, &p, |x, y| [x as u8, y as u8, 0, 255])?;
  let (sin, cos) = 52_f64.to_radians().sin_cos();
  for x in [61, 85, 120, 155, 174, 195, 220] {
    let film_x = x as f64 + 0.5 - 160.;
    let local_x = film_x * 400. / (400. * cos - film_x * sin);
    let axial = 400. + local_x * sin;
    for y in [35, 80, 95, 141] {
      let u = local_x / 280. + 0.5;
      let v = (y as f64 + 0.5 - 90.) * axial / 400. / 156. + 0.5;
      near(
        ramp.pixel(x, y),
        [
          (u * 256. - 0.5).round() as u8,
          (v * 192. - 0.5).round() as u8,
          0,
          255,
        ],
      );
    }
  }
  // The right edge rotates behind the eye. Clipping must not discard
  // the surviving face or flip UVs onto the opposite half of the gate.
  layers(&mut p)[0].transform.yaw = -60.;
  layers(&mut p)[0].transform.z = 370.;
  layers(&mut p)[0].transform.x = 55.;
  let clipped = paint(&mut r, &p, |_, _| [255, 128, 0, 255])?;
  near(clipped.pixel(13, 90), [0; 4]);
  near(clipped.pixel(310, 90), [255, 128, 0, 255]);
  layers(&mut p)[0].transform.z = 580.;
  let hidden = r.render(&p, p.size, &mut |_, _| {
    panic!("unreachable board requested media")
  })?;
  near(r.capture(&hidden)?.pixel(300, 90), [0; 4]);
  Ok(())
}

#[test]
fn a_focused_wire_keeps_its_coverage_between_pixel_centers() -> Result<()> {
  let mut r = Renderer::new()?;
  let mut p = studio();
  p.camera.lens = Some(Lens {
    aperture: 16.,
    focus_distance: 400.,
  });
  let bar = Transform {
    width: 0.25,
    height: 64.,
    ..Default::default()
  };
  layers(&mut p).push(object("wire", Geometry::Panel, bar, [0., 0., 1.]));
  for vertical in [true, false] {
    for step in 0..=16 {
      let t = &mut layers(&mut p)[0].transform;
      let d = f64::from(step) / 16.;
      if vertical {
        t.x = d;
      } else {
        t.x = 0.;
        t.y = d;
        t.rotation = 90.;
      }
      let output = r.render(&p, p.size, &mut colors)?;
      assert_eq!(output.passes, 32);
      let frame = r.capture(&output)?;
      let mut total = 0;
      for i in -1..=1 {
        let (x, y) = if vertical { (i, 0) } else { (0, i) };
        let alpha = frame.pixel((160 + x) as u32, (90 + y) as u32)[3];
        total += u32::from(alpha);
      }
      assert!(
        total.abs_diff(64) <= 2,
        "vertical {vertical}, offset {d}: {total}"
      );
    }
  }
  Ok(())
}

#[test]
fn thin_diagonals_keep_coverage_through_translucent_intersections() -> Result<()> {
  let mut r = Renderer::new()?;
  let mut p = studio();
  p.camera.lens = Some(Lens {
    aperture: 12.,
    focus_distance: 400.,
  });
  let bar = Transform {
    width: 0.25,
    height: 72.,
    ..Default::default()
  };
  let glass = Transform {
    width: 90.,
    yaw: -20.,
    ..bar
  };
  layers(&mut p).extend([
    object("wire", Geometry::Panel, bar, [0., 0., 1.]),
    object("glass", Geometry::Panel, glass, [1., 0., 0.]),
  ]);
  layers(&mut p)[0].opacity = 0.75;
  layers(&mut p)[1].opacity = 0.5;
  for angle in [-45., 45.] {
    for step in 0..16 {
      let t = &mut layers(&mut p)[0].transform;
      t.rotation = angle;
      t.x = f64::from(step) / 16.;
      let output = r.render(&p, p.size, &mut colors)?;
      assert_eq!(output.passes, 16 * 6);
      let frame = r.capture(&output)?;
      // A quarter-pixel bar crosses sqrt(2)/4 pixels on this row.
      // Subtract the constant glass coverage, allowing two sample hits
      // of variation as the bar moves across the sample lattice.
      let background = i32::from(frame.pixel(148, 90)[3]);
      let extra: i32 = (158..=162)
        .map(|x| i32::from(frame.pixel(x, 90)[3]) - background)
        .sum();
      assert!(background.abs_diff(128) <= 1);
      assert!(
        extra.abs_diff(34) <= 13,
        "{angle} degrees, step {step}: {extra}"
      );
    }
  }
  Ok(())
}

#[test]
fn a_single_surface_can_be_in_focus_at_either_end() -> Result<()> {
  let mut p = panel();
  let mut r = Renderer::new()?;
  let source = |_, y| if y >= 96 { [0, 0, 0, 255] } else { [255; 4] };
  let near_x = 94;
  let far_x = 208;
  let distance = |x: u32| {
    let (s, c) = 52_f64.to_radians().sin_cos();
    let k = x as f64 + 0.5 - 160.;
    400. + s * 400. * k / (400. * c - k * s)
  };
  let lens = |x| {
    Some(Lens {
      focus_distance: distance(x),
      aperture: 100.,
    })
  };
  p.camera.lens = lens(near_x);
  let near = paint(&mut r, &p, source)?;
  p.camera.lens = lens(far_x);
  let far = paint(&mut r, &p, source)?;
  let edge = |pixels: &Pixels, x| pixels.pixel(x, 89)[0].abs_diff(pixels.pixel(x, 90)[0]);
  for (pixels, sharp, soft) in [(&near, near_x, far_x), (&far, far_x, near_x)] {
    let sharp_edge = edge(pixels, sharp);
    let soft_edge = edge(pixels, soft);
    println!("focus on x={sharp}, edge contrasts {sharp_edge} and {soft_edge}");
    assert!(sharp_edge > 170 && soft_edge < 55);
    assert_eq!(pixels.pixel(soft, 89)[3], 255);
  }
  p.camera.lens = lens(near_x);
  let before = r.target_allocations();
  let repeated = paint(&mut r, &p, source)?;
  assert!(repeated.rgba == near.rgba);
  assert_eq!(before, r.target_allocations());
  Ok(())
}

#[test]
fn cutout_holes_reveal_opaque_surfaces_and_filter_in_premultiplied_light() -> Result<()> {
  let mut r = Renderer::new()?;
  let mut p = studio();
  let backing = Transform {
    width: 300.,
    height: 160.,
    ..Default::default()
  };
  let back = object("back", Geometry::Panel, backing, [0., 0., 1.]);
  let mut paper = plane("card", 0., 40., 190.);
  paper.transform.height = 120.;
  let front = object(
    "post",
    Geometry::Box,
    Transform {
      x: 52.,
      z: 80.,
      depth: 2.,
      width: 16.,
      height: 124.,
      ..Default::default()
    },
    [0., 1., 0.],
  );
  layers(&mut p).extend([front, paper, back]);
  let alpha = paint(&mut r, &p, |x, _| match x {
    0..=81 => [0, 255, 0, 0],
    82..=130 => [255, 0, 0, 128],
    _ => [255, 0, 0, 255],
  })?;
  near(alpha.pixel(85, 90), [0, 0, 255, 255]);
  near(alpha.pixel(144, 90), [188, 0, 187, 255]);
  near(alpha.pixel(183, 90), [255, 0, 0, 255]);
  near(alpha.pixel(225, 90), [0, 255, 0, 255]);
  for i in 70..155 {
    assert_eq!(alpha.pixel(i, 90)[1], 0);
  }
  Ok(())
}

#[test]
fn highlights_follow_each_view_and_respect_coverage_and_unlit_surfaces() -> Result<()> {
  let mut r = Renderer::new()?;
  let mut p = studio();
  let Content::Scene {
    lighting: Some(rig),
    ..
  } = &mut p.content
  else {
    unreachable!()
  };
  rig.ambient = [0.; 3];
  rig.lights.push(Light {
    id: id("key"),
    source: Emitter::Directional {
      toward: [0., 0., 1.],
    },
    color: [1., 1., 1.],
    intensity: 1.,
    contribution: Default::default(),
  });
  let mut panel = object(
    "panel",
    Geometry::Panel,
    Transform {
      width: 312.,
      height: 170.,
      ..Default::default()
    },
    [0.; 3],
  );
  let Content::Geometry { material, .. } = &mut panel.content else {
    unreachable!()
  };
  material.specular = Some(Specular {
    color: [1., 0.25, 0.],
    exponent: 512.,
  });
  layers(&mut p).push(panel);
  let perspective = show(&mut r, &p)?;
  near(perspective.pixel(160, 90), [255, 137, 0, 255]);
  assert!(perspective.pixel(300, 90)[0] < 8);
  p.camera.projection = Projection::Orthographic;
  let parallel = show(&mut r, &p)?;
  near(parallel.pixel(300, 90), [255, 137, 0, 255]);
  for (yaw, expected) in [(0., [255, 137, 0, 255]), (58., [0, 0, 0, 255])] {
    let (observed, _) = r.observe(
      &p,
      p.size,
      Observer {
        yaw,
        pitch: 0.,
        include_camera: false,
        ..Default::default()
      },
      &mut colors,
    )?;
    near(r.capture(&observed)?.pixel(160, 90), expected);
  }
  let target = &mut layers(&mut p)[0];
  target.opacity = 0.5;
  let Content::Geometry { texture, .. } = &mut target.content else {
    unreachable!()
  };
  *texture = Some(Box::new(image("blue")));
  let painted = show(&mut r, &p)?;
  near(painted.pixel(160, 90), [255, 137, 0, 64]);
  near(painted.pixel(1, 1), [0; 4]);
  let Content::Geometry { material, .. } = &mut layers(&mut p)[0].content else {
    unreachable!()
  };
  material.unlit = true;
  near(show(&mut r, &p)?.pixel(160, 90), [0, 0, 0, 64]);
  Ok(())
}

#[test]
fn diffuse_and_specular_lamps_can_be_switched_independently() -> Result<()> {
  let mut renderer = Renderer::new()?;
  let mut p = studio();
  p.camera.projection = Projection::Orthographic;
  let mut card = object(
    "card",
    Geometry::Panel,
    Transform {
      width: 180.,
      height: 100.,
      ..Default::default()
    },
    [0., 1., 0.],
  );
  let Content::Geometry { material, .. } = &mut card.content else {
    panic!()
  };
  material.specular = Some(Specular {
    color: [1., 0., 0.],
    exponent: 96.,
  });
  layers(&mut p).push(card);
  for (contribution, expected) in [
    (LightContribution::Both, [255, 255, 0, 255]),
    (LightContribution::Diffuse, [0, 255, 0, 255]),
    (LightContribution::Specular, [255, 0, 0, 255]),
  ] {
    let Content::Scene {
      lighting: Some(rig),
      ..
    } = &mut p.content
    else {
      panic!()
    };
    rig.ambient = [0.; 3];
    rig.lights = vec![Light {
      id: id("key"),
      source: Emitter::Directional {
        toward: [0., 0., 1.],
      },
      color: [1.; 3],
      intensity: 1.,
      contribution,
    }];
    near(show(&mut renderer, &p)?.pixel(160, 90), expected);
  }
  Ok(())
}

#[test]
fn indexed_normals_and_local_lights_react_to_scale_without_changing_an_unlit_instance() -> Result<()>
{
  let mut r = Renderer::new()?;
  let mut p = studio();
  let data = Geometry::Indexed {
    vertices: [
      [-0.5, -0.5, 0.5],
      [0.5, -0.5, -0.5],
      [-0.5, 0.5, 0.5],
      [0.5, 0.5, -0.5],
    ]
    .map(|position| Vertex {
      position,
      uv: [0.; 2],
      normal: Some([1., 0., 1.]),
    })
    .into(),
    triangles: [[0, 1, 2], [2, 1, 3]].into(),
  };
  let model = Transform {
    width: 200.,
    height: 100.,
    depth: 50.,
    ..Default::default()
  };
  let mut sign = object(
    "sign",
    Geometry::Panel,
    Transform {
      x: 130.,
      width: 44.,
      ..model
    },
    [0.25, 0.5, 1.],
  );
  if let Content::Geometry { material, .. } = &mut sign.content {
    material.unlit = true;
  }
  layers(&mut p).extend([object("stage", data, model, [1.; 3]), sign]);
  let illuminate = |p: &mut Picture, source: Emitter| {
    let Content::Scene { lighting, .. } = &mut p.content else {
      unreachable!()
    };
    *lighting = Some(Lighting {
      use_parent: false,
      ambient: [0.; 3],
      lights: vec![Light {
        id: id("key"),
        source,
        color: [1., 0.5, 0.25],
        intensity: 1.,
        contribution: Default::default(),
      }],
    });
  };
  illuminate(
    &mut p,
    Emitter::Directional {
      toward: [0., 0., 20.],
    },
  );
  let day = show(&mut r, &p)?;
  near(day.pixel(160, 90), [252, 185, 135, 255]);
  illuminate(
    &mut p,
    Emitter::Point {
      position: [0., 0., 100.],
      radius: 100.,
    },
  );
  let spot = show(&mut r, &p)?;
  near(spot.pixel(160, 90), [185, 135, 98, 255]);
  illuminate(
    &mut p,
    Emitter::Directional {
      toward: [0., 0., -20.],
    },
  );
  let night = show(&mut r, &p)?;
  near(night.pixel(160, 90), [0, 0, 0, 255]);
  for img in [day, spot, night] {
    near(img.pixel(291, 90), [137, 188, 255, 255]);
  }
  Ok(())
}

#[test]
fn a_back_facing_dome_surrounds_the_set_without_occluding_the_subject() -> Result<()> {
  let mut r = Renderer::new()?;
  let mut p = studio();
  let mut sky = object(
    "sky",
    Geometry::Sphere,
    Transform {
      width: 1800.,
      height: 1800.,
      depth: 1800.,
      ..Default::default()
    },
    [0., 0., 1.],
  );
  if let Content::Geometry { material, .. } = &mut sky.content {
    material.faces = Faces::Back;
  }
  layers(&mut p).extend([
    sky,
    object(
      "center",
      Geometry::Box,
      Transform {
        width: 60.,
        height: 65.,
        depth: 75.,
        ..Default::default()
      },
      [1., 0., 0.],
    ),
  ]);
  for (yaw, pitch) in [(0., 0.), (123., -51.), (180., 0.), (90., 90.), (-168., 54.)] {
    p.camera.yaw = yaw;
    p.camera.pitch = pitch;
    for projection in [
      Projection::Orthographic,
      Projection::Perspective { distance: 400. },
    ] {
      p.camera.projection = projection;
      let image = show(&mut r, &p)?;
      near(image.pixel(160, 90), [255, 0, 0, 255]);
      for (x, y) in [(0, 0), (319, 179), (0, 179), (319, 0)] {
        near(image.pixel(x, y), [0, 0, 255, 255]);
      }
    }
    let (observed, guides) = r.observe(
      &p,
      p.size,
      Observer {
        yaw,
        pitch,
        include_camera: false,
        ..Default::default()
      },
      &mut colors,
    )?;
    assert_eq!(guides.layers.len(), 2);
    assert!(guides.planes.is_empty());
    assert!(guides.layers[1].back.is_some());
    near(r.capture(&observed)?.pixel(160, 90), [255, 0, 0, 255]);
  }
  Ok(())
}

fn tracked_fabric(spatial: bool, uv: [f64; 2]) -> Result<Project> {
  let size = Size {
    width: 320,
    height: 180,
  };
  let duration = Time::seconds(2);
  let anchor = Anchor {
    layer: id("cloth"),
    uv,
    space: AnchorSpace::Surface,
    depth: 0.5,
  };
  let mut edits = vec![];
  let mut create = |name: &str, object| {
    edits.push(Edit::Create {
      id: id(name),
      name: name.into(),
      object,
    })
  };
  create(
    "fabric",
    Object::Media(Media {
      folder: None,
      path: "texture.png".into(),
      identity: None,
      media: MediaKind::Image {
        size: Size {
          width: 256,
          height: 192,
        },
      },
    }),
  );
  create("panel", Object::Geometry(Geometry::Panel.into()));
  let cloth = Layer {
    controls: None,
    name: None,
    blend: Default::default(),
    blend_space: Default::default(),
    time_map: Default::default(),
    material: spatial.then(|| Material {
      texture: Some(id("fabric")),
      ..Default::default()
    }),
    id: id("cloth"),
    source: id(if spatial { "panel" } else { "fabric" }),
    span: Span {
      start: Time::ZERO,
      duration,
    },
    offset: Time::ZERO,
    transform: Transform {
      width: 256.,
      height: 192.,
      z: 15.,
      rotation: 11.,
      pitch: if spatial { 15. } else { 0. },
      yaw: if spatial { -31. } else { 0. },
      ..Default::default()
    },
    opacity: 1.,
    visible: true,
    mesh: Some(Mesh {
      columns: 2,
      rows: 2,
      offsets: vec![[0.16, 0.03], [0., 0.], [-0.04, 0.], [0.41, -0.08]].into(),
      amount: 0.,
    }),
    motion: Some(Motion::Inline {
      animation: Animation {
        duration,
        channels: vec![Channel {
          target: None,
          property: Property::Deformation,
          keys: [(0, 0.), (2, 1.)]
            .map(|(s, value)| Key {
              at: Time::seconds(s),
              value,
              easing: Easing::Linear,
            })
            .into(),
        }],
      },
    }),
  };
  let stage = Stage {
    size,
    duration,
    layers: vec![cloth],
    rig: Default::default(),
  };
  let scene = if spatial {
    Object::Scene3D(Scene3D {
      stage,
      lighting: Lighting {
        use_parent: false,
        ambient: [0.02; 3],
        lights: vec![Light {
          id: id("key"),
          source: Emitter::Directional {
            toward: [0., 0., 1.],
          },
          color: [1.; 3],
          intensity: 1.0.into(),
          contribution: Default::default(),
        }],
      },
    })
  } else {
    Object::Scene2D(stage)
  };
  create("stage", scene);
  create(
    "take",
    Object::from(Shot {
      duration,
      source: id("stage"),
      size,
      offset: Time::ZERO,
      time_map: Default::default(),
      motion: None,
      post: vec![],
      camera: Camera {
        projection: Projection::Perspective { distance: 490. },
        roll: -13.,
        lens: Some(Lens {
          aperture: 0.3,
          focus_distance: 420.,
        }),
        ..Default::default()
      },
      tracking: Some(Tracking {
        target: anchor.clone(),
        screen: [187.5 / 320., 105.5 / 180.],
      }),
      focus_target: Some(anchor),
    }),
  );
  Ok(Project::default().edit(&edits)?)
}

#[test]
fn a_deforming_texel_stays_under_the_lens_on_flat_and_lit_tilted_layers() -> Result<()> {
  let mut renderer = Renderer::new()?;
  for spatial in [false, true] {
    for uv in [[0.18, 0.24], [0.68, 0.72]] {
      let project = tracked_fabric(spatial, uv)?;
      let mut first = None;
      let marker = |x: u32, y: u32| {
        let a = (f64::from(x) + 0.5) - uv[0] * 256.;
        let b = (f64::from(y) + 0.5) - uv[1] * 192.;
        if a.hypot(b) < 4. {
          [255, 0, 0, 255]
        } else {
          [0, 0, 255, 255]
        }
      };
      for ms in [0, 470, 1320, 1930, 0] {
        let pic = project.picture(&id("take"), Time::millis(ms))?;
        let world = pic.target.unwrap();
        let axial = pic.camera.local(world)[2];
        assert!((pic.camera.lens.unwrap().focus_distance - (490. - axial)).abs() < 1e-7);
        let image = paint(&mut renderer, &pic, marker)?;
        let dot = image.pixel(187, 105);
        assert!(
          dot[0] > 205 && dot[2] < 12 && dot[3] == 255,
          "{spatial} {uv:?} at {ms} -> {dot:?}"
        );
        assert!(image.pixel(199, 105)[2] > 190);
        if let Some(start) = first {
          if ms == 0 {
            assert_eq!(world, start);
          } else {
            assert_ne!(world, start);
          }
        } else {
          first = Some(world);
        }
        if spatial && ms == 1930 {
          let mut dim = pic.clone();
          let Content::Scene {
            lighting: Some(light),
            ..
          } = &mut dim.content
          else {
            panic!()
          };
          light.lights.clear();
          let dimmed = paint(&mut renderer, &dim, marker)?;
          assert!(dimmed.pixel(187, 105)[0] < 55);
          let distance = dim.camera.lens.unwrap().focus_distance;
          let start = project
            .picture(&id("take"), Time::ZERO)?
            .camera
            .lens
            .unwrap()
            .focus_distance;
          assert!((distance - start).abs() > 0.5);
        }
      }
    }
  }
  Ok(())
}

#[test]
fn the_observer_projects_the_grid_with_the_picture_and_aim_point() -> Result<()> {
  let mut r = Renderer::new()?;
  let size = Size {
    width: 960,
    height: 640,
  };
  let uv = [0.68, 0.72];
  for spatial in [false, true] {
    let film = tracked_fabric(spatial, uv)?;
    let mut p = film.picture(&id("take"), Time::millis(1370))?;
    for (yaw, pitch) in [(0., 0.), (28., -34.), (-21., 35.)] {
      let pose = Observer {
        yaw,
        pitch,
        zoom: 1.2,
        focus: Some(layers(&mut p)[0].inspection_box()),
        include_camera: false,
        ..Default::default()
      };
      let (image, guide) = r.observe(&p, size, pose, &mut colors)?;
      let layer = &guide.layers[0];
      let mesh = layer.grid_lines().unwrap();
      assert_eq!(mesh.boundary.len(), 4);
      assert!(mesh.interior.is_empty());
      let at = layer.surface_point(uv).unwrap();
      assert!(layer.surface_point([1., 1.1]).is_none());
      for (projected, world) in at.into_iter().zip(guide.target.unwrap()) {
        assert!((projected - world).abs() < 1e-5, "{projected} vs {world}");
      }
      // Read enough distance in from a visible corner to avoid partial
      // coverage. Colors are supplied by the same 8×4 texture in both cases.
      let pixel = r.capture(&image)?;
      let alpha = |[u, v]: [f32; 2]| pixel.pixel((u * 960.) as u32, (v * 640.) as u32)[3];
      for q in [[0.05, 0.05], [0.95, 0.05], [0.05, 0.95], [0.95, 0.95], uv] {
        let [x, y] = layer.surface_point(q).unwrap();
        assert!(
          (0.0..1.).contains(&x) && (0.0..1.).contains(&y),
          "{q:?} -> {x} {y}"
        );
        assert!(alpha([x, y]) > 248, "{spatial} {yaw} {q:?} -> {x} {y}");
      }
    }
    // A fine grid can contain local bends between displayed inner
    // lines. The outside vertices must all remain on the outline.
    let mut offsets = vec![[0., 0.]; 64 * 64];
    offsets[1] = [0., 0.25];
    layers(&mut p)[0].mesh = Some(Mesh {
      amount: 1.,
      columns: 64,
      rows: 64,
      offsets: offsets.into(),
    });
    let (_, guide) = r.observe(&p, size, Observer::default(), &mut colors)?;
    let layer = &guide.layers[0];
    let mesh = layer.grid_lines().unwrap();
    assert_eq!(mesh.boundary.len(), 4 * 63);
    assert!(mesh.interior.len() <= 2 * 12 * 63);
    assert_eq!(
      mesh.boundary[0].1,
      layer.surface_point([1. / 63., 0.]).unwrap()
    );
    assert_eq!(mesh.boundary[0].1, mesh.boundary[1].0);
  }
  Ok(())
}

fn crossing_panes() -> Picture {
  let mut p = studio();
  let wall = Transform {
    width: 240.,
    height: 112.,
    yaw: 42.,
    ..Default::default()
  };
  layers(&mut p).extend([
    object("red", Geometry::Panel, wall, [1., 0., 0.]),
    object(
      "blue",
      Geometry::Panel,
      Transform { yaw: -42., ..wall },
      [0., 0., 1.],
    ),
  ]);
  for pane in layers(&mut p) {
    pane.opacity = 0.5;
  }
  p
}

#[test]
fn crossing_translucent_panes_agree_per_pixel_for_each_camera_and_order() -> Result<()> {
  let mut r = Renderer::new()?;
  let mut p = crossing_panes();
  for projection in [
    Projection::Perspective { distance: 400. },
    Projection::Orthographic,
  ] {
    p.camera.projection = projection;
    let both = show(&mut r, &p)?;
    // 50% foreground over 50% background gives 3/4 coverage. The
    // two contributions are 2/3 and 1/3 in straight linear color.
    near(both.pixel(115, 90), [213, 0, 156, 191]);
    near(both.pixel(205, 90), [156, 0, 213, 191]);
    near(both.pixel(1, 1), [0; 4]);
    layers(&mut p).reverse();
    let reversed = show(&mut r, &p)?;
    for y in 72..108 {
      for x in 116..205 {
        near(reversed.pixel(x, y), both.pixel(x, y).try_into().unwrap());
      }
    }
    p.camera.yaw = 9.;
    p.camera.roll = 13.;
    let angled = show(&mut r, &p)?;
    layers(&mut p).reverse();
    let r2 = show(&mut r, &p)?;
    near(angled.pixel(123, 90), [213, 0, 156, 191]);
    near(angled.pixel(197, 90), [156, 0, 213, 191]);
    for x in 120..200 {
      near(angled.pixel(x, 90), r2.pixel(x, 90).try_into().unwrap());
    }
    p.camera.yaw = 0.;
    p.camera.roll = 0.;
    let wall = object(
      "middle",
      Geometry::Panel,
      Transform {
        width: 270.,
        height: 145.,
        ..Default::default()
      },
      [0., 1., 0.],
    );
    layers(&mut p).push(wall);
    let middle = show(&mut r, &p)?;
    near(middle.pixel(115, 90), [188, 188, 0, 255]);
    near(middle.pixel(205, 90), [0, 188, 188, 255]);
    layers(&mut p)[2].transform.z = 98.;
    let front = show(&mut r, &p)?;
    near(front.pixel(115, 90), [0, 255, 0, 255]);
    near(front.pixel(205, 90), [0, 255, 0, 255]);
    layers(&mut p).pop();
    let again = show(&mut r, &p)?;
    assert!(again.rgba == both.rgba);
  }
  Ok(())
}

#[test]
fn preserve_holes_coincident_fragments_and_a_translucent_tail() -> Result<()> {
  let mut r = Renderer::new()?;
  let mut p = crossing_panes();
  let mut sheet = plane("paper", 0., 0., 290.);
  sheet.transform.height = 130.;
  layers(&mut p).push(sheet);
  let mixed = paint(&mut r, &p, |x, _| match x {
    0..=99 => [0, 255, 0, 0],
    100..=150 => [0, 255, 0, 128],
    _ => [0, 255, 0, 255],
  })?;
  near(mixed.pixel(114, 90), [213, 0, 156, 191]);
  near(mixed.pixel(205, 90), [0, 188, 188, 255]);
  // 1/2 red, 1/4 green and 1/8 blue. All three contribute.
  near(mixed.pixel(149, 90), [199, 146, 106, 223]);
  near(mixed.pixel(171, 90), [106, 146, 199, 223]);
  layers(&mut p).pop();
  layers(&mut p)[1].transform.yaw = 42.;
  let flat = show(&mut r, &p)?;
  near(flat.pixel(115, 90), [156, 0, 213, 191]);
  layers(&mut p).reverse();
  near(show(&mut r, &p)?.pixel(115, 90), [213, 0, 156, 191]);
  // Many equal-depth surfaces overlap. Preserve the sorted tail too.
  let mut pane = layers(&mut p)[1].clone();
  pane.opacity = 0.125;
  layers(&mut p).clear();
  for i in 0..12 {
    let mut next = pane.clone();
    next.layer = id(&format!("sheet{i}"));
    layers(&mut p).push(next);
  }
  let dense = show(&mut r, &p)?;
  let alpha = (255. * (1. - 0.875_f64.powi(12))).round() as u8;
  near(dense.pixel(115, 90), [255, 0, 0, alpha]);
  near(dense.pixel(185, 90), [255, 0, 0, alpha]);
  layers(&mut p).truncate(1);
  let one = r.render(&p, p.size, &mut colors)?;
  assert_eq!(one.passes, 1);
  near(r.capture(&one)?.pixel(115, 90), [255, 0, 0, 32]);
  Ok(())
}

#[test]
fn multiband_transparency_has_no_seam_and_keeps_the_single_sample_lens() -> Result<()> {
  let mut r = Renderer::new()?;
  let mut p = crossing_panes();
  // At four samples this frame requires two 447-row strips.
  let size = Size {
    width: 1536,
    height: 893,
  };
  let original = p.size;
  // Make the actual camera gate odd too. Fitting a 16:9 gate here
  // would render 864 rows and letterbox the result in a third pass.
  p.size = size;
  for pane in layers(&mut p) {
    pane.transform.height = 260.;
  }
  let out = r.render(&p, size, &mut colors)?;
  assert_eq!(out.passes, 10);
  let large = r.capture(&out)?;
  for y in 0..size.height {
    near(large.pixel(671, y), [213, 0, 156, 191]);
    near(large.pixel(865, y), [156, 0, 213, 191]);
  }
  near(large.pixel(0, 892), [0; 4]);
  p.size = original;
  for pane in layers(&mut p) {
    pane.transform.height = 112.;
  }
  p.camera.lens = Some(Lens {
    aperture: 3.,
    focus_distance: 385.,
  });
  let lens = r.render(&p, p.size, &mut colors)?;
  assert_eq!(lens.passes, 16 * 6);
  let shot = r.capture(&lens)?;
  near(shot.pixel(119, 90), [213, 0, 156, 191]);
  near(shot.pixel(201, 90), [156, 0, 213, 191]);
  // Reusing the engine should not invalidate earlier presented frames.
  assert!(r.capture(&out)?.rgba == large.rgba);
  for pane in layers(&mut p) {
    pane.opacity = 1.;
  }
  let solid = r.render(&p, p.size, &mut colors)?;
  assert_eq!(solid.passes, 32);
  near(r.capture(&solid)?.pixel(119, 90), [255, 0, 0, 255]);
  p.camera.lens = None;
  for pane in layers(&mut p) {
    pane.opacity = 0.5;
    pane.transform.yaw = 0.;
  }
  layers(&mut p)[0].transform.z = 40.;
  let sorted = r.render(&p, p.size, &mut colors)?;
  assert_eq!(sorted.passes, 1);
  near(r.capture(&sorted)?.pixel(201, 90), [213, 0, 156, 191]);
  Ok(())
}

#[test]
fn a_two_sided_shell_and_crossing_indexed_faces_keep_their_own_coverage() -> Result<()> {
  let mut r = Renderer::new()?;
  let mut p = studio();
  let t = Transform {
    width: 180.,
    height: 124.,
    depth: 54.,
    ..Default::default()
  };
  let mut shell = object("shell", Geometry::Box, t, [1., 0., 0.]);
  shell.opacity = 0.5;
  let mut mid = object("inside", Geometry::Panel, t, [0., 1., 0.]);
  mid.opacity = 0.5;
  layers(&mut p).extend([shell, mid]);
  // Front and rear surfaces must land on opposite sides of the green card.
  let color = show(&mut r, &p)?;
  near(color.pixel(125, 100), [220, 146, 0, 223]);
  for (face, expected) in [
    (Faces::Front, [213, 156, 0, 191]),
    (Faces::Back, [156, 213, 0, 191]),
  ] {
    let Content::Geometry { material, .. } = &mut layers(&mut p)[0].content else {
      unreachable!()
    };
    material.faces = face;
    near(show(&mut r, &p)?.pixel(125, 100), expected);
  }
  let faces = Geometry::Indexed {
    vertices: [
      [-0.5, -0.5, 0.5],
      [0.5, -0.5, -0.5],
      [-0.5, 0.5, 0.5],
      [0.5, 0.5, -0.5],
    ]
    .map(|position| Vertex {
      position,
      uv: [0.; 2],
      normal: Some([0., 0., 1.]),
    })
    .into(),
    triangles: [[0, 1, 2], [2, 1, 3]].into(),
  };
  let mut slope = object("slope", faces, t, [0., 0., 1.]);
  slope.opacity = 0.5;
  layers(&mut p)[0] = slope;
  let pic = show(&mut r, &p)?;
  near(pic.pixel(126, 90), [0, 156, 213, 191]);
  near(pic.pixel(194, 90), [0, 213, 156, 191]);
  let (out, guides) = r.observe(
    &p,
    p.size,
    Observer {
      yaw: 0.,
      pitch: 0.,
      include_camera: false,
      ..Default::default()
    },
    &mut colors,
  )?;
  let img = r.capture(&out)?;
  let line = guides
    .layers
    .iter()
    .find(|l| l.layer == id("inside"))
    .unwrap()
    .outline;
  let col = |q: f32| ((line[0][0] * (1. - q) + line[1][0] * q) * 320.) as u32;
  near(img.pixel(col(0.3), 90), [0, 156, 213, 191]);
  near(img.pixel(col(0.7), 90), [0, 213, 156, 191]);
  Ok(())
}

#[test]
fn coincident_opaque_and_fractional_panes_follow_the_declaration() -> Result<()> {
  let mut r = Renderer::new()?;
  let mut p = crossing_panes();
  for pane in layers(&mut p) {
    pane.transform.yaw = 0.
  }
  layers(&mut p)[1].opacity = 1.;
  let first = r.render(&p, p.size, &mut colors)?;
  assert_eq!(first.passes, 1);
  near(r.capture(&first)?.pixel(125, 90), [0, 0, 255, 255]);
  layers(&mut p).reverse();
  let other = r.render(&p, p.size, &mut colors)?;
  assert_eq!(other.passes, 1);
  near(r.capture(&other)?.pixel(125, 90), [188, 0, 188, 255]);
  Ok(())
}

#[test]
fn an_ordinary_stretch_uses_one_pass_but_overlapping_cells_keep_all_hits() -> Result<()> {
  let mut r = Renderer::new()?;
  let mut p = crossing_panes();
  p.camera.projection = Projection::Orthographic;
  layers(&mut p).truncate(1);
  let pane = &mut layers(&mut p)[0];
  pane.transform.yaw = 0.;
  pane.mesh = Some(Mesh {
    amount: 1.,
    columns: 3,
    rows: 2,
    offsets: vec![
      [0., 0.],
      [0.1, -0.08],
      [0., 0.],
      [0., 0.],
      [-0.05, 0.05],
      [0., 0.],
    ]
    .into(),
  });
  let smooth = r.render(&p, p.size, &mut colors)?;
  assert_eq!(smooth.passes, 1);
  near(r.capture(&smooth)?.pixel(125, 90), [255, 0, 0, 128]);
  let fold = layers(&mut p)[0].mesh.as_mut().unwrap();
  fold.offsets = vec![
    [0., 0.],
    [0.18, 0.],
    [-0.65, 0.],
    [0., 0.],
    [0.18, 0.],
    [-0.65, 0.],
  ]
  .into();
  let bent = r.render(&p, p.size, &mut colors)?;
  assert!(bent.passes > 1);
  let img = r.capture(&bent)?;
  near(img.pixel(75, 90), [255, 0, 0, 128]);
  near(img.pixel(161, 90), [255, 0, 0, 191]);
  near(img.pixel(247, 90), [0; 4]);
  Ok(())
}

#[test]
fn a_spatial_room_keeps_its_draw_and_guides_when_spacing_is_requested() -> Result<()> {
  let mut r = Renderer::new()?;
  let mut stage = studio();
  stage.camera.lens = Some(review_core::Lens {
    focus_distance: 370.,
    aperture: 36.,
  });
  stage.camera.yaw = 11.;
  let mut other = plane("blue", 12., -40., 130.);
  other.transform.height = 60.;
  let mut near = plane("red", -14., 20., 100.);
  near.transform.height = 70.;
  layers(&mut stage).extend([other, near]);
  let (closed, a) = r.observe(&stage, stage.size, Observer::default(), &mut colors)?;
  let (spread, b) = r.observe(
    &stage,
    stage.size,
    Observer {
      spread: 1.75,
      ..Default::default()
    },
    &mut colors,
  )?;
  assert_eq!(b.spread_layers(), 0);
  assert!(a.spatial && b.spatial);
  let actual = b.layer_depth(&id("room"), &id("red")).unwrap();
  let expected = stage
    .camera
    .point_depth([-14., 0., 20.], stage.content.size(), stage.size);
  assert_eq!(actual, expected);
  assert_eq!(a.layer_depth(&id("room"), &id("red")), Some(actual));
  assert!(actual.blur_radius_px.is_some());
  assert!(b.layer_depth(&id("room"), &id("absent")).is_none());
  assert_eq!(a.planes, b.planes);
  assert_eq!(a.gate, b.gate);
  assert_eq!(r.capture(&closed)?.rgba, r.capture(&spread)?.rgba);
  Ok(())
}
