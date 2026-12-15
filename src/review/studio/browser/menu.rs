//! Right-click addresses the V1 cell under the pointer. Opening the menu
//! must not start a scrub, change the Inspector or select another shot.
use super::*;
use gpui::{Point, Size};
use serde_json::{Value, json};

pub(in crate::review::studio) struct SourceMenu {
  sequence: Option<String>,
  row: usize,
  shot: String,
  clip: usize,
  point: Point<Pixels>,
  highlighted: Option<Destination>,
}

impl SourceMenu {
  fn matches(&self, v: &Review) -> bool {
    v.preview.is_some()
      && self.sequence == v.tape.sequence_id
      && v.visible.get(self.row).is_some_and(|&key| {
        v.tape.placements.source(key) == self.clip && v.shot_id(key) == self.shot
      })
      && !v.studio.panels.cinema
      && v.require_sequence_seek().is_ok()
  }
}

fn placement(p: Point<Pixels>, size: Size<Pixels>) -> Point<Pixels> {
  let axis = |at: Pixels, max: Pixels, length: Pixels| {
    let margin = px(4.);
    let start = if at + length + margin <= max {
      at
    } else {
      at - length
    };
    start.min(max - margin - length).max(margin)
  };
  gpui::point(
    axis(p.x, size.width, px(228.)),
    axis(p.y, size.height, px(96.)),
  )
}

impl Review {
  pub(in crate::review) fn open_source_menu(
    &mut self,
    row: usize,
    point: Point<Pixels>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_sequence_seek()?;
    if self.studio.panels.cinema
      || self.loading
      || self.clock.editing(window)
      || self.panel_drag.is_some()
    {
      return Err("Show the timeline and finish the current interaction.".into());
    }
    let key = *self.visible.get(row).ok_or("Select a visible shot.")?;
    self.clear_skim(cx);
    self.studio.source_menu = Some(SourceMenu {
      sequence: self.tape.sequence_id.clone(),
      row,
      shot: self.shot_id(key).into(),
      clip: self.tape.placements.source(key),
      point,
      highlighted: None,
    });
    self.focus_player(window, cx);
    cx.notify();
    Ok(())
  }

  pub(in crate::review) fn check_source_menu(&mut self, window: &Window, cx: &mut Context<Self>) {
    if self.studio.source_menu.as_ref().is_some_and(|m| {
      !m.matches(self) || self.loading || !self.offscreen && !window.is_window_active()
    }) {
      self.close_source_menu(cx);
    }
  }

  pub(in crate::review) fn source_menu_state(&self) -> Value {
    let Some(m) = self.studio.source_menu.as_ref().filter(|m| m.matches(self)) else {
      return Value::Null;
    };
    json!({"shot_id":m.shot,"clip_id":self.library.clips[m.clip].segment_id,"highlighted":m.highlighted})
  }

  pub(in crate::review) fn close_source_menu(&mut self, cx: &mut Context<Self>) {
    if self.studio.source_menu.take().is_some() {
      cx.notify();
    }
  }

  fn choose_source(&mut self, to: Destination, window: &mut Window, cx: &mut Context<Self>) {
    let Some(menu) = self.studio.source_menu.take() else {
      return;
    };
    if menu.matches(self) {
      let result = self.reveal_pool_clip(menu.clip, to, cx);
      self.finish_navigation(result, window, cx);
    }
    cx.notify();
  }

  pub(in crate::review) fn source_menu_key(
    &mut self,
    event: &gpui::KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> bool {
    use Destination::*;
    let Some(menu) = &mut self.studio.source_menu else {
      return false;
    };
    match event.keystroke.key.as_str() {
      "up" | "down" => {
        menu.highlighted = Some(match menu.highlighted {
          _ if self.library.clips[menu.clip].image_sha256.is_some() => Clips,
          Some(Clips) => Files,
          Some(Files) => Clips,
          None if event.keystroke.key == "up" => Files,
          None => Clips,
        });
        cx.notify();
      }
      "enter" => {
        let to = menu.highlighted.unwrap_or_default();
        self.choose_source(to, window, cx);
      }
      _ => self.close_source_menu(cx),
    }
    true
  }

  pub(in crate::review) fn source_menu_overlay(
    &self,
    window: &Window,
    cx: &Context<Self>,
  ) -> Option<Div> {
    let menu = self.studio.source_menu.as_ref()?;
    let image = self.library.clips[menu.clip].image_sha256.is_some();
    let at = placement(menu.point, window.viewport_size());
    let choice = |id: &'static str, icon: Icon, title: &'static str, to: Destination| {
      let selected = menu.highlighted == Some(to);
      let button = div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(title)
        .w_full()
        .h(px(29.))
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .rounded(px(3.))
        .cursor_pointer()
        .when(selected, |d| d.bg(rgb(SELECTED)))
        .child(
          icon
            .glyph(if selected { ACCENT } else { MUTED })
            .size(px(16.)),
        )
        .child(title)
        .on_mouse_move(cx.listener(move |v, _, _, cx| {
          if let Some(menu) = &mut v.studio.source_menu
            && menu.highlighted != Some(to)
          {
            menu.highlighted = Some(to);
            cx.notify();
          }
        }))
        .on_click(cx.listener(move |v, _, w, cx| v.choose_source(to, w, cx)));
      #[cfg(feature = "visual-tests")]
      let button = button.child(self.measure_monitor(id));
      button
    };
    let card = div()
      .id("source-menu")
      .absolute()
      .occlude()
      .left(at.x)
      .top(at.y)
      .w(px(228.))
      .h(px(if image { 67. } else { 96. }))
      .bg(rgb(RAISED))
      .border_1()
      .border_color(rgb(BORDER))
      .shadow_md()
      .rounded(px(5.))
      .p_1()
      .child(
        div()
          .flex()
          .items_center()
          .gap_2()
          .h(px(26.))
          .px_2()
          .border_b_1()
          .border_color(rgb(BORDER))
          .child(
            div()
              .flex_1()
              .min_w(px(0.))
              .truncate()
              .text_color(rgb(ACCENT))
              .child(menu.shot.clone()),
          )
          .child(
            div()
              .flex_none()
              .text_color(rgb(MUTED))
              .child(format!("#{:03}", menu.clip + 1)),
          ),
      )
      .child(choice(
        "find-pool-clip",
        if image { Icon::Image } else { Icon::Filmstrip },
        if image {
          "Find image in Media Pool"
        } else {
          "Find clip in Media Pool"
        },
        Destination::Clips,
      ))
      .when(!image, |card| {
        card.child(choice(
          "find-pool-recording",
          Icon::MatchFile,
          "Find recording in Media Pool",
          Destination::Files,
        ))
      });
    let dismiss = div()
      .id("dismiss-source-menu")
      .absolute()
      .inset_0()
      .occlude()
      .on_any_mouse_down(cx.listener(|v, _, _, cx| {
        cx.stop_propagation();
        v.close_source_menu(cx);
      }));
    Some(div().absolute().inset_0().child(dismiss).child(card))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn menu_fits_near_the_last_shot_and_in_short_windows() {
    for width in [820., 1200.] {
      for height in [540., 815.] {
        for x in [1., width - 250., width - 2.] {
          for y in [2., height - 97., height - 1.] {
            let at = placement(gpui::point(px(x), px(y)), gpui::size(px(width), px(height)));
            assert!(at.x >= px(4.) && at.x + px(228.) <= px(width - 4.));
            assert!(at.y >= px(4.) && at.y + px(96.) <= px(height - 4.));
          }
        }
      }
    }
  }
}
