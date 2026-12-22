//! History compares authored settings. A separate fixed-height row
//! follows the actual frame without moving the list of destinations.
use super::*;
use crate::preview::DisplayedCamera;
use crate::ui::camera;

fn setting_value(sample: &DisplayedCamera, part: Part) -> String {
  let c = sample.camera;
  match part {
    Part::Lens => c.lens.map_or_else(
      || "Off".to_owned(),
      |lens| {
        format!(
          "Aperture {} · Focus {}",
          camera::PUPIL.format(lens.aperture),
          camera::FOCUS.format(lens.focus_distance)
        )
      },
    ),
    _ => format!(
      "{} · Yaw {:.1}° · Pitch {:.1}°",
      camera::zoom_label(c.zoom),
      c.yaw,
      c.pitch
    ),
  }
}

impl Review {
  pub(super) fn displayed_setting(&self, side: Side, at: &Address) -> Div {
    let a = side == Side::Published;
    let key = if a {
      "history-optics-a"
    } else {
      "history-optics-b"
    };
    let pin = self.versions.filtered_placement(&self.model);
    let mut samples = self
      .preview
      .shown_optics(a)
      .iter()
      .filter(|v| v.shot == at.object && pin.is_none_or(|id| v.placement.as_ref() == Some(id)));
    let label = row()
      .h(px(18.))
      .w_full()
      .flex_none()
      .overflow_hidden()
      .gap_1()
      .child(strong(if a { "A" } else { "B" }, if a { BLUE } else { MINT }, 11.).flex_none())
      .child(Icon::Monitor.draw(SOFT, 13.))
      .child(txt("Frame", SOFT, 10.5).flex_none());
    let (label, tip) = match (samples.next(), samples.next()) {
      (Some(outgoing), Some(incoming)) => {
        let tip = format!(
          "Outgoing at {}    {}\nIncoming · {}    {}",
          elapsed(outgoing.at),
          setting_value(outgoing, at.part),
          elapsed(incoming.at),
          setting_value(incoming, at.part)
        );
        let values = |sample: &DisplayedCamera| {
          let c = sample.camera;
          if at.part == Part::Lens {
            c.lens.map_or_else(
              || "Off".to_owned(),
              |l| {
                format!(
                  "{} / {}",
                  camera::PUPIL.format(l.aperture),
                  camera::FOCUS.format(l.focus_distance)
                )
              },
            )
          } else {
            camera::zoom_label(c.zoom)
          }
        };
        (
          label.child(mono(
            format!("{} → {}", values(outgoing), values(incoming)),
            TEXT,
            10.5,
          )),
          tip,
        )
      }
      (Some(sample), None) => {
        let c = sample.camera;
        let tip = format!(
          "Displayed frame · Shot time {}    {}",
          elapsed(sample.at),
          setting_value(sample, at.part)
        );
        let row = if at.part == Part::Lens {
          if let Some(l) = c.lens {
            label
              .child(Icon::Aperture.draw(camera::PUPIL.tint, 13.))
              .child(mono(
                camera::PUPIL.format(l.aperture),
                camera::PUPIL.tint,
                11.,
              ))
              .child(Icon::Focus.draw(camera::FOCUS.tint, 13.))
              .child(mono(
                camera::FOCUS.format(l.focus_distance),
                camera::FOCUS.tint,
                11.,
              ))
          } else {
            label.child(txt("Off", SOFT, 11.))
          }
        } else {
          label.child(mono(
            format!(
              "{} · {:.1}° / {:.1}°",
              camera::zoom_label(c.zoom),
              c.yaw,
              c.pitch
            ),
            TEXT,
            11.,
          ))
        };
        (row, tip)
      }
      _ => (
        label.child(txt("Outside shot", DIM, 11.)),
        "The inspected shot is absent from this displayed picture.".to_owned(),
      ),
    };
    let who = if a { "A · Reference" } else { "B · Current" };
    let tip = format!("{who}    {tip}");
    let readout = icons::hinted(label, key, tip.clone()).aria_label(tip);
    self.trace_control(key, div().w_full().flex_none().child(readout))
  }
}
