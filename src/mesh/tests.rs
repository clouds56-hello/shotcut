mod attached;

use super::*;
use serde_json::{Value, json};

fn study(change: impl FnOnce(&mut Value, &mut Value)) -> Result<Book> {
  let (_dir, file) = study_file(change)?;
  Book::load(&file)
}

fn crossing(_: &mut Value, scene: &mut Value) {
  scene["schema_version"] = json!(3);
  let mut cover = scene["layers"][0].clone();
  cover["id"] = json!("cover");
  cover["file"] = json!("cover.png");
  cover["keys"][0]["z_index"] = json!(-1);
  cover["keys"][1]["z_index"] = json!(0);
  scene["layers"].as_array_mut().unwrap().push(cover);
}

#[test]
#[ignore = "checks ordered per-sample coverage and monitor-only highlighting on Metal"]
fn part_highlight_counts_alpha_at_the_actual_pose_without_tinting_the_art() -> Result<()> {
  let (tmp, file) = study_file(|manifest, scene| {
    crossing(manifest, scene);
    let paper = &mut scene["layers"][0];
    paper["screen"] = json!(true);
    paper["keys"][0]["opacity"] = json!(0.5);
  })?;
  for name in ["paper", "cover"] {
    image::RgbaImage::from_pixel(20, 40, image::Rgba([153u8, 67, 22, 255]))
      .save(tmp.path().join(format!("{name}.png")))?;
  }
  let mut book = Book::load(&file)?;
  let shot = &mut book.shots[0];
  let mut gpu = device::Device::preview(shot)?;
  let mut draw = shot.draw(0);
  let original = gpu.render_alpha(shot, &draw, true)?;
  let (mut picture, _) = gpu.inspect(shot, &draw, true)?;
  let before = picture.bgra.clone();
  let tint = gpu.highlight(shot, &draw, 1, &mut picture)?;
  assert_eq!(tint.total, 20 * 40 * 255);
  assert!((tint.overlap().unwrap() - 0.5).abs() < 0.005);
  assert_ne!(picture.bgra, before);
  assert_eq!(gpu.render_alpha(shot, &draw, true)?.bgra, original.bgra);
  let tint = gpu.highlight(shot, &draw, 0, &mut picture)?;
  assert_eq!(tint.overlap(), Some(0.));
  draw.frame = 1;
  let tint = gpu.highlight(shot, &draw, 0, &mut picture)?;
  assert_eq!(tint.overlap(), Some(1.));
  draw.visible[0] = false;
  let before = picture.bgra.clone();
  assert_eq!(gpu.highlight(shot, &draw, 0, &mut picture)?.overlap(), None);
  assert_eq!(picture.bgra, before);
  draw.solo = Some(0);
  assert_eq!(
    gpu.highlight(shot, &draw, 0, &mut picture)?.overlap(),
    Some(0.)
  );

  // Two adjacent shapes share pixels but never cover the same samples.
  draw.frame = 0;
  draw.solo = None;
  draw.visible.fill(true);
  shot.layers[0].keys[0].x = 100.5;
  shot.layers[1].keys[0].x = 80.5;
  let tint = gpu.highlight(shot, &draw, 1, &mut picture)?;
  assert_eq!(tint.overlap(), Some(0.));
  Ok(())
}

#[test]
fn draw_order_is_versioned_and_ties_use_original_slots() -> Result<()> {
  let (tmp, file) = study_file(crossing)?;
  fs::write(tmp.path().join("cover.png"), [])?;
  let book = Book::load(&file)?;
  let shot = &book.shots[0];
  assert_eq!(shot.order_changes(), &[1]);
  assert_eq!(shot.draw_order(1), &[0, 1]);
  assert_eq!(shot.draw_order(0), &[1, 0]);
  assert_eq!(shot.draw_rank(0, 0), 2);
  assert_eq!(shot.draw_rank(1, 0), 1);
  for (version, z) in [
    (2, json!(0)),
    (1, json!(1)),
    (3, json!(0.5)),
    (3, json!(32768)),
  ] {
    assert!(
      study(|_, s| {
        s["schema_version"] = json!(version);
        s["layers"][0]["keys"][0]["z_index"] = z;
      })
      .is_err()
    );
  }
  let old = study(|_, _| {})?;
  assert!(old.shots[0].order_changes().is_empty());
  assert!(!serde_json::to_string(&old.shots[0])?.contains("z_index"));
  Ok(())
}

