//! Index the planes from the same sample the viewer is showing. World Z
//! comes from the authored pose. Separating screen planes is only a guide.
use super::*;
use crate::render::observer::Drawing;
use gpui::rgba;

const WORLD: u32 = 0xb7a4ff;
const SCREEN: u32 = 0x9acbff;

fn label(name: String, color: u32) -> Div {
  div()
    .px(px(4.))
    .text_size(px(11.))
    .text_color(rgb(color))
    .child(name)
}

impl Review {
  pub(super) fn observer_layers(
    &self,
    drawing: &Drawing,
    width: Pixels,
    cx: &Context<Self>,
  ) -> Option<Div> {
    let stage = self.tape.recipe.scene.as_deref()?;
    if width < px(394.) || drawing.layers.is_empty() || drawing.at_ms != self.scene_time() {
      return None;
    }
    let selected = self.observer_track(drawing.at_ms);
    let world = drawing.layers.iter().filter(|l| l.world).count();
    let screen = drawing.layers.len() - world;
    let separated = drawing.lens.spread && drawing.layers.iter().any(|l| !l.world && l.track > 1);
    // Preserve individual layer targets with the shot breakdown and the
    // inspector both open. Leave room for the observer controls on the left.
    let reserve = if drawing.lens.perspective == Perspective::Canvas {
      161.
    } else if width < px(600.) {
      196.
    } else {
      275.
    };
    let labels = if world > 0 { 45. } else { 0. }
      + if screen == 0 {
        0.
      } else if separated {
        96.
      } else {
        51.
      };
    let room = f32::from(width) - reserve - labels - 10.;
    let button_width = ((room / drawing.layers.len() as f32).floor() - 2.).min(30.);
    let dense = button_width
      < if drawing.layers.iter().any(|l| l.track >= 10) {
        28.
      } else {
        24.
      };
    let mut bar = div()
      .absolute()
      .right(px(10.))
      .top(px(10.))
      .flex()
      .items_center()
      .gap(px(2.))
      .h(px(33.))
      .px(px(4.))
      .bg(rgba(0x10161bf1))
      .border_1()
      .border_color(rgb(BORDER))
      .rounded(px(5.))
      .occlude();
    for (fixed, count, name, color) in [
      (false, world, "World", WORLD),
      (
        true,
        screen,
        if separated {
          "Screen · spaced"
        } else {
          "Screen"
        },
        SCREEN,
      ),
    ] {
      if count == 0 {
        continue;
      }
      if dense {
        bar = bar.child(label(format!("{count} {name}"), color));
        continue;
      }
      bar = bar.child(label(name.to_owned(), color));
      // Keep button positions stable while the eye goes around the back.
      let mut slots: Vec<_> = drawing
        .layers
        .iter()
        .filter(|l| l.world != fixed)
        .map(|l| l.track)
        .collect();
      slots.sort_unstable();
      for slot in slots.into_iter().rev() {
        let (id, title, z) = if slot == 1 {
          (
            "primary".to_owned(),
            "Primary picture",
            stage.primary.pose_at(drawing.at_ms).z,
          )
        } else {
          let track = stage.tracks.get(slot - 2)?;
          let input = track.at(drawing.at_ms)?;
          let pose = input.surface.pose_at(drawing.at_ms - input.start_ms);
          (input.id.clone(), self.layer_title(track, input), pose.z)
        };
        let space = if !fixed {
          format!("World  ·  Z {z:+.2}")
        } else if separated && slot > 1 {
          "Screen  ·  The line leads back to its original position".to_owned()
        } else {
          "Screen  ·  Attached to the camera".to_owned()
        };
        let tip = format!("Inspect V{slot}  ·  {title}\n{space}");
        let active = selected == Some(slot);
        let b = div()
          .id(("observer-track", slot))
          .role(gpui::Role::Button)
          .aria_label(tip.clone())
          .tooltip(hint(tip))
          .flex_none()
          .flex()
          .items_center()
          .justify_center()
          .w(px(button_width))
          .h(px(23.))
          .rounded(px(3.))
          .text_size(px(11.))
          .cursor_pointer()
          .bg(rgb(if active { color } else { RAISED }))
          .text_color(rgb(if active { BASE } else { color }))
          .hover(move |b| b.bg(rgb(if active { TEXT } else { SELECTED })))
          .child(format!("V{slot}"))
          .on_click(cx.listener(move |v, _, w, cx| {
            // Refuse stale controls across a cut, a reload or a fast seek.
            if v.active_observer_layer(slot).as_deref() == Some(&id) {
              v.select_layer(id.clone(), w, cx)
            }
            cx.stop_propagation();
          }));
        #[cfg(feature = "visual-tests")]
        let b = b.child(self.measure_monitor(&format!("observer-track-{slot}")));
        bar = bar.child(b);
      }
    }
    Some(bar)
  }

  pub(super) fn active_observer_layer(&self, slot: usize) -> Option<String> {
    let d = self.studio.monitor.as_ref()?.drawing.as_deref()?;
    if self.external_lens() != Some(d.lens)
      || d.at_ms != self.scene_time()
      || !d.layers.iter().any(|l| l.track == slot)
    {
      return None;
    }
    let stage = self.tape.recipe.scene.as_ref()?;
    if slot == 1 {
      return Some("primary".into());
    }
    let track = stage.tracks.get(slot.checked_sub(2)?)?;
    Some(track.at(d.at_ms)?.id.clone())
  }
}
