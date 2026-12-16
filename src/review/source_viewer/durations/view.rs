use super::*;

impl Review {
  pub(in crate::review::source_viewer) fn duration_field(
    &self,
    side: Pane,
    compact: bool,
  ) -> Option<Stateful<Div>> {
    let lengths = self.viewer_durations()?;
    let here = lengths.get(side)?;
    let (id, name, tint) = match side {
      Pane::Source => ("source-duration", "Source", SOURCE),
      Pane::Timeline => ("timeline-duration", "Timeline", GOLD),
    };
    let (description, icon, color) = match here.kind {
      Kind::Full => ("full duration", Icon::Duration, MUTED),
      Kind::Partial => ("duration to the media boundary", Icon::MarkRange, tint),
      Kind::Marked => ("marked duration", Icon::MarkRange, tint),
      Kind::Preview => ("preview duration", Icon::PreviewMarks, tint),
    };
    let value = format_time(here.ms());
    let label = format!("{name} {description}  {value}");
    let tip = format!(
      "{label}\nStart {}    End {} (exclusive)    Full length {}",
      format_time(here.range.start),
      format_time(here.range.end),
      format_time(here.bounds.end - here.bounds.start)
    );
    let field = div()
      .id(id)
      .role(gpui::Role::Label)
      .aria_label(label)
      .tooltip(hint(tip))
      .flex()
      .flex_none()
      .items_center()
      .gap(px(3.))
      .text_color(rgb(color))
      .when_else(
        compact,
        |d| d.h(px(12.)),
        |d| d.h(px(20.)).px_1().rounded(px(3.)).bg(rgb(BASE)),
      )
      .child(icon.glyph(color).size(px(if compact { 12. } else { 15. })))
      .child(timecode(value).text_size(px(if compact { 10. } else { 11. })));
    #[cfg(feature = "visual-tests")]
    let field = field.child(self.measure_monitor(id));
    Some(field)
  }

  pub(in crate::review::source_viewer) fn duration_badge(
    &self,
    side: Pane,
    cx: &Context<Self>,
  ) -> Option<Stateful<Div>> {
    if self.studio.hide_preview_marks || self.require_duration_match().is_err() {
      return None;
    }
    let lengths = self.viewer_durations()?;
    let (here, other) = lengths.pair(side)?;
    let delta = here.ms().abs_diff(other.ms());
    if delta == 0 {
      return None;
    }
    let (id, name, target) = match side {
      Pane::Source => ("source-difference", "Source", "Timeline"),
      Pane::Timeline => ("timeline-difference", "Timeline", "Source"),
    };
    // Keep the controls clear of the center of a small picture.
    let (sign, relation) = if here.ms() > other.ms() {
      ("+", "longer")
    } else {
      ("−", "shorter")
    };
    let difference = if delta < 60_000 {
      format!("{sign}{}.{:03} s", delta / 1000, delta % 1000)
    } else {
      format!("{sign}{}", format_time(delta))
    };
    let detail = format!(
      "{name} is {} {relation} than {target}. Move In or Out to match.",
      format_time(delta)
    );
    let adjust = |edge| {
      let id = match (side, edge) {
        (Pane::Source, Mark::In) => "match-source-in",
        (Pane::Source, Mark::Out) => "match-source-out",
        (Pane::Timeline, Mark::In) => "match-timeline-in",
        (Pane::Timeline, Mark::Out) => "match-timeline-out",
      };
      let (label, icon, fixed) = match edge {
        Mark::In => ("In", Icon::MarkIn, "Out"),
        Mark::Out => ("Out", Icon::MarkOut, "In"),
      };
      let next = here.adjusted(edge, other);
      let action = format!("Move {name} {label} to match {target} duration");
      let tip = if let Some(range) = &next {
        format!(
          "{action}    Keep {fixed} fixed\nIn {}    Out {}    Duration {}",
          format_time(range.start),
          format_time(range.end),
          format_time(other.ms()),
        )
      } else {
        format!(
          "{action}    Unavailable with {fixed} fixed. The new {label} would be outside {name}."
        )
      };
      let button = icon_button(id, icon, false, tip).w(px(26.)).h(px(23.));
      #[cfg(feature = "visual-tests")]
      let button = button.child(self.measure_monitor(id));
      let Some(expected) = next else {
        return button.opacity(0.36).cursor_default();
      };
      button.on_click(cx.listener(move |v, _, w, cx| {
        // The user may have clicked as an agent changed one of the marks.
        let Some(current) = v.viewer_durations() else {
          return;
        };
        let Some((a, b)) = current.pair(side) else {
          return;
        };
        if a.adjusted(edge, b).as_ref() != Some(&expected) {
          return;
        }
        let action = DurationAction::Match { viewer: side, edge };
        if let Err(message) = v.apply_duration_action(action, cx) {
          v.status = Some(message);
        } else {
          v.select_pane(side, cx);
          v.focus_player(w, cx);
        }
        cx.notify();
      }))
    };
    Some(
      div()
        .id(id)
        .absolute()
        .occlude()
        .bottom(px(8.))
        .right(px(8.))
        .rounded(px(3.))
        .bg(gpui::rgba(0x0c1119ee))
        .flex()
        .gap(px(3.))
        .items_center()
        .on_mouse_down(
          MouseButton::Left,
          cx.listener(|_, _, _, cx| cx.stop_propagation()),
        )
        .on_click(cx.listener(|_, _, _, cx| cx.stop_propagation()))
        .child(adjust(Mark::In))
        .child(
          timecode(difference)
            .id("duration-delta")
            .role(gpui::Role::Label)
            .aria_label(detail.clone())
            .tooltip(hint(detail))
            .text_size(px(11.))
            .text_color(rgb(GOLD)),
        )
        .child(adjust(Mark::Out)),
    )
  }
}
