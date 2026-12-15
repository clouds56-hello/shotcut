use super::*;

impl Review {
  pub(in crate::review::source_viewer) fn viewer_hits(&self) -> Vec<Hit> {
    self
      .paused_source()
      .map(|s| self.frame_hits(s))
      .unwrap_or_default()
  }

  pub(in crate::review::source_viewer) fn match_indicators(
    &self,
    side: Pane,
    span: timeline::Span,
    width: Pixels,
    hits: &[Hit],
  ) -> Option<Div> {
    match side {
      Pane::Source => {
        let s = self.source_viewer.as_ref()?;
        let ranges = self.source_uses(s).map(|(_, range)| range);
        // Subtract the ruler's horizontal padding before merging tiny spans.
        projects::retained_strip(span, f32::from(width) - 16., ranges)
      }
      Pane::Timeline if !hits.is_empty() => {
        Some(div().absolute().inset_0().children(hits.iter().map(|hit| {
          div()
            .absolute()
            .left(relative(span.fraction(hit.tape_ms)))
            .ml(px(-2.))
            .w(px(4.))
            .h(px(5.))
            .top_0()
            .bg(rgb(ACCENT))
        })))
      }
      Pane::Timeline => None,
    }
  }

  pub(in crate::review::source_viewer) fn match_button(
    &self,
    action: MatchAction,
    hits: &[Hit],
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let s = self.source_viewer.as_ref().expect("visible source");
    let (id, icon, title, key) = match action {
      MatchAction::Reverse => (
        "reverse-match",
        Icon::MatchTimeline,
        "Match source frame in Timeline",
        "⌥D",
      ),
      MatchAction::Mark => (
        "mark-source-match",
        Icon::MarkRange,
        "Use the matched shot as source In and Out",
        "⇧X in Source",
      ),
    };
    let detail = match hits {
      [] if s.snapshot.playing || s.pending() => {
        "Pause on a source frame to find its uses".to_owned()
      }
      [] => "Frame unused in this timeline".to_owned(),
      [hit] => {
        let range = hit.marked_range(s);
        format!(
          "{}    {}    ·    {} – {}",
          hit.shot_id,
          playhead::format(hit.tape_ms),
          format_time(range.start),
          format_time(range.end)
        )
      }
      _ => format!("Choose from {} matching shots", hits.len()),
    };
    let reverse = action == MatchAction::Reverse;
    let button = icon_button(
      id,
      icon,
      reverse && !hits.is_empty(),
      format!("{title}    {key}\n{detail}"),
    )
    .relative()
    .h(px(23.))
    .w(px(24.))
    .when(reverse, |button| {
      let anchor = s.match_anchor.clone();
      button.child(
        canvas(
          move |area, _, _| anchor.set(area.bottom_right()),
          |_, (), _, _| {},
        )
        .absolute()
        .inset_0()
        .size_full(),
      )
    })
    .when(reverse && hits.len() > 1, |button| {
      let count = if hits.len() > 99 {
        "99+".to_owned()
      } else {
        hits.len().to_string()
      };
      button
        .w_auto()
        .px_1()
        .gap_1()
        .child(div().text_size(px(10.)).child(count))
    });
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor(id));
    button.when_else(
      !hits.is_empty(),
      |b| b.on_click(cx.listener(move |v, _, w, cx| v.match_from_source(action, w, cx))),
      |b| b.cursor_default().opacity(0.4),
    )
  }
}
