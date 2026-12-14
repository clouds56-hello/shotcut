use super::*;
use crate::review::timeline::Span;

const USED: u32 = 0x88bfff;

impl Review {
  pub(in crate::review) fn usage_strips(&self, clip: &Clip, span: Span) -> Vec<Div> {
    self
      .library_uses
      .placements(clip)
      .unwrap_or_default()
      .iter()
      .filter(|p| p.retained.start < span.end && span.start < p.retained.end)
      .map(|p| {
        let tick = || div().absolute().top_0().w(px(2.)).h(px(7.)).bg(rgb(USED));
        div()
          .absolute()
          .top(px(32.))
          .left(relative(span.fraction(p.retained.start)))
          .right(relative(1. - span.fraction(p.retained.end)))
          .h(px(3.))
          .bg(rgb(USED))
          .child(tick().left_0())
          .child(tick().right_0())
      })
      .collect()
  }

  pub(in crate::review) fn match_timeline_button(
    &self,
    clip: &Clip,
    cx: &Context<Self>,
  ) -> Option<Stateful<Div>> {
    let placements = self.library_uses.placements(clip)?;
    let current = self.source_position(clip);
    let tip = match single_use(placements, current) {
      Some(p) if p.retained.contains(&current) => {
        format!("Match frame in {} · {}", p.sequence_id, p.shot_id)
      }
      Some(p) => format!("Go to the start of {} · {}", p.sequence_id, p.shot_id),
      None if placements.is_empty() => {
        return Some(
          icon_button("match-timeline", Icon::MatchTimeline, false, "Unused clip")
            .opacity(0.35)
            .cursor_default(),
        );
      }
      None => "Choose a timeline shot in the Inspector".into(),
    };
    Some(
      icon_button(
        "match-timeline",
        Icon::MatchTimeline,
        false,
        format!("{tip}    ⇧F"),
      )
      .on_click(cx.listener(|v, _, w, cx| v.match_shortcut(w, cx))),
    )
  }

  pub(in crate::review) fn placement_list(&self, clip: &Clip, cx: &Context<Self>) -> Div {
    let empty = || div().text_color(rgb(MUTED)).child("Unused");
    let Some(placements) = self.library_uses.placements(clip) else {
      if clip.used_in.is_empty() {
        return empty();
      }
      return div()
        .text_color(rgb(MUTED))
        .child(clip.used_in.join(" · ").replace('_', " "));
    };
    if placements.is_empty() {
      return empty();
    }
    let current = self.source_position(clip);
    div()
      .flex()
      .flex_col()
      .gap_1()
      .child(
        div()
          .flex()
          .items_center()
          .gap_2()
          .text_color(rgb(MUTED))
          .child(div().w(px(14.)).h(px(3.)).bg(rgb(USED)))
          .child(format!("Used in timeline · {}", placements.len())),
      )
      .children(placements.iter().enumerate().map(|(i, p)| {
        let action = p.action(clip);
        let active = p.retained.contains(&current);
        let label = format!("{}   ·   {:02}   {}", p.sequence_id, p.shot, p.shot_id);
        let interval = format!(
          "{} – {}",
          format_time(p.retained.start),
          format_time(p.retained.end)
        );
        let verb = if active {
          "Match frame in"
        } else {
          "Go to the start of"
        };
        let tip = format!("{verb} {label}   {interval}");
        div()
          .id(("library-placement", i))
          .role(gpui::Role::Button)
          .aria_label(tip.clone())
          .tooltip(hint(tip))
          .cursor_pointer()
          .flex()
          .items_center()
          .gap_1()
          .px_2()
          .py_1()
          .rounded(px(3.))
          .bg(rgb(if active { 0x243c56 } else { RAISED }))
          .hover(|s| s.bg(rgb(if active { 0x2a4c71 } else { BORDER })))
          .child(
            div()
              .flex_1()
              .min_w(px(0.))
              .flex()
              .flex_col()
              .child(div().truncate().child(label))
              .child(
                timecode(interval)
                  .text_size(px(11.))
                  .text_color(rgb(if active { USED } else { MUTED })),
              ),
          )
          .child(Icon::MatchTimeline.glyph(if active { USED } else { MUTED }))
          .on_click(cx.listener(move |v, _, w, cx| v.navigate_project(action.clone(), w, cx)))
      }))
  }
}
