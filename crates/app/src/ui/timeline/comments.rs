use super::*;

impl Review {
  /// Cluster nearby anchors in screen space. Zoom reveals individual times.
  /// A repeated click cycles through coincident comments in update order.
  pub(super) fn comment_marks(
    &self,
    layout: Layout,
    duration: Time,
    cx: &mut Context<Self>,
  ) -> Vec<Div> {
    if self.model.source.is_some() || duration == Time::ZERO || self.model.reference_only() {
      return Vec::new();
    }
    let marks = &self.comments.inbox.marks;
    let x = |mark: &crate::review::discussion::Mark| {
      layout.x((mark.point.at.as_seconds() / duration.as_seconds()) as f32)
    };
    let mut start = marks.partition_point(|mark| x(mark) < 0.);
    let mut pins = Vec::new();
    while start < marks.len() && x(&marks[start]) < layout.width {
      let at = x(&marks[start]);
      let left = (at - 8.).clamp(0., (layout.width - 16.).max(0.));
      let end =
        start + marks[start..].partition_point(|mark| x(mark) < (left + 24.).min(layout.width));
      let group = &marks[start..end];
      let current = group
        .iter()
        .position(|mark| Some(mark.id) == self.comments.inbox.location.selected);
      let target = &group[current.map_or(0, |here| (here + 1) % group.len())];
      let id = target.id;
      let point = target.point.clone();
      let color = if current.is_some() && self.reading_comments() {
        MINT
      } else {
        AMBER
      };
      let title = if group.len() > 1 {
        format!(
          "{} comments · Show {} of {}",
          group.len(),
          current.map_or(1, |i| (i + 1) % group.len() + 1),
          group.len()
        )
      } else {
        format!(
          "Comment · {} · {}",
          self.model.label(&point.shot),
          elapsed(point.at)
        )
      };
      let pin = clickable(SharedString::from(format!("marker-{id}")), title)
        .size(px(16.))
        .justify_center()
        .rounded(px(4.))
        .hover(|s| s.bg(rgb(HOVER)))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |v, _, w, c| {
          v.apply(Action::ShowThread { id }, w, c);
          v.apply(
            Action::VisitPoint {
              point: Box::new(point.clone()),
            },
            w,
            c,
          );
        }));
      let pin = if group.len() > 1 {
        let count = if group.len() > 99 {
          "99+".to_owned()
        } else {
          group.len().to_string()
        };
        pin.child(
          div()
            .min_w(px(14.))
            .h(px(14.))
            .rounded(px(4.))
            .bg(rgb(color))
            .flex()
            .flex_none()
            .justify_center()
            .items_center()
            .text_size(px(if group.len() > 99 { 8. } else { 10. }))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(BG))
            .child(count),
        )
      } else {
        pin.child(
          div()
            .size(px(9.))
            .rounded_full()
            .border_1()
            .border_color(rgb(BG))
            .bg(rgb(color)),
        )
      };
      pins.push(self.trace_control(
        format!("comment-mark-{id}"),
        div().absolute().left(px(left)).top(px(15.)).child(pin),
      ));
      start = end;
    }
    pins
  }
}
