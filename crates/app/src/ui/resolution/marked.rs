//! Compare the optical radius on the taking frame and on the picture
//! already rendered for review. Display zoom never increases that detail.
use super::*;

pub(in crate::ui) fn radius_label(radius: f64) -> String {
  if radius == 0. {
    "0".to_owned()
  } else if radius < 0.01 {
    "<0.01".to_owned()
  } else if radius < 1. {
    format!("{radius:.2}")
  } else {
    format!("{radius:.1}")
  }
}

fn scale_label(scale: f64) -> String {
  if scale > 0. && scale < 0.01 {
    "<1%".into()
  } else if (0.995..1.).contains(&scale) {
    "<100%".into()
  } else {
    format!("{:.0}%", scale * 100.)
  }
}

fn cells(side: &str, values: [String; 3], tint: u32, heading: bool) -> Div {
  let mut line = row()
    .h(px(19.))
    .w_full()
    .child(div().w(px(15.)).child(strong(side.to_owned(), tint, 11.)));
  for (value, w) in values.into_iter().zip([79., 48., 66.]) {
    let text = if heading {
      txt(value, SOFT, 10.5)
    } else {
      mono(value, TEXT, 11.)
    };
    line = line.child(row().w(px(w)).justify_end().child(text));
  }
  line
}

impl Review {
  fn point_sampling_row(&self, reference: bool) -> Div {
    let (side, tint, key) = if reference {
      ("A", BLUE, "point-sampling-a")
    } else if self.model.reference.is_some() {
      ("B", MINT, "point-sampling-b")
    } else {
      ("", MINT, "point-sampling-b")
    };
    let shown = self.preview.point_sampling(&self.model, reference);
    let values = match shown {
      None => ["—".into(), "—".into(), "—".into()],
      Some(p) => {
        // The compact reading uses the less detailed axis. The API
        // retains both exact values for an odd-sized letterbox.
        let min = |[x, y]: [f64; 2]| x.min(y);
        let radius = |v: Option<f64>| v.map(radius_label).unwrap_or_else(|| "—".into());
        [
          scale_label(min(p.pixel_scale)),
          radius(p.shot_radius_px),
          radius(p.preview_radius_px.map(min)),
        ]
      }
    };
    let label = format!(
      "{} · Render scale {} · Shot blur radius {} · Preview blur radius {}",
      if side.is_empty() {
        "Marked point"
      } else {
        side
      },
      values[0],
      values[1],
      values[2]
    );
    self.trace_control(
      key,
      div()
        .w_full()
        .child(cells(side, values, tint, false).id(key).aria_label(label)),
    )
  }

  pub(super) fn point_sampling_panel(&self) -> Div {
    let pair = self.model.reference.is_some();
    column()
      .w_full()
      .px_2()
      .pt_1()
      .pb_1()
      .bg(rgb(PANEL))
      .rounded(px(5.))
      .child(
        row()
          .h(px(20.))
          .child(strong("Marked point", TEXT, 11.5))
          .child(space())
          .child(txt("Blur radius · px", SOFT, 10.5)),
      )
      .child(cells(
        "",
        ["Render scale".into(), "Shot".into(), "Preview".into()],
        SOFT,
        true,
      ))
      .when(pair, |panel| panel.child(self.point_sampling_row(true)))
      .child(self.point_sampling_row(false))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn distinguish_tiny_radii_and_subsampled_frames() {
    assert_eq!(radius_label(0.), "0");
    assert_eq!(radius_label(0.004), "<0.01");
    assert_eq!(radius_label(0.037), "0.04");
    assert_eq!(radius_label(0.509), "0.51");
    assert_eq!(radius_label(3.732), "3.7");
    assert_eq!(scale_label(800. / 1920.), "42%");
    assert_eq!(scale_label(0.9996), "<100%");
    assert_eq!(scale_label(1.), "100%");
  }
}
