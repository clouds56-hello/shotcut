//! One pair of source clocks for the viewer and the agent. The timeline
//! chooses the active input, unless the reviewer explicitly locks a side.
use super::*;
use crate::timing::{Point, Sample, TransitionKind};
use serde::Serialize;

#[derive(Serialize)]
struct Input<'a> {
  shot_id: &'a str,
  source_file: &'a str,
  source_ms: u64,
}

#[derive(Serialize)]
pub(super) struct Overlap<'a> {
  kind: TransitionKind,
  progress: f64,
  input: Side,
  locked: bool,
  outgoing: Input<'a>,
  incoming: Input<'a>,
}

impl Review {
  pub(super) fn monitor_overlap(&self, time: u64, sample: Sample) -> Option<Overlap<'_>> {
    let input = |point: Point| {
      let key = self.tape.shot_key(point.row);
      Input {
        shot_id: self.shot_id(key),
        source_file: &self.clip_at(key).source_file,
        source_ms: self.tape.timing().source_ms(point.row, time),
      }
    };
    Some(Overlap {
      kind: sample.kind,
      progress: sample.progress,
      input: self.studio.view.side(sample)?,
      locked: self.studio.view.locked_side().is_some(),
      outgoing: input(sample.first),
      incoming: input(sample.second?),
    })
  }

  pub(super) fn inspect_button(
    &self,
    id: &'static str,
    section: Section,
    label: String,
    contents: Div,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let enabled = !self.notes.composing() && !self.comparison.active();
    let tip = if enabled {
      label
    } else {
      "Finish reviewing the current note or cut first".into()
    };
    let button = contents
      .id(id)
      .role(gpui::Role::Button)
      .aria_label(tip.clone())
      .rounded(px(3.))
      .tooltip(hint(tip));
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor(id));
    button.when(enabled, |b| {
      b.cursor_pointer()
        .hover(|s| s.bg(rgb(BORDER)))
        .on_click(cx.listener(move |v, _, w, cx| {
          v.set_panels(None, Some(true));
          v.studio.section = section;
          v.focus_player(w, cx);
          cx.notify();
        }))
    })
  }

  pub(super) fn overlap_controls(&self, join: Overlap<'_>, space: f32, cx: &Context<Self>) -> Div {
    let stacked = space < 280.;
    let identity = space >= 355.;
    let framing = self.studio.view.is_framing();
    let side = |side: Side, source: Input<'_>| {
      let selected = join.input == side;
      let locked = selected && join.locked;
      let (id, letter, name) = match side {
        Side::Outgoing => ("studio-a", "A", "Outgoing"),
        Side::Incoming => ("studio-b", "B", "Incoming"),
      };
      let action = if locked {
        "Follow the timeline"
      } else {
        "Lock this input"
      };
      let clock = format_time(source.source_ms);
      let tip = format!(
        "{name} shot    {}\n{}    {clock}\n{action}",
        source.shot_id, source.source_file
      );
      let next = View::single(framing, (!locked).then_some(side));
      let button = div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(format!("{name} shot    {clock}"))
        .aria_description(tip.clone())
        .tooltip(hint(tip))
        .flex()
        .min_w(px(0.))
        .items_center()
        .gap_1()
        .px_1()
        .when_else(
          stacked,
          |d| d.h(px(17.)).w_full(),
          |d| d.flex_1().h(px(27.)).justify_center(),
        )
        .cursor_pointer()
        .border_l_2()
        .border_color(if selected {
          rgb(ACCENT).into()
        } else {
          gpui::transparent_black()
        })
        .when(locked, |d| d.bg(rgb(SELECTED)))
        .hover(move |s| s.bg(rgb(if selected { 0x31595b } else { BORDER })))
        .text_color(rgb(if selected { ACCENT } else { MUTED }))
        .child(
          div()
            .flex_none()
            .font_weight(gpui::FontWeight::BOLD)
            .child(letter),
        )
        .when(identity, |d| {
          d.child(
            div()
              .min_w(px(0.))
              .truncate()
              .child(source.shot_id.to_owned()),
          )
        })
        .child(timecode(clock).text_size(px(if stacked { 10. } else { 11. })));
      #[cfg(feature = "visual-tests")]
      let button = button.child(self.measure_monitor(id));
      button.on_click(cx.listener(move |v, _, w, cx| {
        v.set_monitor_view(next, cx);
        v.focus_player(w, cx);
      }))
    };

    let percent = format!("{:.0}%", join.progress * 100.);
    let label = format!("{:?} {percent}", join.kind);
    let progress = self.inspect_button(
      "studio-transition",
      Section::Transition,
      format!("Inspect transition    {label}"),
      div()
        .flex_none()
        .flex()
        .flex_col()
        .justify_center()
        .gap(px(2.))
        .px_1()
        .h(px(28.))
        .text_center()
        .text_color(rgb(TRANSITION))
        .child(if space < 190. { percent } else { label })
        .child(
          div().w_full().h(px(2.)).bg(rgb(BORDER)).child(
            div()
              .h_full()
              .w(relative(join.progress as f32))
              .bg(rgb(TRANSITION)),
          ),
        ),
      cx,
    );
    let a = side(Side::Outgoing, join.outgoing);
    let b = side(Side::Incoming, join.incoming);
    div()
      .flex_1()
      .min_w(px(0.))
      .flex()
      .items_center()
      .gap(px(2.))
      .px(px(2.))
      .when_else(stacked, |d| d.text_size(px(10.)), |d| d.text_size(px(11.)))
      .child(if stacked {
        div()
          .flex()
          .flex_1()
          .items_center()
          .gap_1()
          .child(div().flex().flex_col().flex_1().child(a).child(b))
          .child(progress)
      } else {
        div()
          .flex()
          .flex_1()
          .items_center()
          .gap_1()
          .child(a)
          .child(progress)
          .child(b)
      })
  }
}
