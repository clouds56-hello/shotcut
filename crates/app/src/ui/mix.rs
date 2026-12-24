//! Monitor the authored mix without changing any placement. Selection,
//! solo and metering follow the audible side of a comparison.
mod curve;
mod lanes;
mod meter;

use super::*;
use crate::{model::Audition, review::MixView};
use curve::Curve;
use meter::db;
use review_core::{Sound, SoundRegion, VolumeClock};

fn balance(value: f64) -> String {
  if value == 0. {
    "Center".into()
  } else {
    format!(
      "{} {:.0}%",
      if value < 0. { "L" } else { "R" },
      100. * value.abs()
    )
  }
}

impl Review {
  fn tight_mix(&self) -> bool {
    self.layout.heights(&self.model).compact || self.model.shared_timeline()
  }
  pub(super) fn mix_details(&self, cx: &mut Context<Self>) -> Div {
    let Some(view) = self.mix_view() else {
      return panels::section().child(panels::detail("No sequence on this side."));
    };
    let mut body = column().flex_none().child(self.mix_meter(&view, cx));
    if view.tracks.is_empty() {
      return body
        .child(panels::section().child(panels::detail("No audio placements on this sequence.")));
    }
    let count = view.tracks.len();
    let list = gpui::uniform_list(
      "audio-placements",
      count,
      cx.processor(move |v, range: std::ops::Range<usize>, _, c| {
        let Some(view) = v.mix_view() else {
          return Vec::new();
        };
        range
          .filter_map(|i| view.tracks.get(i).map(|s| v.sound_row(&view, s, i, c)))
          .collect::<Vec<_>>()
      }),
    )
    .track_scroll(&self.sound.scroll)
    .size_full();
    body = body.child(
      column()
        .px(px(8.))
        .py(px(4.))
        .flex_none()
        .border_b_1()
        .border_color(rgb(EDGE))
        .child(
          row()
            .h(px(if self.tight_mix() { 18. } else { 21. }))
            .px(px(6.))
            .child(strong(count_label(count, "placement"), SOFT, 11.))
            .child(space())
            .child(txt("Peak", DIM, 10.)),
        )
        .child(
          div()
            .h(px(
              28. * count.min(if self.tight_mix() { 3 } else { 4 }) as f32,
            ))
            .flex_none()
            .child(list),
        ),
    );
    if let Some(s) = self.selected_sound().and_then(|id| view.sound(id))
      && let Ok(region) = view.project.sound_region(view.sequence, &s.id)
    {
      body = body.child(self.sound_details(&view, s, &region, cx));
    }
    body
  }

  fn sound_row(&self, view: &MixView, s: &Sound, i: usize, cx: &mut Context<Self>) -> Div {
    let selected = self.selected_sound() == Some(&s.id);
    let id = s.id.clone();
    let title = s.id.to_string();
    let solo = self.solo_sound() == Some(&id);
    let active = s.span.local(self.model.at).ok().flatten().is_some();
    let level = view.wave.tracks.get(&id).map(|w| w.peak[0].max(w.peak[1]));
    let dim = self.solo_sound().is_some() && !solo;
    let tint = if dim {
      DIM
    } else if active {
      MINT
    } else {
      SOFT
    };
    let peak = level.map_or_else(|| "—".into(), |v| db(v.into()));
    let solo_button = button(
      cx,
      SharedString::from(format!("solo/{id}")),
      Icon::Solo,
      if solo {
        "Return to the full mix".into()
      } else {
        format!("Listen only to {id}")
      },
      solo,
      Action::SoloSound {
        placement: (!solo).then_some(id.clone()),
      },
    )
    .size(px(24.));
    let solo_view = div().flex_none().child(solo_button);
    let solo_view = if selected {
      self.trace_control("solo-selected", solo_view)
    } else {
      solo_view
    };
    let source = view
      .project
      .get(&s.source)
      .map_or_else(|_| s.source.to_string(), |e| e.name.clone());
    let subtitle = format!("{} · {}", seconds(s.span.start), source);
    let lane = view.wave.lanes.position(i);
    let badge = mono(format!("A{}", lane + 1), tint, 10.)
      .flex_none()
      .w(px(24.));
    let name = clickable(
      SharedString::from(format!("audio-row/{id}")),
      format!("Inspect {title} · {subtitle}"),
    )
    .h_full()
    .flex_1()
    .min_w_0()
    .gap_1()
    .px_1()
    .rounded(px(5.))
    .hover(|b| b.bg(rgb(HOVER)))
    .child(badge)
    .child(
      row()
        .flex_1()
        .gap_2()
        .overflow_hidden()
        .child(
          strong(title, if dim { SOFT } else { TEXT }, 12.)
            .max_w(px(94.))
            .flex_none(),
        )
        .child(txt(source, SOFT, 10.)),
    )
    .child(
      mono(
        peak,
        if level.is_some_and(|v| v > 1.) {
          RED
        } else {
          SOFT
        },
        10.,
      )
      .flex_none(),
    )
    .on_click(cx.listener(move |v, _, w, c| {
      v.apply(
        Action::MixerPanel {
          open: true,
          placement: Some(id.clone()),
        },
        w,
        c,
      )
    }));
    row().w_full().h(px(28.)).py(px(1.)).child(
      row()
        .size_full()
        .rounded(px(5.))
        .when(selected, |b| b.bg(rgb(SELECTED)))
        .child(solo_view)
        .child(name),
    )
  }