#[test]
#[ignore = "checks depth changes in rendered pictures and in part selection on Metal"]
fn drawing_and_picking_share_the_same_order_after_pinning() -> Result<()> {
  let (tmp, file) = study_file(crossing)?;
  let root = tmp.path();
  for (name, rgba) in [("paper", [255u8, 0, 0, 255]), ("cover", [0, 0, 255, 255])] {
    image::RgbaImage::from_pixel(20, 40, image::Rgba(rgba))
      .save(root.join(format!("{name}.png")))?;
  }
  let book = Book::load(&file)?;
  let shot = &book.shots[0];
  let mut gpu = device::Device::preview(shot)?;
  let mut draw = shot.draw(0);
  let frozen = shot.freeze(root, Some(&draw))?;
  let dir = crate::scene::assets::directory(root)?;
  let mut pinned = Animator::new(&dir, &frozen, 160)?;
  for frame in [0, 1, 0] {
    draw.frame = frame;
    let hits = gpu.pick(shot, &draw, [0.5, 0.5])?;
    assert_eq!(
      hits.iter().map(|h| h.slot).collect::<Vec<_>>(),
      [frame, 1 - frame]
    );
    for animated in [true, false] {
      let image = gpu.render_alpha(shot, &draw, animated)?;
      let pixel = &image.bgra[(45 * 160 + 80) * 4..][..4];
      assert_eq!(
        pixel,
        if frame == 0 {
          &[0, 0, 255, 255]
        } else {
          &[255, 0, 0, 255]
        }
      );
      if animated {
        assert_eq!(pinned.render(frame as f64 * 34.)?.bgra, image.bgra);
      }
    }
    draw.visible[frame] = false;
    assert_eq!(gpu.pick(shot, &draw, [0.5, 0.5])?[0].slot, 1 - frame);
    draw.visible[frame] = true;
  }
  Ok(())
}

fn study_file(change: impl FnOnce(&mut Value, &mut Value)) -> Result<(tempfile::TempDir, PathBuf)> {
  let temp = tempfile::tempdir()?;
  let root = temp.path();
  let mut scene = json!({
    "schema_version": 1, "id": "sheet", "frames": 2, "start_frame": 120, "rate": 30,
    "size": [160, 90], "order": "back_to_front",
    "layers": [{
      "id": "paper", "file": "paper.png", "label": "Paper",
      "anchor": [5, 10], "bounds": {"width": 20, "height": 40},
      "keys": [
        {"frame": 0, "x": 80, "y": 45, "degrees": 0, "scale": 1, "opacity": 1},
        {"frame": 1, "x": 80, "y": 45, "degrees": 90, "scale": 2, "opacity": 1}
      ]
    }]
  });
  let mut manifest = json!({
    "schema_version": 1, "shots": [{
      "id": "sheet", "label": "Turn", "scene": "scene.json",
      "reference": "sample.mp4", "reference_size": [160, 90],
      "parameters": [{"id": "curl", "label": "Curl", "samples": [0, -0.5]}],
      "meshes": [{"layer":"paper", "grid": [1, 1], "targets": [
        {"parameter": "curl", "offsets": [[0,0], [0,0], [0,0], [3,4]]}
      ]}]
    }]
  });
  change(&mut manifest, &mut scene);
  fs::write(root.join("paper.png"), [])?;
  fs::write(root.join("sample.mp4"), [])?;
  fs::write(root.join("scene.json"), serde_json::to_vec(&scene)?)?;
  let file = root.join("mesh.json");
  fs::write(&file, serde_json::to_vec(&manifest)?)?;
  Ok((temp, file))
}

#[test]
#[ignore = "compares preloaded sprite layers against cold Metal renders at both edges"]
fn animated_cut_preparation_preserves_the_first_and_last_visible_frames() -> Result<()> {
  use crate::{effects::Recipe, render, timing::Timeline};
  let (temp, file) = study_file(|_, _| {})?;
  let root = temp.path();
  image::RgbaImage::from_fn(20, 40, |x, _| {
    image::Rgba([185, 47, 89, if x < 10 { 170 } else { 255 }])
  })
  .save(root.join("paper.png"))?;
  let animation = Book::load(&file)?.shots[0].freeze(root, None)?;
  let art = json!({"kind":"animation","animation":animation});
  let recipe = Recipe {
    scene: Some(serde_json::from_value(json!({
      "primary":{"hidden":true},
      "tracks":[{"id":"page","placements":[
        {"id":"first","start_ms":95,"end_ms":160,"source":art},
        {"id":"second","start_ms":195,"end_ms":260,"source":art,
         "surface":{"pose":{"x":0.25}}}
      ]}]
    }))?),
    ..Default::default()
  };
  let plan = render::Plan {
    stack: render::Bindings::compile(&recipe, &[], root, root, None).unwrap(),
    timeline: Timeline::new([(0..300, Default::default(), Default::default())]).unwrap(),
    shots: vec![render::Shot {
      id: "base".into(),
      path: root.join("unused.mov"),
      source: 0..300,
      audio: false,
      still: false,
      guides: Vec::new(),
    }],
    recipe,
    music: None,
    lut_dir: root.to_owned(),
  };
  let mut visible = Vec::new();
  render::stream(
    &plan,
    render::clock::Grid::default().preview(0..300),
    160,
    render::View::Program,
    &false.into(),
    &Default::default(),
    |at, frame| {
      let cold = render::frame(&plan, at, 160, render::View::Program)?;
      assert!(frame.bgra == cold.bgra, "Incorrect animation at {at}");
      if frame.bgra.as_chunks::<4>().0.iter().any(|p| p[2] > 40) {
        visible.push(at)
      }
      Ok(())
    },
  )
  .unwrap();
  assert_eq!(visible, [100, 133, 200, 233]);
  Ok(())
}

