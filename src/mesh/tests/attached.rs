use super::*;

fn paint(manifest: &mut Value, scene: &mut Value) {
  crossing(manifest, scene);
  scene["schema_version"] = json!(4);
  let layers = scene["layers"].as_array_mut().unwrap();
  layers[1]["file"] = json!("paper.png");
  layers[0]["keys"][1]["opacity"] = json!(0.5);
  let mark = json!({
    "id":"stamp","file":"paper.png","label":"Stamp","bounds":{"width":59,"height":31},
    "surface":{"layer":"paper","cells":[1,1,2,1],"opacity":[0.25,0.75]}
  });
  let mut top = mark.clone();
  top["id"] = json!("top");
  top["surface"] = json!({"layer":"paper","cells":[0,0,1,1],"opacity":0.5});
  layers.insert(0, mark);
  layers.push(top);
  let grid = &mut manifest["shots"][0]["meshes"][0];
  grid["grid"] = json!([3, 2]);
  let mut offsets = vec![[0, 0]; 12];
  offsets[6] = [0, 2];
  offsets[11] = [3, 4];
  grid["targets"][0]["offsets"] = json!(offsets);
}

#[test]
fn surface_crops_share_exact_vertices_through_rotation_and_crossings() -> Result<()> {
  let b = study(paint)?;
  let shot = &b.shots[0];
  let mark = &shot.layers[0];
  let sheet = &shot.layers[1];
  assert_eq!(mark.support(), Some(1));
  assert_eq!(mark.surface_cells(), Some([1, 1, 2, 1]));
  assert_eq!(mark.grid(), Some([2, 1]));
  assert_eq!(mark.pose(0).size, [59, 31]);
  assert_eq!(mark.pose(0).opacity, 0.25);
  assert_eq!(mark.pose(1).opacity, 0.375);
  assert_eq!(shot.layers[3].pose(1).opacity, 0.25);
  assert!(mark.driven_by(0));
  assert!(!shot.layers[3].driven_by(0));
  assert_eq!(shot.attachments(1).collect::<Vec<_>>(), [0, 3]);
  assert_eq!(shot.layer_slots(), [1, 0, 3, 2]);
  assert_eq!(shot.order_changes(), [1]);
  assert_eq!(shot.draw_order(1), [1, 0, 3, 2]);
  assert_eq!(shot.draw_order(0), [2, 1, 0, 3]);
  let mut draw = shot.draw(0);
  for frame in [1, 0] {
    draw.frame = frame;
    for strength in [0., 1., 1.99] {
      draw.strengths[0] = strength;
      let (_, parent) = sheet.nodes(shot, &draw, true);
      let (cells, paint) = mark.nodes(shot, &draw, true);
      assert_eq!(cells, [2, 1]);
      for (p, index) in paint.iter().zip([5, 6, 7, 9, 10, 11]) {
        assert_eq!(p[..2], parent[index][..2]);
      }
      assert_eq!(paint[0][2..], [0., 0.]);
      assert_eq!(paint[5][2..], [1., 1.]);
      let (grid, flat) = mark.nodes(shot, &draw, false);
      assert_eq!(grid, [1, 1]);
      let mut zero = draw.clone();
      zero.strengths[0] = 0.;
      let (_, unbent) = sheet.nodes(shot, &zero, true);
      for (p, index) in flat.iter().zip([5, 7, 9, 11]) {
        assert_eq!(p[..2], unbent[index][..2]);
      }
    }
  }
  Ok(())
}

#[test]
fn rigid_supports_keep_motion_without_adding_a_mesh() -> Result<()> {
  let book = study(|_, s| {
    s["schema_version"] = json!(4);
    let mut backing = s["layers"][0].clone();
    backing["id"] = json!("board");
    s["layers"].as_array_mut().unwrap().extend([
      backing,
      json!({
        "id":"logo","label":"Logo","file":"paper.png","bounds":{"width":20,"height":40},
        "surface":{"layer":"board"}
      }),
    ]);
  })?;
  let shot = &book.shots[0];
  assert_eq!(shot.layers[2].grid(), None);
  assert_eq!(shot.layers[2].surface_cells(), Some([0, 0, 1, 1]));
  let mut d = shot.draw(0);
  d.frame = 1;
  d.visible[1] = false;
  assert!(shot.layers[2].active(2, &d));
  assert_eq!(
    shot.layers[2].nodes(shot, &d, true),
    shot.layers[1].nodes(shot, &d, true)
  );
  Ok(())
}

