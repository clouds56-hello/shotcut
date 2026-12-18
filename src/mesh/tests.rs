use super::*;
use serde_json::{Value, json};

fn study(change: impl FnOnce(&mut Value, &mut Value)) -> Result<Book> {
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
  Book::load(&file)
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
