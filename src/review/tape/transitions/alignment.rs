//! The cyan line marks the edit. The amber X marks the blended interval.
use super::*;

impl Alignment {
  pub(in crate::review) fn label(self) -> &'static str {
    match self {
      Self::Overlap => "Overlap",
      Self::Start => "Start on cut",
      Self::Center => "Center on cut",
      Self::End => "End on cut",
    }
  }
}

impl Review {
  pub(super) fn alignment_controls(
    &self,
    point: EditPoint,
    shown: EditPoint,
    cx: &Context<Self>,
  ) -> Div {
    let choices = [
      (Alignment::Overlap, "align-overlap", Icon::Overlap),
      (Alignment::Start, "align-start", Icon::StartOnCut),
      (Alignment::Center, "align-center", Icon::CenterOnCut),
      (Alignment::End, "align-end", Icon::EndOnCut),
    ];
    let is_cut = point.transition.kind == TransitionKind::Cut;
    div()
      .flex()
      .h(px(26.))
      .items_center()
      .gap_1()
      .child(div().flex_1().text_color(rgb(MUTED)).child(
        if is_cut && shown.transition.duration_ms == 0 {
          "Alignment"
        } else {
          shown.transition.alignment.label()
        },
      ))
      .children(choices.map(|(alignment, id, icon)| {
        let active =
          shown.transition.kind != TransitionKind::Cut && alignment == shown.transition.alignment;
        let label = alignment.label();
        let result = point.aligned(alignment, true);
        let offer_trim = result.is_err() && self.tape.timing().can_make_room(point, alignment);
        let description = match &result {
          Err(_) if offer_trim => "Needs more media. Preview a trim before applying.".into(),
          Err(_) if !alignment.is_overlap() => {
            "No room between the adjacent edits, even after trimming.".into()
          }
          Err(error) => error.clone(),
          Ok(next) => {
            let delta = i128::from(point.transition.ripple_ms()) - i128::from(next.ripple_ms());
            let timing = if alignment.is_overlap() {
              "Overlap trims".to_owned()
            } else {
              format!("Fixed cut {}", format_time(point.anchor()))
            };
            let change = if delta == 0 {
              String::new()
            } else {
              format!(" · Timeline {delta:+} ms")
            };
            let action = if is_cut {
              "Add dissolve"
            } else if next.duration_ms < point.transition.duration_ms {
              "Shorten to fit"
            } else {
              "Duration"
            };
            format!(
              "{timing}{change}\n{action} {} ms · Max {} ms",
              next.duration_ms,
              point.limits.get(alignment)
            )
          }
        };
        let button = icon_button(id, icon, active, format!("{label}    {description}"))
          .h(px(23.))
          .w(px(31.))
          .when(alignment.is_overlap(), |b| b.mr_1());
        if result.is_err() && !offer_trim {
          return button.cursor_default().opacity(0.32);
        }
        let button = button.when(offer_trim, |b| {
          b.child(
            div()
              .absolute()
              .right(px(1.))
              .bottom(px(1.))
              .size(px(4.))
              .rounded_full()
              .bg(rgb(TRANSITION)),
          )
        });
        if !self.can_edit_transition() {
          return button
            .cursor_default()
            .opacity(if active { 1. } else { 0.45 });
        }
        #[cfg(feature = "visual-tests")]
        let button = button.when(self.offscreen, |b| b.child(self.measure_monitor(id)));
        button.on_click(cx.listener(move |v, _, w, cx| {
          v.focus_player(w, cx);
          if let Ok(next) = &result {
            v.commit_transition(point, *next, cx);
          } else {
            v.open_trim(point, alignment, cx);
          }
        }))
      }))
  }
}

pub(super) fn cut_line(view: Viewport, point: EditPoint, width: f32, height: f32) -> Option<Div> {
  if point.transition.alignment.is_overlap() || !view.contains(point.anchor()) {
    return None;
  }
  let x = (view.fraction(point.anchor()) as f32 * width).round();
  Some(
    div()
      .absolute()
      .left(px(x - 1.))
      .top_0()
      .w(px(2.))
      .h(px(height))
      .bg(rgb(ACCENT))
      .child(
        div()
          .absolute()
          .bottom_0()
          .left(px(-4.))
          .w(px(10.))
          .h(px(4.))
          .bg(rgb(ACCENT)),
      ),
  )
}
