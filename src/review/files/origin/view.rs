use super::*;
use crate::review::timeline::Span;

impl Origin {
  fn color(&self) -> u32 {
    match self.target {
      Target::Shot { .. } | Target::Layer { .. } => projects::USED,
      Target::Clip | Target::Preview { .. } => TRANSITION,
    }
  }

  fn labels(&self) -> (String, String) {
    match &self.target {
      Target::Shot {
        sequence_id,
        shot_id,
        shot,
      } => (
        format!("{sequence_id}  ·  {shot:02}"),
        format!("{sequence_id}  ·  {shot_id}"),
      ),
      Target::Preview { shot_id, shot } => (
        format!("Preview  ·  {shot:02}"),
        format!("Preview  ·  {shot_id}"),
      ),
      Target::Layer {
        sequence_id,
        placement_id,
        tape_ms,
        ..
      } => (
        format!("{sequence_id} · {placement_id}"),
        format!(
          "{sequence_id} · {placement_id} at {} · Clip {}",
          format_time(*tape_ms),
          self.clip_id
        ),
      ),
      Target::Clip => ("Clip".into(), self.clip_id.clone()),
    }
  }
}

impl Review {
  // The lower bracket remains visible when a separate In/Out range
  // shades the filmstrip. Neither its ticks nor its fill intercept seeks.
  pub(in crate::review) fn origin_strip(&self, span: Span, height: f32) -> Option<Div> {
    let range = self.matched_span()?;
    if range.end <= span.start || span.end <= range.start {
      return None;
    }
    let color = rgb(self.files.view.origin.as_ref()?.color());
    let tick = || div().absolute().bottom_0().w(px(2.)).h(px(11.)).bg(color);
    Some(
      div()
        .absolute()
        .top(px(height + 27.))
        .left(relative(span.fraction(range.start)))
        .right(relative(1. - span.fraction(range.end)))
        .min_w(px(1.))
        .h(px(3.))
        .bg(color)
        .when(range.start >= span.start, |d| d.child(tick().left_0()))
        .when(range.end <= span.end, |d| d.child(tick().right_0())),
    )
  }

  pub(in crate::review) fn origin_controls(
    &self,
    width: Pixels,
    cx: &Context<Self>,
  ) -> Option<Div> {
    let origin = self.files.view.origin.as_ref()?;
    let range = self.matched_span()?;
    let selected = self.selection();
    let (title, name) = origin.labels();
    let bounds = format!("{} – {}", format_time(range.start), format_time(range.end));
    let length = format_time(range.end - range.start);
    let full = selected.is_none();
    let show_label = full || width >= px(735.);
    let tip = format!("Zoom to {name}    {bounds}  ·  {length}");
    let color = origin.color();
    let focus = div()
      .id("focus-source-match")
      .role(gpui::Role::Button)
      .aria_label(tip.clone())
      .tooltip(hint(tip))
      .cursor_pointer()
      .rounded(px(3.))
      .hover(|s| s.bg(rgb(BORDER)))
      .px_1()
      .h(px(25.))
      .flex()
      .items_center()
      .gap_2()
      .text_color(rgb(color))
      .child(Icon::MatchFile.glyph(color))
      .when(show_label, |d| {
        d.child(div().max_w(px(85.)).truncate().child(title))
      })
      .when(full && width >= px(740.), |d| d.child(timecode(bounds)))
      .when(full && width >= px(585.), |d| {
        d.child(timecode(length).text_color(rgb(MUTED)))
      })
      .on_click(cx.listener(|v, _, w, cx| {
        let result = v.focus_match(cx);
        v.finish_navigation(result, w, cx);
      }));
    Some(
      div()
        .flex()
        .items_center()
        .flex_none()
        .rounded(px(3.))
        .bg(rgb(RAISED))
        .child(focus)
        .child(
          icon_button(
            "mark-source-match",
            Icon::MarkRange,
            selected.as_ref() == Some(&range),
            format!("Use {name} as source In and Out    ⇧X"),
          )
          .w(px(27.))
          .on_click(cx.listener(|v, _, w, cx| {
            let result = v.mark_match(cx);
            v.finish_navigation(result, w, cx);
          })),
        )
        .child(
          icon_button(
            "clear-source-match",
            Icon::Close,
            false,
            "Dismiss match and keep source marks",
          )
          .w(px(22.))
          .on_click(cx.listener(|v, _, w, cx| {
            v.clear_match(cx);
            v.focus_player(w, cx);
          })),
        ),
    )
  }
}