#[test]
#[ignore = "checks fractional silhouettes and point selection on Metal"]
fn a_thin_edge_keeps_its_coverage_between_pixel_centers() -> Result<()> {
  let (dir, file) = study_file(|_, scene| {
    let layer = &mut scene["layers"][0];
    layer["bounds"] = json!({"width": 1, "height": 40});
    layer["anchor"] = json!([0, 20]);
    layer["keys"][0]["scale"] = json!(0.5);
  })?;
  image::RgbaImage::from_pixel(1, 40, image::Rgba([255u8, 0, 0, 255]))
    .save(dir.path().join("paper.png"))?;
  let mut book = Book::load(&file)?;
  let shot = &mut book.shots[0];
  let draw = shot.draw(0);
  let mut gpu = device::Device::load(shot)?;
  for phase in 0..=4 {
    shot.layers[0].keys[0].x = 80. + phase as f32 / 4.;
    let frame = gpu.render_alpha(shot, &draw, true)?;
    let mut total = 0u16;
    for x in 79..=82 {
      let i = (45 * 160 + x) * 4;
      let alpha = frame.bgra[i + 3];
      assert_eq!(frame.bgra[i..i + 3], [0, 0, alpha]);
      total += u16::from(alpha);
      let point = [(x as f32 + 0.5) / 160., 45.5 / 90.];
      let hits = gpu.pick(shot, &draw, point)?;
      assert_eq!(hits.first().map_or(0, |hit| hit.alpha), alpha);
    }
    assert!(total.abs_diff(128) <= 2, "phase {phase} had alpha {total}");
  }
  Ok(())
}

#[test]
#[ignore = "checks minification of transparent animation artwork on Metal"]
fn small_moving_art_preserves_coverage_and_full_size_detail() -> Result<()> {
  let (dir, file) = study_file(|_, scene| {
    let layer = &mut scene["layers"][0];
    layer["bounds"] = json!({"width": 128, "height": 64});
    layer["anchor"] = json!([64, 32]);
    let mut full = layer.clone();
    full["id"] = json!("detail");
    scene["layers"].as_array_mut().unwrap().push(full);
  })?;
  let tile = image::RgbaImage::from_fn(128, 64, |x, _| {
    // Bright blue is hidden behind transparent pixels.
    image::Rgba(if x % 8 < 4 {
      [255, 0, 0, 255]
    } else {
      [0, 0, 255, 0]
    })
  });
  tile.save(dir.path().join("paper.png"))?;
  let mut book = Book::load(&file)?;
  let shot = &mut book.shots[0];
  let mut gpu = device::Device::preview(shot)?;
  let mut draw = shot.draw(0);
  draw.solo = Some(0);
  let pixel = |frame: &crate::render::Frame, x: usize| {
    let i = (45 * frame.width as usize + x) * 4;
    <[u8; 4]>::try_from(&frame.bgra[i..i + 4]).unwrap()
  };
  for phase in 0..8 {
    shot.layers[0].keys[0].scale = 0.125;
    shot.layers[0].keys[0].x = 80. + phase as f32 * 0.125;
    let frame = gpu.render_alpha(shot, &draw, true)?;
    let p = pixel(&frame, 80);
    assert!(
      p[0] == 0 && p[1] == 0 && p[2].abs_diff(128) <= 2 && p[3].abs_diff(128) <= 2,
      "phase {phase} has BGRA {p:?}"
    );
  }
  draw.solo = Some(1);
  let frame = gpu.render_alpha(shot, &draw, false)?;
  assert_eq!(pixel(&frame, 81), [0, 0, 255, 255]);
  assert_eq!(pixel(&frame, 85), [0; 4]);
  Ok(())
}

