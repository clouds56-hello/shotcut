use super::*;

fn contains(view: &Value, key: &str, row: u64) {
  let span = &view[key];
  let first = span["first"].as_u64().unwrap();
  let last = span["last"].as_u64().unwrap();
  assert!((first..=last).contains(&row), "{row} is outside {span}");
}

#[test]
#[ignore = "resizes both thumbnail grids in an offscreen project"]
fn grid_columns_are_independent_of_lists_source_marks_and_edit_position() {
  let (_dir, root) = folder();
  let originals = project_fixtures(&root);
  let mut v = Viewer::launch_with(&root, &["--project", "project.json"]);
  let caps = v.call(json!({"op":"capabilities"}));
  assert_eq!(caps["data"]["grid_column_range"], json!([0, 6]));
  v.reject(json!({"op":"view","file_grid_columns":2}));
  v.reject(json!({"op":"view","library_grid_columns":2}));
  let sequence = json!({"op":"project","action":"open","sequence_id":"first"});
  v.change(sequence.clone());
  v.change(json!({"op":"seek","shot_id":"second-shot-id","source_ms":1640}));
  let timeline = v.timeline();
  let at = v.state["tape_ms"].clone();
  v.change(json!({"op":"view","media_pool":true,"inspector":false,"media_pool_width":350,"library_mode":"grid","library_grid_columns":1}));
  assert_eq!(v.state["view"]["library_columns"], 1);
  contains(&v.state["view"], "library_rows", 3);
  let before = v.watch_cursor();
  v.reject(json!({"op":"view","library_grid_columns":7,"library_mode":"list"}));
  v.change(json!({"op":"view","library_grid_columns":6}));
  assert_eq!(v.state["view"]["library_grid_columns"], 6);
  assert_eq!(v.state["view"]["library_columns"], 3);
  assert_eq!(v.state["view"]["grid_max_columns"], 3);
  let after = v.watch_cursor();
  assert_ne!(before["view"], after["view"]);
  for topic in ["playback", "timeline", "edit"] {
    assert_eq!(before[topic], after[topic]);
  }
  v.change(json!({"op":"view","library_mode":"index"}));
  assert!(v.state["view"]["library_rows"].is_null());
  v.change(json!({"op":"view","library_mode":"grid","media_pool_width":560}));
  assert_eq!(v.state["view"]["library_columns"], 6);
  v.change(json!({"op":"files","action":"match"}));
  v.change(json!({"op":"marks","action":"set","start_ms":700,"end_ms":1820}));
  v.change(json!({"op":"view","media_pool":true,"file_mode":"grid","media_pool_width":292,"file_tape":true}));
  let source = v.state.clone();
  assert_eq!(source["view"]["file_grid_columns"], 0);
  assert_eq!(source["view"]["file_columns"], 2);
  v.reject(json!({"op":"view","file_grid_columns":-1}));
  v.reject(json!({"op":"view","library_grid_columns":1}));
  v.change(json!({"op":"view","file_grid_columns":5}));
  assert_eq!(v.state["view"]["file_columns"], 3);
  v.change(json!({"op":"view","inspector":false,"media_pool_width":558}));
  assert_eq!(v.state["view"]["file_columns"], 5);
  v.change(json!({"op":"view","file_mode":"list"}));
  assert_eq!(v.state["view"]["file_columns"], 1);
  assert_eq!(v.state["view"]["file_grid_columns"], 5);
  v.change(json!({"op":"view","file_mode":"grid","file_grid_columns":1}));
  assert_eq!(v.state["view"]["file_list_columns"], json!([]));
  contains(&v.state["view"], "file_rows", 1);
  assert_eq!(source["files"]["tape"], v.state["files"]["tape"]);
  assert_eq!(source["files"]["origin"], v.state["files"]["origin"]);
  assert_eq!(source["source_ms"], v.state["source_ms"]);
  assert_eq!(source["range"], v.state["range"]);
  v.change(sequence);
  assert_eq!(v.state["view"]["library_grid_columns"], 6);
  assert_eq!(v.state["tape_ms"], at);
  assert_eq!(v.timeline(), timeline);
  for (path, data) in originals {
    assert_eq!(fs::read(path).unwrap(), data);
  }
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "drags native thumbnail sliders on a hidden test scene"]
fn grid_slider_keeps_the_visible_selection_or_the_manually_scrolled_location() {
  let (_dir, root) = folder();
  project_fixtures(&root);
  for i in 0..50 {
    fs::copy(
      root.join("media/sample.mp4"),
      root.join(format!("media/take-{i:02}.mp4")),
    )
    .unwrap();
  }
  let mut v = Viewer::launch_with(&root, &["--project", "project.json"]);
  let large = json!({"op":"test_grid_slider","start":0.55,"end":1.0});
  let small = json!({"op":"test_grid_slider","start":0.9,"end":0.0});
  let reset = json!({"op":"test_grid_slider","start":0.4,"reset":true});
  v.change(json!({"op":"files","action":"open","source_file":"take-26.mp4","source_ms":880}));
  v.change(json!({"op":"view","media_pool":true,"file_mode":"list","media_pool_width":292,"inspector":false}));
  v.reject(large.clone());
  v.change(json!({"op":"view","file_mode":"grid"}));
  v.reject(json!({"op":"test_grid_slider","start":1.2}));
  v.change(json!({"op":"files","action":"reveal"}));
  let row = v.state["files"]["row"].as_u64().unwrap();
  v.change(large.clone());
  contains(&v.state["view"], "file_rows", row);
  assert_eq!(v.state["view"]["file_columns"], 1);
  v.change(small.clone());
  assert_eq!(v.state["view"]["file_grid_columns"], 3);
  v.change(json!({"op":"files","action":"reveal","source_file":"take-01.mp4"}));
  let first = v.state["view"]["file_rows"]["first"].as_u64().unwrap();
  assert_eq!(first, 1);
  v.change(large.clone());
  contains(&v.state["view"], "file_rows", first);
  v.change(reset.clone());
  assert_eq!(v.state["view"]["file_grid_columns"], 0);
  assert_eq!(v.state["view"]["file_columns"], 2);
  assert_eq!(v.state["source_ms"], 880);
  assert_eq!(v.state["files"]["row"], row);

  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(json!({"op":"view","library_mode":"grid","media_pool":true,"media_pool_width":440,"inspector":false}));
  let at = v.state["tape_ms"].clone();
  v.change(large);
  assert_eq!(v.state["view"]["library_columns"], 1);
  v.change(small);
  assert_eq!(v.state["view"]["library_grid_columns"], 4);
  v.change(reset);
  assert_eq!(v.state["view"]["library_grid_columns"], 0);
  assert_eq!(v.state["tape_ms"], at);
  assert_eq!(v.state["window_active"], false);
  assert_eq!(v.state["window_visible"], false);
}

