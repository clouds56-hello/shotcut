//! Inspect a person even when the current cut looks in another direction.
use super::*;
use crate::{model::Look, preview::Tile};
use review_core::{PanoramaFollow, SubjectFraming};

/// Release a menu and reject delayed clicks when its observation or
/// destination changes. A local person number can recur in another take.
#[derive(Clone, PartialEq)]
pub(crate) struct PeopleMenu {
  token: uuid::Uuid,
  at: Time,
  source: Id,
  source_at: Time,
  shown: Look,
}

// Avoid an orphaned card on an otherwise full last row. Keep space
// for the heading even when there is only one observation.
fn grid(width: f32, count: usize) -> (usize, f32) {
  let max_columns = ((width - 24.) / 102.).floor().clamp(1., 5.) as usize;
  let count = count.max(2);
  let columns = count.div_ceil(count.div_ceil(max_columns));
  let slot = ((width - 24.) / columns as f32).floor().clamp(86., 126.);
  (columns, slot)
}

impl Review {
  pub(crate) fn people_at_frame(&self) -> Option<PeopleMenu> {
    let m = &self.model;
    if self.transport.playing()
      || self.drag.is_some()
      || self.preview.held_token().is_some()
      || !self.preview.ready(m)
      || self.preview.current_slot() != Some(m.current())
    {
      return None;
    }
    let sample = self.preview.shown_targets(m)?;
    if sample.subjects.is_empty() {
      return None;
    }
    Some(PeopleMenu {
      token: m.status.token,
      at: m.current(),
      source: sample.source.clone(),
      source_at: sample.source_at,
      shown: self.preview.shown_panorama(m)?,
    })
  }