#[test]
fn large_studies_preserve_order_and_select_only_the_requested_scene() -> Result<()> {
  let (temp, file) = study_file(|_, _| {})?;
  let mut manifest: Value = serde_json::from_slice(&fs::read(&file)?)?;
  let mut entry = manifest["shots"][0].clone();
  let mut scene: Value = serde_json::from_slice(&fs::read(temp.path().join("scene.json"))?)?;
  for n in 1..512 {
    let name = format!("turn-{n}.json");
    entry["id"] = json!(format!("turn-{n}"));
    entry["scene"] = json!(name);
    scene["id"] = entry["id"].clone();
    fs::write(temp.path().join(name), serde_json::to_vec(&scene)?)?;
    manifest["shots"]
      .as_array_mut()
      .unwrap()
      .push(entry.clone());
  }
  let write = |m: &Value| fs::write(&file, serde_json::to_vec(m).unwrap());
  write(&manifest)?;
  let book = Book::load(&file)?;
  assert_eq!(book.shots.len(), 512);
  assert_eq!(book.shots[0].id, "sheet");
  assert_eq!(book.shots[511].id, "turn-511");
  assert_eq!(Book::select(&file, "turn-511")?.id, "turn-511");
  assert!(Book::select(&file, "missing").is_err());

  manifest["shots"][22]["scene"] = json!("unavailable.json");
  write(&manifest)?;
  assert!(Book::load(&file).is_err());
  assert!(Book::select(&file, "turn-22").is_err());
  assert_eq!(Book::select(&file, "sheet")?.id, "sheet");
  let mut placed = Book::select(&file, "turn-511")?;
  assert!(placed.link_reference(&book.shots[511]));
  assert!(!placed.link_reference(&book.shots[510]));
  placed.start_frame += 1;
  assert!(!placed.link_reference(&book.shots[511]));

  manifest["shots"]
    .as_array_mut()
    .unwrap()
    .push(json!({"id":"extra"}));
  write(&manifest)?;
  assert!(Book::select(&file, "sheet").is_err());
  Ok(())
}

#[test]
fn single_selection_rejects_ambiguity_and_checks_the_selected_artwork() -> Result<()> {
  let (_dir, file) = study_file(|m, _| {
    m["shots"] = json!([m["shots"][0], m["shots"][0]]);
  })?;
  assert!(Book::select(&file, "sheet").is_err());
  let (_dir, file) = study_file(|m, _| {
    m["shots"][0]["scene"] = json!("../scene.json");
  })?;
  assert!(Book::select(&file, "sheet").is_err());
  let (_dir, file) = study_file(|_, scene| {
    scene["layers"][0]["file"] = json!("../artwork.png");
  })?;
  assert!(Book::select(&file, "sheet").is_err());
  Ok(())
}

#[test]
fn rechecking_a_pinned_motion_detects_changed_controls_and_replaced_assets() -> Result<()> {
  use crate::scene::{Stage, assets};
  use std::os::unix::fs::symlink;

  let (tmp, file) = study_file(|_, _| {})?;
  let root = tmp.path();
  let art = root.join("paper.png");
  image::RgbaImage::new(20, 40).save(&art)?;
  let animation = Book::load(&file)?.shots[0].freeze(root, None)?;
  let stage = |animation: &crate::scene::Animation| -> Result<Stage> {
    Ok(serde_json::from_value(
      json!({"tracks":[{"id":"paper","placements":[
        {"id":"turn","start_ms":0,"end_ms":60,
          "source":{"kind":"animation","animation":animation}}
      ]}]}),
    )?)
  };
  let valid = stage(&animation)?;
  valid.check_assets(root)?;
  valid.check_assets(root)?;
  let mut edited = animation.clone();
  edited.solo = Some("missing".into());
  assert!(stage(&edited)?.check_assets(root).is_err());
  edited.solo = Some("paper".into());
  stage(&edited)?.check_assets(root)?;
  edited.strengths.insert("curl".into(), 3.);
  assert!(stage(&edited)?.check_assets(root).is_err());
  let png = assets::path(&assets::directory(root)?, &animation.images[0], "png")?;
  let mut bytes = fs::read(&png)?;
  bytes[5] ^= 1;
  fs::write(&png, &bytes)?;
  assert!(valid.check_assets(root).is_err());
  fs::copy(&art, &png)?;
  valid.check_assets(root)?;
  fs::remove_file(&png)?;
  symlink(art, png)?;
  assert!(valid.check_assets(root).is_err());
  Ok(())
}

