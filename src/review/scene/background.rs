//! Only the isolated input pane gets a backdrop. Keep the decoded frame
//! alive across swatch changes, including while paused and magnified.
use super::*;
use gpui::{Bounds, fill, point};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Background {
  #[default]
  Grid,
  Black,
  White,
  Alpha,
}

impl Background {
  pub(super) fn is_grid(&self) -> bool {
    *self == Self::Grid
  }

  fn surface(self, swatch: bool) -> Div {
    let color = match self {
      Self::Black | Self::Alpha => 0,
      Self::White => 0xffffff,
      Self::Grid => 0x41444a,
    };
    div()
      .absolute()
      .inset_0()
      .bg(rgb(color))
      .when(swatch && self == Self::Alpha, |d| {
        d.flex()
          .items_center()
          .justify_center()
          .child(div().size(px(8.)).rounded_full().bg(rgb(0xffffff)))
      })
      .when(self == Self::Grid, |d| {
        d.child(
          canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
              // Paint in source coordinates so the grid tracks the input on zoom.
              let (columns, rows) = if swatch { (2, 2) } else { (32, 18) };
              let width = bounds.size.width / columns as f32;
              let height = bounds.size.height / rows as f32;
              let pos = |x, y| {
                bounds.origin + point((width * x as f32).round(), (height * y as f32).round())
              };
              for y in 0..rows {
                for x in ((y % 2)..columns).step_by(2) {
                  let rect = Bounds::from_corners(pos(x, y), pos(x + 1, y + 1));
                  window.paint_quad(fill(rect, rgb(if swatch { 0xb6bcc2 } else { 0x5b5f65 })))
                }
              }
            },
          )
          .absolute()
          .inset_0()
          .size_full(),
        )
      })
  }

  pub(super) fn input(self, image: std::sync::Arc<gpui::RenderImage>) -> Div {
    self
      .surface(false)
      .overflow_hidden()
      .child(fitted_frame(image))
  }
}

impl Review {
  fn layer_background(&self) -> Option<Background> {
    match self.layer_comparison() {
      Some(track)
        if track != "primary"
          && self.tape.layers.pin_preview.is_none()
          && !self.tape.layers.contribution =>
      {
        Some(self.tape.layers.background)
      }
      _ => None,
    }
  }

  pub(in crate::review) fn show_layer_alpha(&self) -> bool {
    self.layer_background() == Some(Background::Alpha)
  }

  pub(in crate::review) fn layer_background_state(&self) -> Value {
    json!(self.layer_background())
  }

  pub(super) fn layer_background_buttons(&self, cx: &Context<Self>) -> Div {
    let swatch = |background: Background, id: &'static str, tip: &'static str| {
      let selected = self.tape.layers.background == background;
      let button = div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(tip)
        .aria_description(if selected {
          "Selected"
        } else {
          "Changes only the input preview"
        })
        .tooltip(hint(tip))
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .size(px(22.))
        .rounded(px(3.))
        .border_1()
        .border_color(rgb(if selected { ACCENT } else { BASE }))
        .when(selected, |b| b.bg(rgb(SELECTED)))
        .hover(|b| b.bg(rgb(BORDER)))
        .child(
          div()
            .relative()
            .size(px(14.))
            .rounded(px(2.))
            .overflow_hidden()
            .border_1()
            .border_color(rgb(MUTED))
            .child(background.surface(true)),
        )
        .on_click(cx.listener(move |v, _, window, cx| {
          v.tape.layers.background = background;
          v.focus_player(window, cx);
          cx.notify();
        }));
      layers::measured(self, id, button)
    };
    div()
      .flex()
      .flex_none()
      .gap(px(2.))
      .child(swatch(
        Background::Grid,
        "input-grid",
        "Inspect transparency on a checkerboard",
      ))
      .child(swatch(
        Background::Black,
        "input-black",
        "Inspect the input on black",
      ))
      .child(swatch(
        Background::White,
        "input-white",
        "Inspect the input on white",
      ))
      .child(swatch(
        Background::Alpha,
        "input-alpha",
        "Show input alpha · White is opaque, black is transparent",
      ))
  }
}
