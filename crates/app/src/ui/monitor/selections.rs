//! A recording can contain many overlapping or adjacent selections.
//! Draw coverage above the seek rail and leave pointer handling to it.
use super::*;
use std::sync::Arc;

pub(super) fn selection_marks(
  ranges: Arc<[(Time, Time)]>,
  duration: f64,
  at: Time,
) -> impl IntoElement {
  canvas(
    |_, _, _| (),
    move |bounds, _, window, _| {
      let width = f32::from(bounds.size.width);
      let x = |t: Time| (t.as_seconds() / duration) as f32 * width;
      let mut painted = 0.;
      for &(start, end) in ranges.iter() {
        let a = x(start).floor().max(painted);
        let b = x(end).ceil().min(width);
        if b <= a {
          continue;
        }
        let color = if start <= at && at < end { MINT } else { BLUE };
        window.paint_quad(fill(
          Bounds::new(
            bounds.origin + point(px(a), px(0.)),
            size(px((b - a - 1.).max(1.)), bounds.size.height),
          ),
          rgb(color),
        ));
        painted = b;
      }
    },
  )
  .absolute()
  .left_0()
  .top(px(-6.))
  .w_full()
  .h(px(3.))
}
