//! Relate the open input to the parked edit without moving either
//! clock. The back arrow and the matching frame are different actions.
use super::*;
use crate::model::UseTime;
use crate::versions::SourceChange;

impl Review {
  fn source_difference(
    &self,
    change: Option<SourceChange>,
    row: Option<&crate::versions::SourceDifference<'_>>,
    cx: &mut Context<Self>,
  ) -> Div {
    let Some(row) = row else {
      let (label, help, color) = if change == Some(SourceChange::Unchanged) {
        (
          "Source unchanged",
          "This object and its inputs have the same settings in A and B. Their use in a shot can differ",
          SOFT,
        )
      } else {
        (
          "Source open",
          "The monitor follows the source. The sequence stays parked",
          AMBER,
        )
      };
      return div()
        .child(icons::hinted(div(), "source-context", help).child(txt(label, color, 11.)));
    };
    let indirect = change == Some(SourceChange::InputChanged);
    let level = if indirect { "Input" } else { "Source" };
    let label = if change == Some(SourceChange::OnlyInB) {
      "Source only in B".to_owned()
    } else {
      let extra = if row.components > 1 {
        format!(" +{}", row.components - 1)
      } else {
        String::new()
      };
      format!("{level} · {}{extra}", row.label)
    };
    let help = self.difference_hint(row, indirect);
    let at = row.at.clone();
    let link = clickable("source-difference", help)
      .gap_1()
      .px_1()
      .h(px(23.))
      .rounded(px(4.))
      .max_w(px(if self.layout.width < 900. { 136. } else { 226. }))
      .hover(|b| b.bg(rgb(HOVER)))
      .child(Icon::History.draw(AMBER, 14.))
      .child(strong(label, AMBER, 11.))
      .on_click(cx.listener(move |v, _, w, c| {
        if v
          .source_context()
          .and_then(|s| s.difference)
          .is_some_and(|row| row.at == &at)
        {
          v.reveal_difference(&at, w, c);
        }
      }));
    self.trace_control("source-difference", div().flex_none().child(link))
  }

  pub(super) fn source_header(&self, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let stamp = |at| {
      crate::timeline::sequence_grid(m, m.reference_only())
        .map_or_else(|| elapsed(at), |step| timecode(at, step))
    };
    let name = if m.sequence.is_some() {
      format!("Return to the parked sequence at {}", stamp(m.at))
    } else {
      "Close source".to_string()
    };
    let back = button(
      cx,
      "timeline-return",
      Icon::Back,
      name,
      false,
      Action::SelectSource {
        layer: None,
        at: None,
        id: None,
      },
    );
    let context = self.source_context();
    let change = context.as_ref().and_then(|s| s.change);
    let difference = context.as_ref().and_then(|s| s.difference.as_ref());
    let header = row()
      .flex_none()
      .gap_2()
      .child(self.trace_control("timeline-return", div().flex_none().child(back)))
      .child(self.source_difference(change, difference, cx));
    let Some(context) = context else {
      return header;
    };
    let Some(link) = context.target else {
      let summary = context.summary;
      if summary.matches < 2 {
        return header;
      }
      let mut hint = String::from("Choose a use of this source frame in the current sequence");
      if summary.matches != summary.project_uses {
        hint.push_str(&format!(" · {}", summary.exclusions()));
      }
      let show = clickable("matching-uses", hint)
        .rounded(px(4.))
        .px_1()
        .gap_1()
        .h(px(23.))
        .hover(|b| b.bg(rgb(HOVER)))
        .child(Icon::Shot.draw(BLUE, 14.))
        .child(strong(summary.matching_label(), BLUE, 11.))
        .child(Icon::Down.draw(BLUE, 12.))
        .on_click(cx.listener(move |v, _, _, c| v.show_uses(true, c)));
      return header.child(self.trace_control("matching-uses", div().flex_none().child(show)));
    };
    let dest = &link.destination;
    let at = stamp(dest.at);
    let title = format!("Shot {:02}", link.number);
    let location = match dest.timing {
      UseTime::Here => "parked time",
      UseTime::Middle => "middle of the still",
      UseTime::Active => "frame with nonzero layer opacity",
      _ => "matching frame",
    };
    let mut help = format!(
      "Open {title} · {} at {at} ({location})",
      m.label(&link.shot)
    );
    if let Some(layer) = &dest.layer {
      help.push_str(&format!(" · {layer}"));
    }
    if let Some(n) = link.changes {
      help.push_str(&format!(
        " · {} across the shot",
        count_label(n, "component difference")
      ));
    }
    let changed = link.changes.is_some_and(|n| n > 0);
    let label = if changed {
      format!("{title} changed")
    } else {
      title
    };
    let color = if changed { AMBER } else { MINT };
    let placement = dest.placement.clone();
    let open = clickable("matching-shot", help)
      .rounded(px(4.))
      .px_1()
      .gap_1()
      .h(px(23.))
      .bg(rgb(RAISED))
      .hover(|b| b.bg(rgb(HOVER)))
      .child(Icon::Shot.draw(color, 14.))
      .child(strong(label, color, 11.))
      .when(dest.timing == UseTime::Middle, |b| {
        b.child(txt("Middle", SOFT, 10.5))
      })
      .child(mono(at, TEXT, 11.))
      .child(Icon::Arrow.draw(SOFT, 13.))
      .on_click(cx.listener(move |v, _, w, c| {
        // Use the current displayed sample. Do not visit a removed use
        // or a different placement after a background edit.
        if let Some(link) = v.source_context().and_then(|s| s.target)
          && link.destination.placement == placement
        {
          v.apply(link.destination.visit(), w, c);
        }
      }));
    header.child(self.trace_control("matching-shot", div().flex_none().child(open)))
  }
}