#[test]
fn reject_invalid_surface_references_bounds_and_mixed_motion() {
  for v in [
    json!({"layer":"paper","cells":[0,0,0,1]}),
    json!({"layer":"paper","cells":[0,0,2,3]}),
    json!({"layer":"paper","cells":[3,0,1,1]}),
    json!({"layer":"paper","cells":[1,0,usize::MAX,1]}),
    json!({"layer":"paper","cells":[0,usize::MAX,1,1]}),
    json!({"layer":"paper","opacity":[0.5]}),
    json!({"layer":"paper","opacity":[-0.2,1.]}),
    json!({"layer":"paper","opacity":1.001}),
    json!({"layer":"paper","scale":1.0}),
    json!({"layer":"stamp"}),
    json!({"layer":"top"}),
    json!({"layer":"missing"}),
  ] {
    assert!(
      study(|m, s| {
        paint(m, s);
        s["layers"][0]["surface"] = v.clone();
      })
      .is_err(),
      "{v}"
    );
  }
  for tag in ["version", "keys", "mesh", "anchor", "loop"] {
    assert!(
      study(|m, s| {
        paint(m, s);
        match tag {
          "version" => s["schema_version"] = json!(3),
          "keys" => s["layers"][0]["keys"] = s["layers"][1]["keys"].clone(),
          "mesh" => m["shots"][0]["meshes"][0]["layer"] = json!("stamp"),
          "anchor" => s["layers"][0]["anchor"] = json!([0, 0]),
          _ => {
            s["layers"][0]["surface"] = json!({"layer":"top"});
            s["layers"][3]["surface"] = json!({"layer":"stamp"});
          }
        }
      })
      .is_err(),
      "{tag}"
    );
  }
}

#[test]
#[ignore = "checks geometric attachment, independent alpha and pinned pictures on Metal"]
fn pin_keeps_compact_surface_links_and_independent_solo() -> Result<()> {
  let (tmp, file) = study_file(|m, s| {
    paint(m, s);
    for i in [0, 3] {
      s["layers"][i]["file"] = json!("stamp.png");
    }
  })?;
  let root = tmp.path();
  image::RgbaImage::from_pixel(20, 40, image::Rgba([200u8, 120, 10, 255]))
    .save(root.join("paper.png"))?;
  image::RgbaImage::from_pixel(59, 31, image::Rgba([0u8, 0, 255, 255]))
    .save(root.join("stamp.png"))?;
  let book = Book::load(&file)?;
  let shot = &book.shots[0];
  let mut gpu = device::Device::preview(shot)?;
  let mut d = shot.draw(0);
  d.solo = Some(0);
  d.visible.fill(false);
  d.strengths[0] = 1.75;
  let source = shot.freeze(root, Some(&d))?;
  let dir = crate::scene::assets::directory(root)?;
  let data: Value =
    serde_json::from_slice(&fs::read(dir.join(format!("{}.json", source.manifest)))?)?;
  assert_eq!(data["entry"]["meshes"].as_array().unwrap().len(), 1);
  let mark = &data["shot"]["layers"][0];
  assert_eq!(mark["surface"]["layer"], "paper");
  for key in ["keys", "anchor", "mesh"] {
    assert!(mark.get(key).is_none());
  }
  fs::remove_file(root.join("paper.png"))?;
  fs::remove_file(root.join("stamp.png"))?;
  let mut anim = Animator::new(&dir, &source, 160)?;
  assert_eq!(gpu.pick(shot, &d, [85. / 160., 60. / 90.])?[0].slot, 0);
  for frame in [0, 1] {
    d.frame = frame;
    let image = gpu.render_alpha(shot, &d, true)?;
    let max = image
      .bgra
      .as_chunks::<4>()
      .0
      .iter()
      .map(|c| c[3])
      .max()
      .unwrap();
    assert!(max.abs_diff([64, 96][frame]) <= 1);
    assert_eq!(image.bgra, anim.render(frame as f64 * 34.)?.bgra);
  }
  Ok(())
}
