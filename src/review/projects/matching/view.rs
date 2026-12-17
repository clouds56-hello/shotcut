use super::*;
use crate::review::timeline::Span;

impl Review {
  pub(in crate::review) fn usage_strips(&self, clip: &Clip, span: Span) -> Vec<Div> {
    self
      .library_uses
      .placements(clip)
      .unwrap_or_default()
      .iter()
      .filter_map(|p| p.usage_strip(span))
      .collect()
  }

  pub(super) fn clip_destination(&self, clip: &Clip) -> (Option<Action>, String) {
    let shots = self.library_uses.placements(clip).unwrap_or_default();
    let layers = self.library_uses.layers(clip);
    let current = self.source_position(clip);
    if let Some(p) = single_use(shots, current) {
      if p.retained.contains(&current) {
        return (
          Some(p.action(&clip.segment_id)),
          format!("Match frame in {} · {}", p.sequence_id, p.shot_id),
        );
      }
      if layers.is_empty() {
        return (
          Some(p.action(&clip.segment_id)),
          format!("Go to the start of {} · {}", p.sequence_id, p.shot_id),
        );
      }
    }
    if shots.is_empty()
      && let [layer] = layers
    {
      return (
        Some(layer.action(&clip.segment_id, None)),
        format!("Open layer {}", layer.destination()),
      );
    }
    (None, "Choose a timeline use in the Inspector".into())
  }

  pub(in crate::review) fn match_timeline_button(
    &self,
    clip: &Clip,
    cx: &Context<Self>,
  ) -> Option<Stateful<Div>> {
    self.library_uses.placements(clip)?;
    let (_, tip) = self.clip_destination(clip);
    if !self.library_uses.used(clip) {
      return Some(
        icon_button("match-timeline", Icon::MatchTimeline, false, "Unused clip")
          .opacity(0.35)
          .cursor_default(),
      );
    }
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
    let layers = self.library_uses.layers(clip);
    if placements.is_empty() && layers.is_empty() {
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
          .child(self.library_uses.label(clip)),
      )
      .children(layers.iter().enumerate().filter_map(|(i, layer)| {
        layer.row(
          i,
          std::slice::from_ref(&clip.segment_id),
          self,
          &cx.entity(),
        )
      }))
      .children(
        placements
          .iter()
          .enumerate()
          .map(|(i, p)| p.match_row(i, &clip.segment_id, current, &cx.entity())),
      )
  }
}

impl Placement {
  pub(in crate::review) fn usage_strip(&self, span: Span) -> Option<Div> {
    (self.retained.start < span.end && span.start < self.retained.end).then(|| {
      let tick = || div().absolute().top_0().w(px(2.)).h(px(7.)).bg(rgb(USED));
      div()
        .absolute()
        .top(px(32.))
        .left(relative(span.fraction(self.retained.start)))
        .right(relative(1. - span.fraction(self.retained.end)))
        .h(px(3.))
        .bg(rgb(USED))
        .when(self.retained.start >= span.start, |bar| {
          bar.child(tick().left_0())
        })
        .when(self.retained.end <= span.end, |bar| {
          bar.child(tick().right_0())
        })
    })
  }

  pub(in crate::review) fn match_row(
    &self,
    i: usize,
    clip_id: &str,
    current: u64,
    entity: &Entity<Review>,
  ) -> Stateful<Div> {
    let view = entity.downgrade();
    let action = self.action(clip_id);
    let active = self.retained.contains(&current);
    let label = format!(
      "{}   ·   {:02}   {}",
      self.sequence_id, self.shot, self.shot_id
    );
    let interval = format!(
      "{} – {}",
      format_time(self.retained.start),
      format_time(self.retained.end)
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
      .on_click(move |_, w, cx| {
        let _ = view.update(cx, |v, cx| v.navigate_project(action.clone(), w, cx));
      })
  }
}