  pub(super) fn people_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
    let id = "view-people";
    let key = self.people_at_frame();
    let open = self.people_menu.is_some();
    let (label, color) = if key.is_some() {
      (
        "Choose a person    Follow someone in the full 360° recording, including outside this angle.",
        if open { MINT } else { TEXT },
      )
    } else if self.transport.playing() {
      (
        "Pause to choose a person    You can also click a visible person while playing.",
        DIM,
      )
    } else {
      ("No tracked people available on this frame", DIM)
    };
    icons::menu_trigger(id, label, open)
      .size(px(28.))
      .flex_none()
      .justify_center()
      .rounded(px(5.))
      .when(open, |b| b.bg(rgb(SELECTED)))
      .child(self.trace_control(id, row().child(Icon::People.draw(color, 17.))))
      .when(key.is_none(), |b| b.cursor_default())
      .when_some(key, |b, key| {
        b.hover(|s| s.bg(rgb(HOVER)))
          .on_click(cx.listener(move |v, _, _, c| {
            if v.people_at_frame().as_ref() == Some(&key) {
              v.people_menu = Some(key.clone());
              c.notify();
            }
          }))
      })
  }

  fn pick_person(
    &mut self,
    number: u32,
    menu: &PeopleMenu,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.people_menu.as_ref() != Some(menu) {
      return;
    }
    self.people_menu = None;
    cx.notify();
    if self.people_at_frame().as_ref() != Some(menu)
      || !self
        .preview
        .shown_targets(&self.model)
        .is_some_and(|sample| sample.subjects.iter().any(|p| p.id == number))
    {
      return;
    }
    let camera = menu
      .shown
      .follow_preview(PanoramaFollow::Person(number), &self.model);
    self.apply(
      Action::LookAround {
        camera: Some(camera),
      },
      window,
      cx,
    );
  }

  pub(super) fn people_choices(
    &self,
    menu: &PeopleMenu,
    left: f32,
    width: f32,
    height: f32,
    cx: &mut Context<Self>,
  ) -> Div {
    let Some(sample) = self.preview.shown_targets(&self.model) else {
      return div();
    };
    let Some(lens) = menu.shown.camera.panorama() else {
      return div();
    };
    let (columns, slot) = grid(width, sample.subjects.len());
    let side = slot - 14.;
    let panel = columns as f32 * slot + 14.;
    let top = if self.cinema { 60. } else { 101. };
    let mut rows = column()
      .id("panorama-people")
      .w_full()
      .max_h(px((height - top - 120.).max(112.)))
      .overflow_y_scroll();
    for group in sample.subjects.chunks(columns) {
      let mut cards = row()
        .justify_center()
        .flex_none()
        .w_full()
        .h(px(side + 37.));
      for subject in group {
        let number = subject.id;
        let selected = sample.selected == Some(number);
        let (state, help, tint) = match subject.framing {
          SubjectFraming::Inside { .. } => ("In view", "Inside this angle", MINT),
          SubjectFraming::Clipped { .. } => ("Edge", "Partly outside this angle", AMBER),
          SubjectFraming::Outside => ("Out", "Outside this angle", SOFT),
          _ => continue,
        };
        let tile = Tile::person(&menu.source, menu.source_at, number, lens.stitch);
        let thumb = self
          .inspector_thumbnails
          .observe(tile.clone(), self.source_tile(&tile, side, side));
        let content = column().gap(px(4.)).child(thumb).child(
          row()
            .w(px(side))
            .child(mono(format!("#{number}"), TEXT, 11.).overflow_hidden())
            .child(space())
            .child(txt(state, tint, 11.).flex_none()),
        );
        let key = menu.clone();
        let button = clickable(
          ("pick-person", number as usize),
          format!("Follow person #{number}    {help}. Keep the saved shot."),
        )
        .w(px(slot - 4.))
        .h(px(side + 32.))
        .flex_none()
        .rounded(px(6.))
        .justify_center()
        .border_1()
        .border_color(rgb(if selected { MINT } else { EDGE }))
        .bg(rgb(if selected { SELECTED } else { PANEL }))
        .hover(|s| s.bg(rgb(HOVER)).border_color(rgb(SOFT)))
        .child(self.trace_control(format!("pick-person-{number}"), content))
        .on_click(cx.listener(move |v, _, w, c| v.pick_person(number, &key, w, c)));
        cards = cards.child(div().w(px(slot)).flex_none().child(button));
      }
      rows = rows.child(cards);
    }
    let close = clickable("dismiss-people", "Close person picker    Esc")
      .size(px(24.))
      .justify_center()
      .rounded(px(4.))
      .hover(|s| s.bg(rgb(HOVER)))
      .child(self.trace_control("dismiss-people", row().child(Icon::Close.draw(SOFT, 14.))))
      .on_click(cx.listener(|v, _, _, c| {
        v.people_menu = None;
        c.notify()
      }));
    let header = row()
      .w_full()
      .h(px(31.))
      .flex_none()
      .gap(px(6.))
      .child(Icon::People.draw(MINT, 16.))
      .child(strong(
        if self.model.reference.is_some() {
          "Follow on B"
        } else {
          "Pick to follow"
        },
        TEXT,
        12.,
      ))
      .child(space())
      .when(panel > 320., |h| h.child(txt("Source", SOFT, 11.)))
      .child(mono(elapsed(menu.source_at), SOFT, 11.))
      .child(close);
    let content = column()
      .absolute()
      .top(px(top))
      .left(px(left + (width - panel) * 0.5))
      .w(px(panel))
      .px(px(8.))
      .pt(px(3.))
      .pb(px(4.))
      .rounded(px(9.))
      .border_1()
      .border_color(rgb(EDGE))
      .shadow_lg()
      .bg(rgb(RAISED))
      .occlude()
      .child(header)
      .child(rows);
    // An outside press dismisses the picker without touching the shot,
    // playhead or any of the controls underneath.
    div()
      .absolute()
      .inset_0()
      .child(div().absolute().inset_0().occlude().on_mouse_down(
        MouseButton::Left,
        cx.listener(|v, _, _, c| {
          v.people_menu = None;
          c.stop_propagation();
          c.notify()
        }),
      ))
      .child(content)
  }
}

#[cfg(test)]
mod tests {
  #[test]
  fn balance_short_rows_and_bound_the_visible_picker() {
    assert_eq!(super::grid(850., 8).0, 4);
    assert_eq!(super::grid(445., 5).0, 3);
    for w in [400., 445., 575., 850., 1930.] {
      for count in 1..=150 {
        let (columns, slot) = super::grid(w, count);
        assert!((2..=5).contains(&columns));
        assert!((102. ..=126.).contains(&slot));
        assert!(columns as f32 * slot + 14. <= w);
      }
    }
  }
}
