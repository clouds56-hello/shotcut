//! Depth belongs to the authored layer under the taking camera. The
//! observer can orbit, follow or separate the cards without moving it.
use super::*;

pub(in crate::ui) fn signed_z(z: f64) -> String {
  let z = if z.abs() < 0.05 { 0. } else { z };
  if z == 0. {
    "0".to_owned()
  } else {
    format!("{z:+.1}").trim_end_matches(".0").to_owned()
  }
}

impl Review {
  fn scene_point_depth(&self, reference: bool) -> Option<review_core::PointDepth> {
    let trail = self.trails.get(&self.model, &self.preview, reference)?;
    if !trail.marked {
      return None;
    }
    trail.point_depth(&self.preview, reference)
  }

  /// A rotated or deformed layer can cross the focus plane. Report the
  /// marked surface separately from the center, using the visible guide.
  pub(in crate::ui) fn inspector_point(&self) -> Option<Div> {
    let m = &self.model;
    m.motion_point.as_ref()?;
    let depth = if m.observing() {
      if !self.show_paths() {
        return None;
      }
      self.scene_point_depth(false)
    } else if m.picture_point() && m.visible_guides() {
      self
        .preview
        .shown_motion_point(m, false)
        .and_then(|p| p.depth)
    } else {
      return None;
    };
    let Some(depth) = depth else {
      // The path may arrive after the first layout. Keep the same
      // height without borrowing the center or a previous reading.
      let (scene, layer) = m.expanded_layer.as_ref()?;
      if !m
        .visibility
        .mask(self.preview.shown_project(m), scene)
        .visible(layer)
      {
        return None;
      }
      return Some(
        row()
          .h(px(15.))
          .flex_none()
          .child(space())
          .child(mono("Point —", DIM, 10.)),
      );
    };
    let z = signed_z(depth.world_z);
    let blur = if depth.behind_eye() {
      "behind eye".to_string()
    } else {
      format!(
        "{} px",
        crate::ui::resolution::radius_label(depth.blur_radius_px?)
      )
    };
    let help = if depth.behind_eye() {
      format!("Marked point behind the camera · Z {z} before temporary spacing")
    } else {
      format!("Marked point · Z {z} before temporary spacing · Shot blur radius {blur}")
    };
    let line = row()
      .pl(px(4.))
      .h(px(15.))
      .child(mono(format!("Z {z}"), 0x75e4ff, 10.))
      .child(space())
      .child(mono(
        format!("Point {blur}"),
        if depth.behind_eye() { AMBER } else { 0xdba4ff },
        10.,
      ));
    let tag = "pose-point";
    Some(
      self.trace_control(
        tag,
        div()
          .flex_none()
          .child(icons::hinted(line, tag, help.clone()).aria_label(help)),
      ),
    )
  }

  pub(super) fn layer_depth_label(&self, reference: bool, room: f32) -> Option<(Div, f32)> {
    let m = &self.model;
    if room < 40. || !m.observing() || m.expanded_layer.is_none() {
      return None;
    }
    let key = if reference {
      "layer-depth-a"
    } else {
      "layer-depth-b"
    };
    let mut label = row().gap_1().flex_none().max_w(px(room)).overflow_hidden();
    let Some(sample) = self.preview.layer_depth(m, reference) else {
      if m.reference.is_none()
        || self.show_paths()
        || room < 76.
        || !matches!(self.preview.image(reference),Some(Ok(f)) if matches!(f.overlay,Overlay::Scene(..)))
      {
        return None;
      }
      let help = "No visible instance of the selected layer in this picture";
      return Some((
        self.trace_control(
          key,
          div().child(
            icons::hinted(label.child(txt("Not shown", SOFT, 11.)), key, help).aria_label(help),
          ),
        ),
        65.,
      ));
    };
    let marked = self.show_paths() && m.motion_point.is_some();
    let depth = if marked {
      self.scene_point_depth(reference)?
    } else {
      sample.point
    };
    let where_at = if marked {
      "marked point"
    } else {
      "layer center"
    };
    let name = if marked { "Point" } else { "Center" };
    let kind = if sample.spatial { "3D" } else { "2D" };
    let z = format!("Z {}", signed_z(depth.world_z));
    let mut needed = (z.len() as f32 * 6.8 + 2.).max(27.);
    let mut help =
      format!("{kind} scene · World {z} at the {where_at}. Temporary spacing is excluded.");
    let mut blur = None;
    if depth.behind_eye() {
      help.push_str(" This position is behind the camera.");
      blur = Some("Behind eye".to_string());
    } else {
      if let Some(d) = depth.eye_distance {
        help.push_str(&format!(" Axial distance {d:.1}."));
      }
      if let (Some(radius), Some(delta)) = (depth.blur_radius_px, depth.focus_offset) {
        let relation = if delta.abs() < 0.05 {
          "On the focus plane".to_owned()
        } else {
          let direction = if delta < 0. { "in front of" } else { "behind" };
          format!("{:.1} units {direction} the focus plane", delta.abs())
        };
        help.push_str(&format!(
          " {relation}. Blur radius at the {where_at} is {radius:.2} shot pixels."
        ));
        blur = Some(format!(
          "{} px",
          crate::ui::resolution::radius_label(radius)
        ));
      }
    }
    let radius_width = blur
      .as_ref()
      .map_or(0., |label| label.len() as f32 * 6.8 + 20.);
    if marked
      && needed + radius_width > room
      && let Some(value) = &blur
    {
      // Keep all measurements on the same line on short paired monitors.
      let short_z = z.replace(' ', "");
      let short_radius = value.replace(" px", "px");
      let used = (short_z.len() + short_radius.len()) as f32 * 6.1 + 5.;
      if used <= room {
        let tint = if depth.behind_eye() { AMBER } else { 0xdba4ff };
        let values = label
          .child(mono(short_z, 0x75e4ff, 10.).flex_none())
          .child(mono(short_radius, tint, 10.).flex_none());
        let tip = icons::hinted(values, key, help.clone()).aria_label(help);
        return Some((self.trace_control(key, div().flex_none().child(tip)), used));
      }
    }
    if needed + radius_width + 22. <= room {
      label = label.child(txt(kind, SOFT, 10.5).flex_none());
      needed += 22.;
    }
    label = label.child(mono(z, if marked { 0x75e4ff } else { TEXT }, 11.).flex_none());
    if let Some(value) = blur
      && needed + radius_width <= room
    {
      let color = if depth.behind_eye() { AMBER } else { 0xdba4ff };
      label = label.child(Icon::Focus.draw(color, 12.));
      if needed + radius_width + 39. <= room {
        label = label.child(txt(name, SOFT, 10.5).flex_none());
        needed += 39.;
      }
      label = label.child(mono(value, color, 11.).flex_none());
      needed += radius_width;
    }
    let tip = icons::hinted(label, key, help.clone()).aria_label(help);
    Some((
      self.trace_control(key, div().flex_none().child(tip)),
      needed.min(room),
    ))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn use_one_decimal_only_when_needed() {
    assert_eq!(signed_z(1.004), "+1");
    assert_eq!(signed_z(-231.76), "-231.8");
    assert_eq!(signed_z(-0.001), "0");
    assert_eq!(signed_z(84.4), "+84.4");
  }
}