#[test]
fn missing_comparison_is_recoverable_but_cannot_redirect_outside_the_study() {
  use std::os::unix::fs::symlink;

  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  let study_dir = root.join("motion");
  fs::create_dir(&study_dir).unwrap();
  let file = study_dir.join("source.mp4");
  let relative = Path::new("source.mp4");
  let reference = Reference::new(&study_dir, relative).unwrap();
  assert!(reference.resolve().is_err());
  fs::write(root.join("source.mp4"), []).unwrap();
  symlink("../source.mp4", &file).unwrap();
  assert!(reference.resolve().is_err());
  assert!(Reference::new(&study_dir, relative).is_err());
  fs::remove_file(&file).unwrap();
  fs::write(&file, []).unwrap();
  assert_eq!(reference.resolve().unwrap(), file);
  for invalid in ["../missing.mp4", "missing.txt", "nested/../missing.mp4"] {
    assert!(Reference::new(&study_dir, Path::new(invalid)).is_err());
  }
  assert!(study(|m, _| m["shots"][0]["reference"] = json!("absent.mp4")).is_ok());
  assert!(study(|m, _| m["shots"][0]["scene"] = json!("absent.json")).is_err());
  assert!(study(|_, s| s["layers"][0]["file"] = json!("absent.png")).is_err());
}

#[test]
fn preview_uses_artwork_detail_independently_of_the_movie() {
  let book = study(|_, scene| {
    scene["size"] = json!([3840, 2160]);
    scene["focus"] = json!({"hold_through": 0, "clear_by": 1, "sigma": 24});
  })
  .unwrap();
  let s = &book.shots[0];
  assert_eq!(s.preview_size(), [1920, 1080]);
  assert_eq!(s.reference_size(), [160, 90]);
  assert_eq!(s.blur(0, &[1.], s.preview_size()[0]), 12.);
  assert_eq!(s.blur(0, &[1.], s.reference_size()[0]), 1.);
  assert_eq!(s.blur(1, &[1.], s.preview_size()[0]), 0.);
  let smaller = study(|_, scene| scene["size"] = json!([80, 45])).unwrap();
  assert_eq!(smaller.shots[0].preview_size(), [160, 90]);
}

#[test]
fn backdrop_preserves_premultiplied_edges_and_measures_only_artwork() {
  for backdrop in [
    Backdrop::Dark,
    Backdrop::Light,
    Backdrop::Checkerboard,
    Backdrop::Alpha,
  ] {
    let mut frame = crate::render::Frame {
      width: 16,
      height: 2,
      bgra: vec![0; 128],
    };
    frame.bgra[0..4].copy_from_slice(&[1, 2, 3, 4]);
    frame.bgra[8..12].copy_from_slice(&[0, 64, 128, 128]);
    frame.bgra[124..128].copy_from_slice(&[34, 45, 56, 255]);
    let b = device::composite_monitor(&mut frame, backdrop);
    assert_eq!(b, Some([0.125, 0., 1., 1.]));
    let edge = match backdrop {
      Backdrop::Dark => [7, 69, 132, 255],
      Backdrop::Light => [107, 171, 235, 255],
      Backdrop::Checkerboard => [63, 127, 191, 255],
      Backdrop::Alpha => [128, 128, 128, 255],
    };
    assert_eq!(frame.bgra[8..12], edge);
    if backdrop == Backdrop::Checkerboard {
      assert_eq!(frame.bgra[32..36], [174, 174, 174, 255]);
    }
    if backdrop == Backdrop::Alpha {
      assert_eq!(frame.bgra[0..4], [4, 4, 4, 255]);
      assert_eq!(frame.bgra[124..128], [255; 4]);
    } else {
      assert_eq!(frame.bgra[124..128], [34, 45, 56, 255]);
    }
    frame.bgra.fill(0);
    assert_eq!(device::composite_monitor(&mut frame, backdrop), None);
  }
}

#[test]
fn offsets_are_applied_before_anchor_rotation_and_scale() {
  let book = study(|_, _| {}).unwrap();
  let s = &book.shots[0];
  let mut d = s.draw(0);
  let render = |d: &Draw, motion| {
    let mut vertices = vec![];
    s.layers[0].vertices(s, d, motion, &mut vertices);
    assert_eq!(vertices.len(), 6);
    let [x, y, u, v] = vertices[5];
    assert_eq!([u, v], [1., 1.]);
    [(x * 160.).round(), (y * 90.).round()]
  };
  assert_eq!(render(&d, true), [95., 75.]);
  d.frame = 1;
  d.strengths[0] = 2.;
  assert_eq!(render(&d, true), [28., 69.]);
  assert_eq!(render(&d, false), [20., 75.]);
  d.strengths[0] = 0.;
  assert_eq!(render(&d, true), render(&d, false));
}

