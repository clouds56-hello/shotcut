use super::*;

pub(super) fn db(gain: f64) -> String {
  if gain == 0. {
    "−∞".into()
  } else {
    format!("{:.1}", 20. * gain.log10())
  }
}

fn channel(name: &'static str, level: Option<f32>) -> Div {
  let sample = level.unwrap_or_default();
  let color = if sample > 1. {
    RED
  } else if sample > 0.707 {
    AMBER
  } else {
    MINT
  };
  let fraction = ((sample.log10() * 20. + 60.) / 60.).clamp(0., 1.);
  row()
    .gap_2()
    .h(px(18.))
    .flex_none()
    .child(mono(name, SOFT, 11.).flex_none())
    .child(
      div()
        .flex_1()
        .h(px(7.))
        .rounded(px(2.))
        .bg(rgb(DARK))
        .overflow_hidden()
        .child(
          canvas(
            |_, _, _| (),
            move |rect, _, w, _| {
              let width = rect.size.width;
              for (start, stop, paint) in [(0., 0.8, MINT), (0.8, 0.95, AMBER), (0.95, 1., color)] {
                if fraction > start {
                  w.paint_quad(fill(
                    Bounds::new(
                      rect.origin + point(width * start, px(0.)),
                      size(width * (fraction.min(stop) - start), rect.size.height),
                    ),
                    rgb(paint),
                  ));
                }
              }
              for x in [0.2, 0.4, 0.6, 0.8, 0.95] {
                w.paint_quad(fill(
                  Bounds::new(
                    rect.origin + point(width * x, px(0.)),
                    size(px(1.), rect.size.height),
                  ),
                  rgba(0x101114ac),
                ));
              }
            },
          )
          .size_full(),
        ),
    )
    .child(
      mono(
        level.map_or_else(|| "—".into(), |v| db(f64::from(v))),
        if sample > 1. { RED } else { TEXT },
        11.,
      )
      .text_right()
      .w(px(40.))
      .flex_none(),
    )
}

impl Review {
  pub(super) fn mix_meter(&self, view: &MixView, cx: &mut Context<Self>) -> Div {
    let t = &self.transport;
    let solo = self.solo_sound();
    let live = t.playing();
    let wave = view.wave;
    let levels = if live {
      t.uses_audio().then_some(t.levels)
    } else if let Some(id) = solo {
      wave.tracks.get(id).map(|w| w.peak)
    } else {
      (!wave.data.is_empty()).then_some(wave.peak)
    };
    let text = if live && t.muted {
      "Muted"
    } else if live {
      "Live"
    } else {
      "Peak"
    };
    let side = match view.side {
      Audition::A => "A",
      Audition::B => "B",
    };
    let tint = if view.side == Audition::A { BLUE } else { MINT };
    let mut heading = row()
      .h(px(23.))
      .gap_2()
      .when(self.model.time_compare(), |r| {
        r.child(card(side, tint, RAISED))
      })
      .child(strong(
        if solo.is_some() { "Solo" } else { "Master" },
        TEXT,
        13.,
      ))
      .child(space())
      .child(txt(format!("{text} · dBFS"), SOFT, 11.).flex_none());
    if let Some(id) = solo {
      heading = heading.child(
        button(
          cx,
          "clear-audio-solo",
          Icon::Reset,
          format!("Return to the full mix · solo on {id}"),
          false,
          Action::SoloSound { placement: None },
        )
        .size(px(22.)),
      );
    }
    let mut body = panels::section()
      .py(px(5.))
      .when(self.tight_mix(), |b| b.gap_0().py(px(2.)))
      .child(heading)
      .child(channel("L", levels.map(|v| v[0])))
      .child(channel("R", levels.map(|v| v[1])));
    if let Some(error) = &wave.error {
      body = body.child(panels::detail(error.clone()).text_color(rgb(AMBER)));
    } else if wave.pending() {
      body = body.child(txt(
        format!("Reading peaks · {}%", wave.percent()),
        SOFT,
        11.,
      ));
    }
    if levels.is_some_and(|v| v[0] > 1. || v[1] > 1.) {
      body = body.child(strong("Above 0 dBFS · clipping", RED, 11.));
    }
    body
  }
}
