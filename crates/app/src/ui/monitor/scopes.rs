use super::*;
use review_render::ColorReport;
use std::sync::Arc;

fn percent(count: u32, samples: u32) -> String {
  if count == 0 {
    return "0%".to_owned();
  }
  let ratio = 100. * f64::from(count) / f64::from(samples);
  if ratio < 0.01 {
    "<0.01%".into()
  } else {
    format!("{ratio:.2}%")
  }
}

fn trace(counts: &[u32], samples: u32, color: u32, rect: Rect, window: &mut Window) {
  // All panels use the same log scale. Normalizing to the tallest peak in
  // each image would make the two sides of a comparison hard to read.
  let y = |count: u32| {
    let fraction = count as f32 / samples as f32;
    1. - (fraction * 10000.).ln_1p() / 10001f32.ln()
  };
  let mut curve = PathBuilder::stroke(px(1.2));
  for (i, n) in counts.iter().enumerate() {
    let p = pos(rect, [i as f32 / 255., y(*n)]);
    if i == 0 {
      curve.move_to(p)
    } else {
      curve.line_to(p)
    }
  }
  if let Ok(line) = curve.build() {
    window.paint_path(line, rgba(color));
  }
}

fn plot(report: Arc<ColorReport>) -> impl IntoElement {
  canvas(
    |_, _, _| (),
    move |rect, _, window, _| {
      path(
        window,
        rect,
        [0., 0.25, 0.5, 0.75, 1.].map(|p| ([p, 0.], [p, 1.])),
        0xffffff24,
        1.,
      );
      let h = &report.histogram;
      for (channel, color) in [
        (&h.red, 0xff6f7eaf),
        (&h.green, 0x62e2adab),
        (&h.blue, 0x75aeffe0),
        (&h.luma, 0xffffffad),
      ] {
        trace(channel, report.samples, color, rect, window);
      }
    },
  )
  .w_full()
  .h(px(48.))
}

fn excursion(side: &str, n: u32, total: u32) -> Div {
  mono(
    format!("{side} {}", percent(n, total)),
    if n > 0 { AMBER } else { SOFT },
    10.,
  )
  .flex_none()
}

impl Review {
  pub(super) fn scope_chart(&self, reference: bool) -> Div {
    let mut area = column()
      .w_full()
      .max_w(px(520.))
      .flex_none()
      .h(px(78.))
      .px(px(9.))
      .py_1()
      .justify_center()
      .bg(rgb(BG))
      .rounded(px(4.));
    let reading = self
      .preview
      .image(reference)
      .and_then(|f| f.as_ref().ok())
      .and_then(|f| f.color.as_ref());
    match reading {
      Some(Ok(data)) if self.preview.shown_time(&self.model, reference).is_some() => {
        let legend = row()
          .h(px(20.))
          .flex_none()
          .gap(px(3.))
          .child(strong("R", RED, 10.))
          .child(strong("G", MINT, 10.))
          .child(strong("B", BLUE, 10.))
          .child(strong("Y", TEXT, 10.))
          .child(space())
          .child(excursion("<0", data.below.pixels, data.samples))
          .child(div().w(px(8.)))
          .child(excursion(">1", data.above.pixels, data.samples));
        area = area.child(plot(data.clone())).child(legend);
      }
      Some(Err(message)) => area = area.child(txt(message.clone(), AMBER, 11.)),
      _ => {}
    }
    area
  }
}