#[cfg(feature = "visual-tests")]
fn pattern_grid(root: &Path, pattern: &str) -> Viewer {
  fixtures(root);
  let ffmpeg = env::var_os("CLIP_REVIEW_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
  let status = Command::new(ffmpeg)
    .args([
      "-nostdin",
      "-v",
      "error",
      "-f",
      "lavfi",
      "-i",
      pattern,
      "-an",
      "-c:v",
      "libx264",
      "-preset",
      "ultrafast",
      "-crf",
      "12",
    ])
    .arg(root.join("media/pattern.mp4"))
    .status()
    .unwrap();
  assert!(status.success());
  let mut viewer = Viewer::launch(root);
  viewer.change(json!({"op":"files","action":"open","source_file":"pattern.mp4","source_ms":1000}));
  viewer.change(json!({"op":"files","action":"filter","query":"pattern"}));
  viewer
}

#[cfg(feature = "visual-tests")]
fn grid_image(viewer: &mut Viewer, root: &Path, columns: u32) -> (image::RgbImage, u32) {
  viewer.change(json!({"op":"view","media_pool":true,"inspector":false,
    "file_mode":"grid","file_grid_columns":columns,"media_pool_width":560}));
  let reply = viewer.call(json!({"op":"window_frame"}));
  assert_eq!(reply["data"]["previews_pending"], false);
  let image = image::open(
    root
      .join("clips/.clip-review/ui-checks")
      .join(reply["data"]["file"].as_str().unwrap()),
  )
  .unwrap()
  .into_rgb8();
  let width = viewer.state["view"]["panel_widths"]["media_pool"]
    .as_u64()
    .unwrap() as u32;
  (image, width)
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks all four edges of a synthetic portrait recording in a hidden scene"]
fn grid_fits_portrait_posters_inside_their_tiles_after_a_size_change() {
  let (_dir, root) = folder();
  // A centered crop loses red and blue. Stretching instead of fitting
  // fills the sides of the cell with green.
  let mut viewer = pattern_grid(
    &root,
    concat!(
      "color=c=0x00ff00:s=360x640:r=25:d=2,",
      "drawbox=x=0:y=0:w=iw:h=128:c=red:t=fill,",
      "drawbox=x=0:y=512:w=iw:h=128:c=blue:t=fill"
    ),
  );
  assert_eq!(viewer.state["files"]["dimensions"], json!([360, 640]));
  for columns in [3, 1, 2] {
    let (image, width) = grid_image(&mut viewer, &root, columns);
    let tile = (width - 1) / columns;
    let center = tile / 2;
    let color = |x, y, c: usize| {
      let pixel = image.get_pixel(x, y).0;
      pixel[c] > 185 && pixel[(c + 1) % 3] < 65 && pixel[(c + 2) % 3] < 65
    };
    let bands = [0, 1, 2].map(|channel| {
      (0..image.height())
        .filter(|&y| color(center, y, channel))
        .collect::<Vec<_>>()
    });
    for (channel, band) in bands.iter().enumerate() {
      assert!(
        band.len() > tile as usize / 14,
        "missing band {channel} at {columns} columns"
      );
    }
    assert!(bands[0].last() < bands[1].first() && bands[1].last() < bands[2].first());
    let middle = bands[1][bands[1].len() / 2];
    let green_width = (0..tile).filter(|&x| color(x, middle, 1)).count() as f32;
    let height = (bands[2].last().unwrap() - bands[0].first().unwrap() + 1) as f32;
    assert!(
      (green_width / height - 9. / 16.).abs() < 0.05,
      "distorted {green_width} × {height}"
    );
    assert!(!color(tile / 4, middle, 1) && !color(tile * 3 / 4, middle, 1));
  }
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks the detail rendered by an enlarged offscreen thumbnail"]
fn grid_upgrades_a_small_poster_to_resolve_fine_lines() {
  let (_dir, root) = folder();
  // 320 alternating stripes exceed the horizontal resolution of a small
  // poster. Enlarging the cached pixels alone cannot reproduce them.
  let mut viewer = pattern_grid(
    &root,
    "nullsrc=size=640x360:rate=25:duration=2,geq=lum='if(lt(mod(X,4),2),235,16)':cb=128:cr=128",
  );
  let transitions = |(image, width): (image::RgbImage, u32)| {
    (0..image.height())
      .step_by(8)
      .map(|y| {
        let white = |x| image.get_pixel(x, y)[0] >= 128;
        (14..width - 14)
          .filter(|&x| white(x) != white(x - 1))
          .count()
      })
      .max()
      .unwrap()
  };
  let small = transitions(grid_image(&mut viewer, &root, 3));
  let large = transitions(grid_image(&mut viewer, &root, 1));
  assert!(small < 240, "unexpected small pattern {small}");
  assert!(large > 270, "only {large} contrast changes after enlarging");
}
