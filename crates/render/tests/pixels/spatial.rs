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
          intensity: 1.,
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
