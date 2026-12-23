use super::*;

fn tile(v: &Value) -> Option<&Value> {
  v["inspector_rows"]["artwork"]
    .as_array()?
    .iter()
    .find(|p| p["id"] == "markers")
}

fn measured(app: &Hidden) -> Result<Value> {
  app.wait(|v| {
    v["ready"] == true
      && v["pending"] == 0
      && tile(v).is_some_and(|r| r["at"] == v["at"] && r["rect"].is_array())
  })
}

#[test]
fn keep_the_whole_plate_while_enlarging_small_inputs_in_the_list() -> Result<()> {
  let (_tmp, project, app) = fixture("frame-artwork", 860, 560)?;
  let initial = app.ready()?;
  // The same asset moves across the canvas, then disappears. Its last
  // mark touches the corner. Opaque black margins also count as artwork.
  for n in 0..5 {
    let image = image::RgbaImage::from_fn(224, 126, |x, y| {
      let inside = match n {
        0 => (16..36).contains(&x) && (12..30).contains(&y),
        1 => (177..197).contains(&x) && (84..102).contains(&y),
        4 => x < 4 && y >= 122,
        _ => false,
      };
      if inside {
        image::Rgba([255u8, 125, 42, 255])
      } else if n == 3 {
        image::Rgba([0, 0, 0, 255])
      } else {
        image::Rgba([0, 0, 0, 0])
      }
    });
    image.save(project.join(format!("marker_{:04}.png", n + 1)))?;
  }
  let imported=app.send(json!({"op":"import","token":initial["token"],"items":[
      {"id":"markers","name":"Edge marks","path":"marker_0001.png","frames":{"count":5,"frame_duration":Time::millis(500)}}
  ]}))?;
  app.wait(|v| v["token"] == imported["token"])?;
  app.send(json!({"op":"select_source","id":"markers","at":Time::ZERO}))?;
  app.ready()?;
  let docs = documents(&project)?;
  let original = app.capture("whole")?;
  app.send(json!({"op":"frame_inputs","open":true}))?;
  let first = measured(&app)?;
  assert_eq!(tile(&first).unwrap()["rect"], json!([16, 12, 36, 30]));
  let detail = app.capture("enlarged")?;
  let link = &first["inspector_rows"]["links"]["frame-input-0"];
  let [x, y]: [f32; 2] = serde_json::from_value(link.clone())?;
  let (x, y) = (x as u32, y as u32);
  let orange = |frame: &image::RgbImage, u, v| {
    let [r, g, b] = frame.get_pixel(u, v).0;
    r > 212 && g < 170 && b < 95
  };
  assert!(orange(&detail, x, y) && orange(&detail, x + 6, y) && orange(&detail, x + 6, y + 5));
  // The visible sample in the monitor remains in the same place.
  for y in 126..268 {
    for x in 213..616 {
      assert_eq!(original.get_pixel(x, y), detail.get_pixel(x, y));
    }
  }
  for (n, expected, label) in [
    (1, json!([177, 84, 197, 102]), "moved"),
    (2, json!([]), "empty"),
    (3, json!([0, 0, 224, 126]), "black"),
  ] {
    app.send(seek(n, 2))?;
    let step = measured(&app)?;
    // Linear filtering can leave a nonzero fringe in the adjacent pixel.
    let actual = &tile(&step).unwrap()["rect"];
    let bounds = actual.as_array().unwrap();
    assert_eq!(bounds.len(), expected.as_array().unwrap().len());
    for (index, edge) in bounds.iter().enumerate() {
      let delta = edge.as_i64().unwrap() - expected[index].as_i64().unwrap();
      assert!(if index < 2 {
        (-1..=0).contains(&delta)
      } else {
        (0..=1).contains(&delta)
      });
    }
    assert_eq!(step["source"], "markers");
    app.capture(label)?;
  }
  app.send(seek(2, 1))?;
  measured(&app)?;
  let corner = app.capture("corner")?;
  let visible = (x - 19..x + 20)
    .flat_map(|u| (y - 11..y + 12).map(move |v| (u, v)))
    .filter(|&(u, v)| orange(&corner, u, v))
    .count();
  assert!(visible >= 4, "the magnifier covered an edge mark");
  app.send(seek(0, 1))?;
  let repeat = measured(&app)?;
  assert_eq!(tile(&first), tile(&repeat));
  assert_eq!(repeat["token"], imported["token"]);
  assert_eq!(documents(&project)?, docs);
  app.quit()
}
