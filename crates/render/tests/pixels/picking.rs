use super::*;

const SIZE: Size = Size {
  width: 512,
  height: 256,
};

fn load(gpu: &Gpu, s: &Sample) -> Result<Input> {
  if s.media.as_str() != "window" {
    return colors(gpu, s);
  }
  let mask: Vec<u8> = (0..32)
    .flat_map(|n| [20, 40, 255, if n % 8 < 4 { 0 } else { 255 }])
    .collect();
  gpu.upload(
    Size {
      width: 8,
      height: 4,
    },
    &mask,
  )
}

fn facing() -> Observer {
  Observer {
    yaw: 0.,
    pitch: 0.,
    include_camera: false,
    ..Default::default()
  }
}

fn selected(g: &Guides, p: [f32; 2]) -> Result<Option<&str>> {
  Ok(g.layer_at(p)?.map(|layer| layer.layer.as_str()))
}

fn cutout(spatial: bool) -> Picture {
  let mut p = room();
  let Content::Scene {
    lighting, layers, ..
  } = &mut p.content
  else {
    unreachable!()
  };
  *lighting = spatial.then(Lighting::default);
  *layers = vec![plane("red", 0., 0., 8.), plane("window", 0., 2., 8.)];
  p
}

#[test]
fn hits_use_coverage_and_depth_of_the_exact_presented_frame() -> Result<()> {
  let mut r = Renderer::new()?;
  for spatial in [false, true] {
    let mut p = cutout(spatial);
    if !spatial {
      let Content::Scene { layers, .. } = &mut p.content else {
        unreachable!()
      };
      // Keep the IDs across both transfer conversions. A faint glow
      // overlays the artwork without stealing the hit.
      layers[1].blend_space = BlendSpace::Srgb;
      let mut glow = plane("glow", 0., 3., 16.);
      glow.opacity = 0.035;
      layers.push(glow);
    }
    let (out, first) = r.observe(&p, SIZE, facing(), &mut load)?;
    let left = first.project([-2., 0., 0.]);
    let right = first.project([2., 0., 0.]);
    assert_eq!(selected(&first, left)?, Some("red"));
    assert_eq!(selected(&first, right)?, Some("window"));
    for (screen, expected) in [(left, 0.25), (right, 0.75)] {
      let uv = first.hit_at(screen)?.unwrap().material_uv().unwrap();
      assert!((uv[0] - expected).abs() < 0.015);
      assert!((uv[1] - 0.5).abs() < 0.015);
    }
    for miss in [[0.02, 0.5], [1., 0.], [-0.1, 0.4], [f32::NAN, 0.]] {
      assert_eq!(selected(&first, miss)?, None);
    }
    let pixel = r.capture(&out)?;
    assert!(pixel.pixel((left[0] * 512.) as u32, 128)[0] > 232);
    assert!(pixel.pixel((right[0] * 512.) as u32, 128)[2] > 232);
    let Content::Scene { layers, .. } = &mut p.content else {
      unreachable!()
    };
    layers[1].transform.z = -2.;
    for _ in 0..5 {
      let (_, newer) = r.observe(&p, SIZE, facing(), &mut load)?;
      assert_eq!(selected(&newer, right)?, Some("red"));
    }
    // A background read may arrive several ticks late.
    assert_eq!(selected(&first, right)?, Some("window"));
  }
  Ok(())
}