#[test]
fn part_bounds_follow_mesh_offsets_rotation_and_visibility() {
  let book = study(|manifest, _| {
    manifest["shots"][0]["meshes"][0]["targets"][0]["offsets"][3] = json!([-60, -90]);
  })
  .unwrap();
  let shot = &book.shots[0];
  let mut draw = shot.draw(0);
  let pixels = |draw: &Draw| {
    shot
      .part_bounds(0, draw)
      .map(|[l, t, r, b]| [l * 160., t * 90., r * 160., b * 90.].map(f32::round))
  };
  assert_eq!(pixels(&draw), Some([75., 35., 95., 75.]));
  draw.frame = 1;
  // With deformation, one corner crosses the left and bottom edges.
  assert_eq!(pixels(&draw), Some([0., 35., 100., 90.]));
  draw.strengths[0] = 0.;
  assert_eq!(pixels(&draw), Some([20., 35., 100., 75.]));
  draw.visible[0] = false;
  assert_eq!(pixels(&draw), None);
  draw.solo = Some(0);
  assert_eq!(pixels(&draw), Some([20., 35., 100., 75.]));
  let book = study(|_, scene| {
    scene["layers"][0]["keys"][0]["opacity"] = json!(0);
    scene["layers"][0]["keys"][1]["x"] = json!(-50);
  })
  .unwrap();
  draw.frame = 0;
  assert_eq!(book.shots[0].part_bounds(0, &draw), None);
  draw.frame = 1;
  assert_eq!(book.shots[0].part_bounds(0, &draw), None);
}

#[test]
fn rejects_invalid_scene_timing_and_bindings() {
  assert!(study(|m, _| m["shots"][0]["parameters"][0]["samples"] = json!([1])).is_err());
  assert!(study(|_, s| s["layers"][0]["keys"][1]["frame"] = json!(0)).is_err());
  assert!(study(|m, _| m["shots"][0]["meshes"][0]["grid"] = json!([2, 2])).is_err());
  assert!(
    study(|m, _| m["shots"][0]["meshes"][0]["targets"][0]["parameter"] = json!("missing")).is_err()
  );
  assert!(study(|m, _| m["shots"] = json!([m["shots"][0], m["shots"][0]])).is_err());
}

#[test]
fn enforces_resource_limits_and_paths() {
  assert!(study(|m, _| m["shots"][0]["reference_size"] = json!([8000, 4500])).is_err());
  assert!(study(|_, s| s["layers"][0]["bounds"] = json!({"width":8192, "height":8192})).is_err());
  let outer = tempfile::tempdir().unwrap();
  let root = outer.path().join("study");
  fs::create_dir(&root).unwrap();
  fs::write(outer.path().join("paper.png"), []).unwrap();
  std::os::unix::fs::symlink("../paper.png", root.join("link.png")).unwrap();
  let root = root.canonicalize().unwrap();
  for path in ["../paper.png", "link.png"] {
    assert!(resolve(&root, Path::new(path), "png").is_err());
  }
}

#[test]
#[ignore = "checks Metal point sampling against full rendered sprites"]
fn mesh_picking_shares_the_animated_render_geometry() -> Result<()> {
  let (dir, file) = study_file(|_, scene| {
    let base = &scene["layers"][0];
    let mut sheet = base.clone();
    sheet["id"] = json!("sheet");
    sheet["screen"] = json!(true);
    sheet["keys"][0]["opacity"] = json!(0.4);
    sheet["keys"][1]["degrees"] = json!(76);
    sheet["keys"][1]["scale"] = json!(0.5);
    let mut empty = base.clone();
    empty["id"] = json!("invisible");
    for k in empty["keys"].as_array_mut().unwrap() {
      k["opacity"] = json!(0)
    }
    scene["layers"]
      .as_array_mut()
      .unwrap()
      .extend([empty, sheet]);
  })?;
  image::RgbaImage::from_fn(20, 40, |x, y| {
    let a = if (4..10).contains(&x) && (8..12).contains(&y) {
      0
    } else if y > 20 {
      161
    } else {
      255
    };
    image::Rgba([255, 60, 26, a])
  })
  .save(dir.path().join("paper.png"))?;
  let book = Book::load(&file)?;
  let shot = &book.shots[0];
  let mut draw = shot.draw(0);
  let mut renderer = device::Device::preview(shot)?;
  let at = |x: usize, y: usize| [(x as f32 + 0.5) / 160., (y as f32 + 0.5) / 90.];
  assert_eq!(
    renderer.pick(shot, &draw, at(78, 39))?,
    vec![
      device::Hit {
        slot: 2,
        alpha: 102
      },
      device::Hit {
        slot: 0,
        alpha: 255
      }
    ]
  );
  assert!(renderer.pick(shot, &draw, at(81, 45))?.is_empty());
  assert!(renderer.pick(shot, &draw, [1., 1.])?.is_empty());
  assert!(renderer.pick(shot, &draw, [-0.01, 0.1]).is_err());
  draw.frame = 1;
  let frames = (0..3)
    .map(|slot| {
      let mut d = draw.clone();
      d.solo = Some(slot);
      renderer.render_alpha(shot, &d, true)
    })
    .collect::<Result<Vec<_>>>()?;
  let mut checked = 0;
  draw.wire = true;
  for y in (21..78).step_by(4) {
    for x in (20..107).step_by(5) {
      let expected = frames
        .iter()
        .enumerate()
        .rev()
        .filter_map(|(slot, f)| {
          let alpha = f.bgra[4 * (y * 160 + x) + 3];
          (alpha > 0).then_some(device::Hit { slot, alpha })
        })
        .collect::<Vec<_>>();
      let expected = if expected.iter().any(|h| h.alpha >= 8) {
        expected.into_iter().filter(|h| h.alpha >= 8).collect()
      } else {
        expected
      };
      let actual = renderer.pick(shot, &draw, at(x, y))?;
      assert_eq!(actual, expected, "{x},{y}");
      checked += actual.len();
    }
  }
  assert!(checked > 30);
  draw.visible.fill(false);
  assert!(renderer.pick(shot, &draw, at(78, 39))?.is_empty());
  draw.solo = Some(0);
  assert_eq!(renderer.pick(shot, &draw, at(70, 41))?[0].slot, 0);
  Ok(())
}