  fn mix_cue(
    &self,
    tag: &'static str,
    glyph: Icon,
    label: &'static str,
    at: Option<Time>,
    cx: &mut Context<Self>,
  ) -> Div {
    let title = match at {
      Some(at) => format!("{label} · {}", elapsed(at)),
      None => format!("{label} unavailable"),
    };
    let b = icon(tag, glyph, title, false).size(px(22.));
    let b = if let Some(at) = at {
      b.on_click(cx.listener(move |v, _, w, c| {
        v.transport.stop();
        v.apply(Action::seek(at), w, c)
      }))
    } else {
      b.opacity(0.3).cursor_default()
    };
    self.trace_control(tag, div().flex_none().child(b))
  }

  fn sound_details(
    &self,
    view: &MixView,
    s: &Sound,
    region: &SoundRegion,
    cx: &mut Context<Self>,
  ) -> Div {
    let at = self.model.at;
    let local = s.span.local(at).ok().flatten();
    let current = local
      .and_then(|t| region.curve_start().sample_plus(t).ok())
      .map(|t| region.envelope.sample(t));
    let scope = match s.envelope.clock {
      VolumeClock::Recording => "Recording",
      VolumeClock::Placement => "Placement",
    };
    let curve = Curve::new(region);
    let stop = s.span.end().unwrap_or_default();
    let source = view.project.get(&region.source.media).ok();
    let original = region
      .source
      .at
      .sample_plus(local.unwrap_or_default())
      .unwrap_or_default();
    let mut header = row()
      .gap_1()
      .child(strong(s.id.to_string(), TEXT, 12.))
      .child(space())
      .child(self.mix_cue(
        "sound-start",
        Icon::Prev,
        "Go to sound start",
        Some(s.span.start),
        cx,
      ));
    if view.side == Audition::B {
      let input = s
        .offset
        .sample_plus(local.unwrap_or_default())
        .unwrap_or_default();
      let button = button(
        cx,
        "open-sound",
        Icon::Arrow,
        format!(
          "Inspect {} at {}",
          self.model.label(&s.source),
          elapsed(input)
        ),
        false,
        Action::InspectInput {
          id: s.source.clone(),
          at: input,
        },
      )
      .size(px(22.));
      header = header.child(self.trace_control("inspect-sound", div().flex_none().child(button)));
    }
    let range = format!("{} – {}", elapsed(s.span.start), elapsed(stop));
    let mut info = panels::section()
      .py(px(5.))
      .when(self.tight_mix(), |b| b.gap_0().py(px(3.)))
      .child(header)
      .child(mono(range, SOFT, 10.))
      .when(s.low_cut_hz != 0, |panel| {
        panel.child(row().gap_1().child(txt("Low cut", SOFT, 11.)).child(mono(
          format!("{} Hz", s.low_cut_hz),
          MINT,
          11.,
        )))
      })
      .child(
        row()
          .gap_1()
          .h(px(21.))
          .child(txt("Gain", SOFT, 11.))
          .child(mono(format!("{} dB", db(s.gain)), TEXT, 11.))
          .child(space())
          .child(txt("Balance", SOFT, 11.))
          .child(mono(balance(s.balance), TEXT, 11.)),
      );
    if !s.envelope.is_empty() {
      let prev = curve.adjacent(at, false);
      let next = curve.adjacent(at, true);
      let graph = div()
        .h(px(if self.tight_mix() { 41. } else { 51. }))
        .w_full()
        .relative()
        .overflow_hidden()
        .rounded(px(4.))
        .bg(rgb(BG))
        .when_some(view.wave.tracks.get(&s.id), |d, w| {
          d.child(
            div()
              .absolute()
              .inset_0()
              .child(plots::waveform(w.data.clone(), 0x374459)),
          )
        })
        .child(div().absolute().inset_0().child(curve.graph(local, AMBER)));
      info = info
        .child(
          row()
            .gap_1()
            .child(strong(scope, TEXT, 12.))
            .child(txt(count_label(curve.visible().len(), "key"), SOFT, 11.))
            .child(space())
            .child(self.mix_cue(
              "prev-sound-key",
              Icon::StepBack,
              "Previous volume key",
              prev,
              cx,
            ))
            .child(self.mix_cue(
              "next-sound-key",
              Icon::StepForward,
              "Next volume key",
              next,
              cx,
            )),
        )
        .child(graph)
        .child(
          row()
            .gap_1()
            .h(px(20.))
            .child(txt("Curve", SOFT, 11.))
            .child(mono(
              current.map_or_else(|| "—".to_owned(), |v| format!("{} dB", db(v))),
              AMBER,
              11.,
            ))
            .child(space())
            .child(txt("Now", SOFT, 11.))
            .child(mono(
              current.map_or_else(|| "—".to_owned(), |v| format!("{} dB", db(v * s.gain))),
              TEXT,
              11.,
            )),
        );
    }
    if let Some(entry) = source {
      let body = row()
        .w_full()
        .gap_1()
        .h(px(21.))
        .child(panels::kind(&entry.object).0.draw(DIM, 13.))
        .child(txt(entry.name.clone(), SOFT, 11.))
        .child(space())
        .when(local.is_none(), |b| {
          b.child(txt("In", DIM, 10.).flex_none())
        })
        .child(mono(elapsed(original), SOFT, 10.).flex_none());
      if view.side == Audition::B {
        let id = region.source.media.clone();
        let cue = clickable(
          "open-recording",
          format!("Inspect {} at {}", entry.name, elapsed(original)),
        )
        .rounded(px(4.))
        .w_full()
        .hover(|b| b.bg(rgb(HOVER)))
        .child(body)
        .on_click(cx.listener(move |v, _, w, c| {
          v.apply(
            Action::InspectInput {
              id: id.clone(),
              at: original,
            },
            w,
            c,
          )
        }));
        info = info
          .child(self.trace_control("inspect-recording", div().w_full().flex_none().child(cue)));
      } else {
        info = info.child(body);
      }
    }
    info
  }
}
