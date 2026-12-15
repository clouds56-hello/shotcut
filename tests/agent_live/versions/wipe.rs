use super::*;
use image::RgbImage;

fn click(control: &str) -> Value {
  json!({"op":"test_monitor","control":control})
}

// Compare each pixel against independent full-frame viewer captures. A
// stretched half-frame can have the right grade but the wrong coordinates.
struct Pictures {
  color: RgbImage,
  mono: RgbImage,
  left: u32,
  right: u32,
  top: u32,
  bottom: u32,
}

impl Pictures {
  fn capture(v: &mut Viewer) -> Self {
    let show = |side| json!({"op":"edit","action":"switch","side":side,"layout":"single"});
    v.change(show("a"));
    let color = v.capture();
    v.change(show("b"));
    let mono = v.capture();
    let play = play_button_y(v, &mono);
    let (mut left, mut top) = color.dimensions();
    let (mut right, mut bottom) = (0, 0);
    for y in 75..play - 17 {
      for x in 0..color.width() {
        let [r, g, b] = color.get_pixel(x, y).0;
        let [k, l, m] = mono.get_pixel(x, y).0;
        if r.max(g).max(b) - r.min(g).min(b) > 50 && k.max(l).max(m) - k.min(l).min(m) < 4 {
          left = left.min(x);
          right = right.max(x);
          top = top.min(y);
          bottom = bottom.max(y);
        }
      }
    }
    assert!(
      right > left + 140 && bottom > top + 90,
      "No comparison image: {left},{top} to {right},{bottom}"
    );
    Self {
      color,
      mono,
      left,
      right,
      top,
      bottom,
    }
  }

  fn check(&self, v: &Viewer) {
    let now = v.capture();
    assert_eq!(v.state["version_view"]["layout"], "wipe");
    assert_eq!(v.state["version_view"]["dragging"], false);
    let wipe = &v.state["edit"]["comparison"]["wipe"];
    let pos = wipe["position"].as_f64().unwrap();
    let reversed = wipe["reversed"].as_bool().unwrap();
    let vertical = wipe["axis"] == "vertical";
    let edge = if vertical {
      self.left as f64 + pos * f64::from(self.right - self.left)
    } else {
      self.top as f64 + pos * f64::from(self.bottom - self.top)
    };
    let mut tested = [0, 0];
    let mut missed = [0, 0];
    for y in self.top + 32..self.bottom - 32 {
      for x in self.left + 12..self.right - 12 {
        let distance = f64::from(if vertical { x } else { y }) - edge;
        if distance.abs() < 15. {
          continue;
        }
        let a = self.color.get_pixel(x, y).0;
        let b = self.mono.get_pixel(x, y).0;
        if (0..3).all(|i| a[i].abs_diff(b[i]) < 35) {
          continue;
        }
        let side = usize::from((distance > 0.) ^ reversed);
        let expected = [a, b][side];
        let actual = now.get_pixel(x, y).0;
        tested[side] += 1;
        missed[side] += i32::from((0..3).any(|i| expected[i].abs_diff(actual[i]) > 3));
      }
    }
    for side in 0..2 {
      assert!(
        tested[side] > 350 && missed[side] * 100 < tested[side],
        "Incorrect wipe {wipe}, edge {edge}, tested {tested:?}, mismatches {missed:?}"
      );
    }
  }
}

#[test]
#[ignore = "measures clipped pixels and dispatches real pointer input in the hidden monitor"]
fn wipe_preserves_the_projection_when_dragging_swapping_and_magnifying() {
  let (_dir, mut v) = setup();
  v.change(
    json!({"op":"shot","action":"patch","shot_id":"intro","patch":{"color":{"saturation":-1}}}),
  );
  compare(&mut v);
  v.change(json!({"op":"view","media_pool":false,"inspector":false}));
  v.change(json!({"op":"seek","tape_ms":200}));
  let picture = Pictures::capture(&mut v);
  v.change(click("key-version-wipe"));
  picture.check(&v);
  let drag = |control, drag_px| json!({"op":"test_monitor","control":control,"drag_px":drag_px});
  v.change(drag("wipe-divider", 29));
  let moved = v.state["edit"]["comparison"]["wipe"].clone();
  let dx = (moved["position"].as_f64().unwrap() - 0.5) * f64::from(picture.right - picture.left);
  assert!((dx - 29.).abs() < 1.5, "Wipe used the letterbox bars: {dx}");
  picture.check(&v);
  v.change(drag("cancel-wipe-drag", -41));
  assert_eq!(v.state["edit"]["comparison"]["wipe"], moved);
  v.change(click("wipe-side-a"));
  assert_eq!(v.state["edit"]["comparison"]["side"], "a");
  picture.check(&v);
  v.change(click("wipe-reverse"));
  assert_eq!(v.state["edit"]["comparison"]["side"], "a");
  picture.check(&v);
  v.change(click("wipe-horizontal"));
  v.change(click("wipe-reset"));
  assert_eq!(v.state["edit"]["comparison"]["wipe"]["position"], 0.5);
  v.change(drag("wipe-divider", -12));
  let dy = (v.state["edit"]["comparison"]["wipe"]["position"]
    .as_f64()
    .unwrap()
    - 0.5)
    * f64::from(picture.bottom - picture.top);
  assert!((dy + 12.).abs() < 1.5);
  picture.check(&v);
  v.change(json!({"op":"view","viewer_zoom":2.5,"viewer_center":[0.35,0.71]}));
  let zoom = Pictures::capture(&mut v);
  v.change(click("wipe-vertical"));
  zoom.check(&v);
  v.change(click("wipe-horizontal"));
  zoom.check(&v);
  v.change(click("key-version-wipe"));
  assert_eq!(v.state["edit"]["comparison"]["layout"], "split");
  assert_eq!(v.state["tape_ms"], 200);
  assert_eq!(v.state["playing"], false);
}