#[test]
#[ignore = "checks the soft edge of a light against clear shapes at the same pixel in Metal"]
fn mesh_pick_preserves_faint_details_without_hiding_clearer_parts() -> Result<()> {
  let (dir, file) = study_file(|_, scene| {
    let mut light = scene["layers"][0].clone();
    light["id"] = json!("wash");
    light["file"] = json!("light.png");
    scene["layers"].as_array_mut().unwrap().push(light);
  })?;
  for (name, alpha) in [("light.png", [1u8, 7, 1, 0]), ("paper.png", [0, 2, 8, 0])] {
    image::RgbaImage::from_fn(20, 40, |x, _| {
      image::Rgba([255, 255, 255, alpha[x as usize / 5]])
    })
    .save(dir.path().join(name))?;
  }
  let book = Book::load(&file)?;
  let shot = &book.shots[0];
  let draw = shot.draw(0);
  let mut renderer = device::Device::preview(shot)?;
  let mut pick = |col: f32| renderer.pick(shot, &draw, [(75. + col * 5. + 2.5) / 160., 50.5 / 90.]);
  let one = pick(0.)?;
  assert_eq!(one, vec![device::Hit { slot: 1, alpha: 1 }]);
  assert!(one[0].faint());
  assert_eq!(
    pick(1.)?,
    vec![
      device::Hit { slot: 1, alpha: 7 },
      device::Hit { slot: 0, alpha: 2 }
    ]
  );
  assert_eq!(pick(2.)?, vec![device::Hit { slot: 0, alpha: 8 }]);
  assert!(pick(3.)?.is_empty());
  Ok(())
}

fn lit_paper(m: &mut Value, s: &mut Value) {
  s["schema_version"] = json!(2);
  s["layers"][0]["lighting"] = json!([{"parameter":"lamp", "rgb":[1.0,-0.5,0.0]}]);
  s["focus"] = json!({"sigma":20,"parameter":"rack"});
  m["shots"][0]["parameters"] = json!([
    {"id":"lamp","label":"Window","samples":[1,-0.5]},
    {"id":"rack","label":"Focus","samples":[0,1]}
  ]);
  m["shots"][0]["meshes"] = json!([]);
}

#[test]
fn independent_light_and_focus_curves_do_not_need_dummy_grids() -> Result<()> {
  let book = study(lit_paper)?;
  let shot = &book.shots[0];
  let layer = &shot.layers[0];
  assert!(!shot.has_grid());
  assert!(layer.lit_by(0) && !layer.lit_by(1));
  assert!(layer.driven_by(0) && layer.driven_by(1));
  assert_eq!(shot.focus_parameter(), Some("rack"));
  assert_eq!(layer.rgb_gain(shot, 0, &[1., 1.]), [2., 0.5, 1.]);
  assert_eq!(layer.rgb_gain(shot, 1, &[1., 1.]), [0.5, 1.25, 1.]);
  assert_eq!(layer.rgb_gain(shot, 1, &[2., 0.]), [0., 1.5, 1.]);
  assert_eq!(layer.rgb_gain(shot, 0, &[0., 2.]), [1.; 3]);
  assert_eq!(shot.blur(0, &[1., 2.], 160), 0.);
  assert_eq!(shot.blur(1, &[1., 0.5], 80), 5.);
  assert_eq!(shot.blur(1, &[0., 2.], 80), 16.);
  Ok(())
}

