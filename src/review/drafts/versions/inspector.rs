//! Inspect the frames selected by the same correspondence as the two monitors.
//! The background working tab may already contain a newer edit.
use super::*;
use crate::compositor::Camera;
use crate::timing::{TransitionCurve, TransitionKind};
use serde::Serialize;

#[derive(Serialize)]
struct Values<'a> {
  shot_id: &'a str,
  tape_ms: u64,
  all_hidden: bool,
  source_ms: u64,
  duration_ms: u64,
  rate: f64,
  camera: Camera,
  exposure: f64,
  opacity: f64,
  transition: Option<Blend>,
}

#[derive(Serialize)]
struct Blend {
  kind: TransitionKind,
  duration_ms: u64,
  curve: TransitionCurve,
  progress: f64,
  video_progress: f64,
}

#[derive(Serialize)]
pub(in crate::review) struct Comparison<'a> {
  a: Option<Values<'a>>,
  b: Option<Values<'a>>,
}

impl Review {
  pub(in crate::review) fn comparison_readout(&self) -> Option<Comparison<'_>> {
    let session = self.versions.as_ref()?;
    let active = self.version_frame();
    let read = |side| {
      let frame = session.picture(active, side).ok()?;
      let tape = session.tape(&self.tape, side);
      let timing = tape.timing();
      let time = frame.time.min(timing.duration_ms().checked_sub(1)?);
      let sample = timing.sample(time as f64);
      let point = frame.view.point(sample);
      let row = point.row;
      let start = timing.start_ms(row);
      let key = tape.shot_key(row);
      let clip = &self.library.clips[tape.placements.source(key)];
      let shot_id = tape.shot_name(&self.library.clips, key);
      let layer = tape.recipe.program_layer(shot_id, timing, point, time);
      Some(Values {
        shot_id,
        tape_ms: frame.time,
        all_hidden: session.all_hidden(&self.tape, side, frame),
        source_ms: timing.source_ms(row, time),
        duration_ms: timing.end_ms(row) - start,
        rate: timing.rate_at(row, time as f64),
        camera: layer.camera.constrained(studio::source_aspect(clip)),
        exposure: layer.grade.color.exposure,
        opacity: layer.opacity,
        transition: sample.second.map(|_| Blend {
          kind: sample.kind,
          duration_ms: timing.outgoing(sample.first.row).duration_ms,
          curve: sample.curve,
          progress: sample.progress,
          video_progress: sample.video_progress(),
        }),
      })
    };
    Some(Comparison {
      a: read(Side::A),
      b: read(Side::B),
    })
  }

  pub(in crate::review) fn comparison_table(&self, cx: &Context<Self>) -> Option<Div> {
    let session = self.versions.as_ref()?;
    let values = self.comparison_readout()?;
    let heading = |side: Side| {
      let name = session.pair.label(self, side, true);
      format!("{}  {name}", side.label())
    };
    let row = |label, display: &dyn Fn(&Values) -> String| {
      let cell = |v: &Option<Values>| v.as_ref().map_or_else(|| "—".into(), display);
      let a = cell(&values.a);
      let b = cell(&values.b);
      let changed = a != b && values.a.is_some() && values.b.is_some();
      columns(label, a, b, changed)
    };
    let blend = |label, display: fn(&Blend) -> String| {
      row(label, &|v| {
        v.transition.as_ref().map_or_else(|| "—".into(), display)
      })
    };
    let in_transition = [&values.a, &values.b]
      .into_iter()
      .flatten()
      .any(|v| v.transition.is_some());
    Some(
      div()
        .pb_1()
        .child(columns("Frame", heading(Side::A), heading(Side::B), true))
        .children(self.comparison_summary(cx))
        .children([
          row("Shot", &|v| v.shot_id.into()),
          row("Timeline", &|v| format_time(v.tape_ms)),
          row("Source", &|v| format_time(v.source_ms)),
        ])
        .when(in_transition, |d| {
          d.children([
            blend("Transition", |b| format!("{:?}", b.kind)),
            blend("Curve", |b| b.curve.description()),
            blend("Elapsed", |b| format!("{:.1}%", b.progress * 100.)),
            blend("Video", |b| format!("{:.1}%", b.video_progress * 100.)),
            blend("Duration", |b| format!("{} ms", b.duration_ms)),
          ])
        })
        .children([
          row("Length", &|v| format_time(v.duration_ms)),
          row("Speed", &|v| studio::speed_label(v.rate)),
          row("Zoom", &|v| format!("{:.3}×", v.camera.zoom)),
          row("Center X", &|v| format!("{:.1}%", v.camera.center_x * 100.)),
          row("Center Y", &|v| format!("{:.1}%", v.camera.center_y * 100.)),
          row("Roll", &|v| format!("{:+.2}°", v.camera.roll_deg)),
          row("Exposure", &|v| format!("{:+.3}", v.exposure)),
          row("Opacity", &|v| format!("{:.1}%", v.opacity * 100.)),
        ]),
    )
  }
}

fn columns(label: &'static str, a: String, b: String, accent: bool) -> Div {
  let cell = |side: Side, text: String| {
    div()
      .flex_1()
      .min_w(px(0.))
      .truncate()
      .text_ellipsis_middle()
      .text_color(rgb(if accent { side.color() } else { TEXT }))
      .when(accent, |v| v.font_weight(gpui::FontWeight::SEMIBOLD))
      .child(text)
  };
  div()
    .flex()
    .items_center()
    .gap_1()
    .h(px(22.))
    .border_t_1()
    .border_color(rgb(BORDER))
    .child(
      div()
        .w(px(57.))
        .flex_none()
        .text_color(rgb(MUTED))
        .child(label),
    )
    .child(cell(Side::A, a))
    .child(cell(Side::B, b))
}
