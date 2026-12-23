//! Navigate the trims made from one input without changing the parked edit.
use super::*;
use crate::library::ClipRanges;

impl Review {
  pub(super) fn selection_rows(
    &self,
    id: &Id,
    ranges: &ClipRanges,
    shown: Time,
    cx: &mut Context<Self>,
  ) -> Div {
    let timed = self.model.duration() > Time::ZERO;
    let nearby = ranges.nearby(shown);
    let mut header = row()
      .w_full()
      .h(px(28.))
      .gap(px(3.))
      .child(Icon::Shot.draw(MINT, 14.))
      .child(strong(count_label(ranges.len(), "clip"), TEXT, 12.))
      .child(space());
    if timed {
      for (tag, glyph, at, label) in [
        (
          "previous-clip-start",
          Icon::StepBack,
          nearby.previous,
          "Previous clip start",
        ),
        (
          "next-clip-start",
          Icon::StepForward,
          nearby.next,
          "Next clip start",
        ),
      ] {
        let help = at.map_or_else(
          || label.to_string(),
          |t| format!("{label} · {}", elapsed(t)),
        );
        let control = super::icon(tag, glyph, help, false).size(px(22.));
        let control = if let Some(at) = at {
          control.on_click(cx.listener(move |v, _, w, c| v.apply(Action::seek(at), w, c)))
        } else {
          control.opacity(0.35).cursor_default()
        };
        header = header.child(self.trace_control(tag, div().flex_none().child(control)));
      }
    }
    header = header.child(self.related_inputs(id, Scope::Clips, cx));
    let mut list = column().w_full().flex_none().gap(px(2.)).child(header);
    for (row_number, entry) in nearby.items.iter().enumerate() {
      let index = nearby.first + row_number;
      let name = self.model.label(&entry.id);
      let current = timed && entry.start <= shown && shown < entry.end;
      let start = entry.start;
      let length = entry.end.sample_since(start).unwrap_or_default();
      let local = if current {
        shown.sample_since(start).unwrap_or_default()
      } else {
        Time::ZERO
      };
      let quality = self
        .model
        .project
        .clip(&entry.id)
        .ok()
        .and_then(|clip| clip.image_quality);
      let uses = self.library.uses(&entry.id);
      let clock = row()
        .w_full()
        .gap_1()
        .when(timed, |r| {
          r.child(mono(elapsed(start), if current { MINT } else { SOFT }, 10.))
        })
        .child(txt(seconds(length), DIM, 10.))
        .child(space())
        .children(self.use_badge(&entry.id, uses, None))
        .when_some(quality, |r, score| {
          r.child(mono(format!("Q{score}"), SOFT, 10.))
        });
      let inspect = Action::InspectInput {
        id: entry.id.clone(),
        at: local,
      };
      let mut open = format!("Open clip · {name}");
      uses.describe(&mut open);
      let (mut label, action) = if timed {
        (
          format!(
            "Seek to {name} · {} – {}",
            elapsed(start),
            elapsed(entry.end)
          ),
          Action::seek(start),
        )
      } else {
        (open.clone(), inspect.clone())
      };
      if timed {
        uses.describe(&mut label);
      }
      let entry = clickable(("recording-in", index), label)
        .flex_1()
        .min_w_0()
        .h_full()
        .px(px(5.))
        .rounded(px(4.))
        .hover(|b| b.bg(rgb(HOVER)))
        .child(
          column()
            .w_full()
            .flex_1()
            .child(txt(name, TEXT, 11.5))
            .child(clock),
        )
        .when(!timed, |b| b.child(Icon::Arrow.draw(SOFT, 14.)))
        .on_click(cx.listener(move |v, _, w, c| v.apply(action.clone(), w, c)));
      let body = div().h_full().flex_1().min_w_0().flex().child(entry);
      let mut line = row()
        .w_full()
        .h(px(37.))
        .flex_none()
        .rounded(px(4.))
        .bg(rgb(if current { SELECTED } else { RAISED }));
      let target = format!("open-source-clip-{row_number}");
      if timed {
        let arrow = super::icon(("recording-clip", index), Icon::Arrow, open, false)
          .size(px(24.))
          .on_click(cx.listener(move |v, _, w, c| v.apply_displayed(inspect.clone(), w, c)));
        line = line
          .child(self.trace_control(format!("seek-source-clip-{row_number}"), body))
          .child(self.trace_control(target, div().flex_none().child(arrow)));
      } else {
        line = line.child(self.trace_control(target, body));
      }
      list = list.child(line);
    }
    list
  }
}