#[test]
fn optical_bindings_are_strict_and_old_scenes_keep_their_shape() -> Result<()> {
  for (path, value) in [
    ("/schema_version", json!(1)),
    ("/schema_version", json!(SCENE_VERSIONS.last().unwrap() + 1)),
    ("/focus/parameter", json!("unknown")),
    ("/focus/sigma", json!(33)),
    (
      "/focus",
      json!({"sigma":3,"hold_through":0,"clear_by":1,"parameter":"rack"}),
    ),
    ("/layers/0/lighting/0/rgb", json!([1, -8.01, 0])),
    ("/layers/0/lighting/0/parameter", json!("unbound")),
    (
      "/layers/0/lighting",
      json!([
        {"parameter":"lamp","rgb":[1,0,0]},
        {"parameter":"lamp","rgb":[0,1,0]}
      ]),
    ),
  ] {
    assert!(
      study(|m, s| {
        lit_paper(m, s);
        *s.pointer_mut(path).unwrap() = value;
      })
      .is_err(),
      "{path}"
    );
  }
  assert!(
    study(|m, s| {
      lit_paper(m, s);
      m["shots"][0]["parameters"][1]["samples"] = json!([1, -0.1]);
    })
    .is_err()
  );
  assert!(
    study(|m, s| {
      lit_paper(m, s);
      s["layers"][0]["lighting"] = json!([]);
    })
    .is_err()
  );
  let book = study(|_, s| {
    s["focus"] = json!({"sigma":1,"hold_through":0,"clear_by":1});
  })?;
  let v = serde_json::to_value(&book.shots[0])?;
  assert!(v["layers"][0].get("lighting").is_none());
  assert_eq!(
    v["focus"],
    json!({"sigma":1.,"hold_through":0,"clear_by":1,"soft_by":null})
  );
  Ok(())
}

#[test]
#[ignore = "checks light, alpha and focus in live and pinned Metal renderers"]
fn lighting_preserves_mattes_and_pinned_playback() -> Result<()> {
  let (tmp, file) = study_file(lit_paper)?;
  let root = tmp.path();
  image::RgbaImage::from_fn(20, 40, |x, _| {
    image::Rgba([204, 120, 80, if x < 10 { 128 } else { 255 }])
  })
  .save(root.join("paper.png"))?;
  let book = Book::load(&file)?;
  let shot = &book.shots[0];
  let mut gpu = device::Device::preview(shot)?;
  let mut draw = shot.draw(0);
  let pixel = |f: &crate::render::Frame, x: usize| {
    let i = (45 * f.width as usize + x) * 4;
    <[u8; 4]>::try_from(&f.bgra[i..i + 4]).unwrap()
  };
  let bright = gpu.render_alpha(shot, &draw, true)?;
  for (x, want) in [
    (80, [40, 30, 128, 128]),
    (90, [80, 60, 255, 255]),
    (72, [0; 4]),
  ] {
    let got = pixel(&bright, x);
    assert!(
      got.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 1),
      "{x}: {got:?}"
    );
  }
  draw.strengths[0] = 0.;
  let unlit = gpu.render_alpha(shot, &draw, true)?;
  assert_eq!(pixel(&unlit, 90), [80, 120, 204, 255]);
  assert!(
    bright
      .bgra
      .as_chunks::<4>()
      .0
      .iter()
      .zip(unlit.bgra.as_chunks::<4>().0)
      .all(|(a, b)| a[3] == b[3])
  );
  draw.strengths = vec![0.75, 0.5];
  draw.frame = 1;
  let focus = gpu.render_alpha(shot, &draw, true)?;
  let frozen = shot.freeze(root, Some(&draw))?;
  let dir = crate::scene::assets::directory(root)?;
  let mut pinned = Animator::new(&dir, &frozen, 160)?;
  assert_eq!(pinned.render(34.)?.bgra, focus.bgra);
  let mut warm = Prepared::load(&dir, &frozen, &false.into())?.start(160)?;
  for at in [0., 34., 12., 50.] {
    assert!(warm.render(at)?.bgra == pinned.render(at)?.bgra);
  }
  assert!(Prepared::load(&dir, &frozen, &true.into()).is_err());
  let hit = gpu.pick(shot, &draw, [0.5, 0.5])?;
  draw.strengths[1] = 0.;
  assert_eq!(gpu.pick(shot, &draw, [0.5, 0.5])?, hit);
  assert_ne!(gpu.render_alpha(shot, &draw, true)?.bgra, focus.bgra);
  Ok(())
}