#[test]
fn picking_tracks_the_mesh_and_expanded_owner_inside_a_group() -> Result<()> {
  let mut r = Renderer::new()?;
  for spatial in [false, true] {
    let mut p = cutout(spatial);
    let Content::Scene { layers, .. } = &mut p.content else {
      unreachable!()
    };
    layers[1].mesh = Some(Mesh {
      columns: 2,
      rows: 2,
      amount: 1.,
      offsets: vec![[0.25, 0.]; 4].into(),
    });
    let (_, bent) = r.observe(&p, SIZE, facing(), &mut load)?;
    assert_eq!(selected(&bent, bent.project([1., 0., 0.]))?, Some("red"));
    assert_eq!(selected(&bent, bent.project([5., 0., 0.]))?, Some("window"));
    let mut outer = room();
    let Content::Scene {
      lighting, layers, ..
    } = &mut outer.content
    else {
      unreachable!()
    };
    *lighting = spatial.then(Lighting::default);
    let mut panel = plane("group", 0., 0., 16.);
    panel.transform.height = 8.;
    if spatial {
      panel.transform.depth = 1.;
    }
    if let Content::Scene { scene, .. } = &mut p.content {
      *scene = id("inside");
    }
    panel.content = p.content;
    *layers = vec![plane("aside", -6., 0., 1.), panel];
    let pose = Observer {
      spread: 1.,
      yaw: -25.,
      ..facing()
    };
    let (_, g) = r.observe(&outer, SIZE, pose, &mut load)?;
    let point = g.project_layer(&id("group"), [-1., 0., 0.]);
    assert_eq!(selected(&g, point)?, Some("group"));
    assert_eq!(g.layer_at(point)?.unwrap().scene, id("stage"));
    assert!(g.hit_at(point)?.unwrap().material_uv().is_none());
  }
  Ok(())
}

#[test]
fn a_tilted_intersection_picks_the_nearer_surface_on_each_side() -> Result<()> {
  let mut r = Renderer::new()?;
  let mut p = cutout(true);
  let Content::Scene { layers, .. } = &mut p.content else {
    unreachable!()
  };
  *layers = vec![plane("red", 0., 0., 12.), plane("blue", 0., 0., 12.)];
  layers[0].transform.yaw = 25.;
  layers[1].transform.yaw = -25.;
  let (_, g) = r.observe(&p, SIZE, facing(), &mut load)?;
  assert_eq!(selected(&g, g.project([-2., 0., 0.]))?, Some("red"));
  assert_eq!(selected(&g, g.project([2., 0., 0.]))?, Some("blue"));
  Ok(())
}

#[test]
fn read_a_material_point_through_the_exact_displayed_pose() -> Result<()> {
  let mut r = Renderer::new()?;
  let target = Size {
    width: 960,
    height: 540,
  };
  for spatial in [false, true] {
    for bend in [false, true] {
      let mut p = cutout(spatial);
      let Content::Scene { layers, .. } = &mut p.content else {
        unreachable!()
      };
      let mut red = plane("red", 0., 0., 8.);
      red.transform.rotation = 19.;
      if spatial {
        red.transform.pitch = -21.;
        red.transform.yaw = 13.;
      }
      let posed = red.transform;
      let mesh = bend.then(|| Mesh {
        columns: 3,
        rows: 3,
        amount: 0.8,
        offsets: vec![
          [0., 0.],
          [0.04, -0.09],
          [0., 0.],
          [-0.17, 0.],
          [0.16, -0.12],
          [0.12, 0.],
          [0., 0.],
          [0.02, 0.12],
          [0., 0.],
        ]
        .into(),
      });
      red.mesh = mesh.clone();
      *layers = vec![plane("blue", -6., 0., 1.), red];
      for yaw in [-31., 19.] {
        let observer = Observer {
          yaw,
          pitch: 12.,
          spread: 1.,
          ..facing()
        };
        let (_, g) = r.observe(&p, target, observer, &mut load)?;
        let project = |uv| {
          let mapped = mesh.as_ref().map_or(uv, |m| m.surface_uv(uv).unwrap());
          g.project_layer(&id("red"), posed.point(mapped))
        };
        for uv in [[0.25, 0.32], [0.72, 0.25], [0.69, 0.74], [0.48, 0.56]] {
          let screen = project(uv);
          let hit = g.hit_at(screen)?.expect("visible panel");
          assert_eq!(hit.layer.layer, id("red"));
          let actual = hit.material_uv().expect("unique location");
          assert!(
            (actual[0] - uv[0]).hypot(actual[1] - uv[1]) < 0.016,
            "{uv:?} -> {actual:?}"
          );
          // Reproject to the exact pixel read by the GPU. The pointer
          // itself is continuous and can lie up to half a pixel away.
          for ((pointer, measured), n) in screen
            .into_iter()
            .zip(project(actual))
            .zip([target.width, target.height])
          {
            let center = (f64::from(pointer) * f64::from(n)).floor() + 0.5;
            assert!((f64::from(measured) * f64::from(n) - center).abs() < 0.001);
          }
        }
      }
    }
  }
  Ok(())
}
