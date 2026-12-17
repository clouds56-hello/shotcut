//! Show the complete isolated input without seeking a very short placement.
//! Only request a large image once the pointer rests on the placement.
use super::*;
use gpui::WeakEntity;

struct Preview {
  review: WeakEntity<Review>,
  id: String,
  text: String,
}

impl Render for Preview {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let frame = self.review.upgrade().and_then(|editor| {
      let v = editor.read(cx);
      if v.transport_rate() != 0. || v.tape.dragging() || v.scrub.is_some() {
        return None;
      }
      let p = v
        .tape
        .recipe
        .scene
        .as_deref()?
        .entries()
        .find(|p| p.id == self.id)?;
      let end = p.end_ms.min(v.tape.duration());
      if p.start_ms >= end {
        return None;
      }
      let at = p.start_ms + (end - p.start_ms) / 2;
      let key = v.layer_poster_key(p);
      v.thumbnails
        .layer_poster(&key, at, 256., || v.layer_input(p), window, cx)
    });
    div()
      .w(px(274.))
      .flex()
      .flex_col()
      .gap_1()
      .p_2()
      .rounded(px(5.))
      .border_1()
      .border_color(rgb(BORDER))
      .bg(rgb(RAISED))
      .text_color(rgb(TEXT))
      .text_xs()
      .when_some(frame, |d, f| {
        let size = f.size(0);
        let height = (256. * size.height.0 as f32 / size.width.0.max(1) as f32).clamp(32., 144.);
        d.child(
          div()
            .relative()
            .w(px(256.))
            .h(px(height))
            .overflow_hidden()
            .bg(rgb(BASE))
            .child(fitted_frame(f)),
        )
      })
      .child(self.text.clone())
  }
}

pub(super) fn picture(
  review: WeakEntity<Review>,
  id: String,
  text: String,
) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static {
  move |_, cx| {
    cx.new(|_| Preview {
      review: review.clone(),
      id: id.clone(),
      text: text.clone(),
    })
    .into()
  }
}
