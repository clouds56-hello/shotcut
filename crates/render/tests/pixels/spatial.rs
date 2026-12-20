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
