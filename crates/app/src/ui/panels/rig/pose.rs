//! Keep each coordinate on one line through animation and constraint solving.
//! The row set depends on the kind of layer, never on the current sample.
use super::*;
use review_core::{ControlSample, Property};

const MAX_VALUE_CHARS: usize = 7;

// Leave room for a sign on a compact monitor. The tooltip retains the
// unrounded inputs, including scale factors on tiny imported geometry.
fn number(value: f64, precision: usize) -> String {
  let v = if value == 0. { 0. } else { value };
  let abs = v.abs();
  if v == 0. || (0.001..1e7).contains(&abs) {
    let digits = if v != 0. && abs < 0.1 { 3 } else { precision };
    let normal = format!("{v:.digits$}");
    if normal.len() <= MAX_VALUE_CHARS {
      return normal;
    }
    let whole = format!("{v:.0}");
    if whole.len() <= MAX_VALUE_CHARS {
      return whole;
    }
  }
  let scientific = format!("{v:.1e}");
  if scientific.len() <= MAX_VALUE_CHARS {
    scientific
  } else {
    format!("{v:.0e}")
  }
}

/// A single driven axis has a meaningful physical readout. Keep a mixed
/// control in its normalized range so no one part stands in for the rest.
pub(super) fn single_axis(control: &ControlSample) -> Option<(Property, f64)> {
  let mut axes = control
    .pose_targets
    .values()
    .flat_map(|target| target.channels());
  let (axis, amount) = axes.next()?;
  axes
    .next()
    .is_none()
    .then_some((axis, amount * control.strength))
}

pub(super) fn delta(axis: Property, v: f64) -> String {
  let unit = match axis {
    Property::Rotation | Property::Pitch | Property::Yaw => "°",
    _ => "",
  };
  format!("{}{unit}", number(v, 1))
}

fn field_name(name: &'static str) -> Div {
  txt(name, SOFT, 10.5).w(px(41.)).flex_none()
}

fn cell(text: Div) -> Div {
  row().flex_1().justify_end().child(text)
}

fn heading() -> Div {
  let help = "Base is the saved transform. Motion adds animation, bindings and controls. \
              Scene includes the parent and constraints. Highlights mark changes \
              from the column on the left.";
  let head = row()
    .h(px(19.))
    .child(field_name("Pose"))
    .child(cell(strong("Base", SOFT, 10.5)))
    .child(cell(strong("Motion", BLUE, 10.5)))
    .child(cell(strong("Scene", MINT, 10.5)));
  div().child(icons::hinted(head, "pose-heading", help).aria_label(help))
}

fn reading(label: &'static str, title: &'static str, values: [f64; 3], digits: usize) -> Div {
  let help = format!(
    "{title}\nBase {}\nMotion {}\nScene {}",
    values[0], values[1], values[2]
  );
  let [base, motion, scene] = values.map(|v| number(v, digits));
  let animated = motion != base;
  let resolved = scene != motion;
  let mut line = row()
    .w_full()
    .h(px(16.))
    .rounded(px(3.))
    .hover(|s| s.bg(rgb(HOVER)))
    .child(field_name(label));
  for (value, normal, highlight) in [
    (base, SOFT, None),
    (motion, SOFT, animated.then_some(BLUE)),
    (scene, TEXT, resolved.then_some(MINT)),
  ] {
    let content = mono(value, highlight.unwrap_or(normal), 10.5).when(highlight.is_some(), |el| {
      el.font_weight(FontWeight::SEMIBOLD)
    });
    line = line.child(cell(content));
  }
  div()
    .w_full()
    .flex_none()
    .child(icons::hinted(line, title, help.clone()).aria_label(help))
}

impl Review {
  pub(super) fn pose_table(&self, layer: &LayerPose, spatial: Option<&Object>) -> Div {
    let transforms = [&layer.authored, &layer.animated, &layer.world];
    let axis =
      |label, name, read: fn(&Transform) -> f64| reading(label, name, transforms.map(read), 1);
    let scale =
      |label, name, read: fn(&Transform) -> f64| reading(label, name, transforms.map(read), 2);
    let mut table = column()
      .flex_none()
      .child(heading())
      .child(self.trace_control("pose-x", axis("X", "Layer center · X", |v| v.x)))
      .child(axis("Y", "Layer center · Y", |v| v.y))
      .child(self.trace_control(
        "pose-z",
        axis("Z", "Layer center · Z before temporary spacing", |v| v.z),
      ));
    let solid = matches!(
      spatial,
      Some(Object::Geometry(g)) if !matches!(g.as_ref(), review_core::Geometry::Panel)
    );
    let nested = spatial.is_some_and(|obj| obj.stage().is_some());
    table = if solid {
      table
        .child(scale("X scale", "Model X multiplier", |v| v.width))
        .child(scale("Y scale", "Model Y multiplier", |v| v.height))
    } else {
      table
        .child(axis(
          "Width",
          if nested {
            "Child frame width"
          } else {
            "Layer width"
          },
          |v| v.width,
        ))
        .child(axis(
          "Height",
          if nested {
            "Child frame height"
          } else {
            "Layer height"
          },
          |v| v.height,
        ))
    };
    if nested || solid {
      let name = if nested {
        "Child scene Z multiplier"
      } else {
        "Model Z multiplier"
      };
      table = table.child(self.trace_control("pose-z-scale", scale("Z scale", name, |v| v.depth)));
    }
    table = table.child(axis("Angle °", "Rotation around Z in degrees", |v| {
      v.rotation
    }));
    if spatial.is_some() {
      table = table
        .child(axis("Yaw °", "Rotation around Y in degrees", |v| v.yaw))
        .child(axis("Pitch °", "Rotation around X in degrees", |v| {
          v.pitch
        }));
    }
    table
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_turn_reports_the_weighted_angle_and_a_mixed_control_keeps_its_input() {
    let mut sample = ControlSample {
      id: "turn".parse().unwrap(),
      name: "Turn".into(),
      range: review_core::ControlRange { min: -1., max: 1. },
      authored: 0.,
      value: -0.25,
      strength: 0.5,
      weight: -0.125,
      custom: None,
      pose_targets: [(
        "arm".parse().unwrap(),
        review_core::PoseTarget {
          yaw: 180.,
          ..Default::default()
        },
      )]
      .into(),
    };
    let (axis, per_input) = single_axis(&sample).unwrap();
    assert_eq!(delta(axis, sample.value * per_input), "-22.5°");
    assert_eq!(delta(Property::X, 53.), "53.0");
    sample.pose_targets.values_mut().next().unwrap().z = 1.;
    assert!(single_axis(&sample).is_none());
  }

  #[test]
  fn keep_signs_and_small_scales_in_the_narrowest_value_column() {
    assert_eq!(number(-0., 1), "0.0");
    assert_eq!(number(-0.032, 1), "-0.032");
    assert_eq!(number(-2067.2, 1), "-2067.2");
    assert_eq!(number(1., 2), "1.00");
    for magnitude in [-300, -20, -6, -3, -1, 0, 1, 4, 5, 6, 7, 12, 120] {
      for sign in [-1., 1.] {
        let value = sign * 1.26 * 10_f64.powi(magnitude);
        let shown = number(value, 2);
        assert!(shown.len() <= MAX_VALUE_CHARS, "{shown}");
        assert_eq!(shown.parse::<f64>().unwrap().signum(), sign);
      }
    }
  }
}
