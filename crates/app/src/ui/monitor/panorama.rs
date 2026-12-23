//! Monitor-only controls. The A side and the shot in the project retain
//! their taking cameras. Only the working pane follows the inspection.
use super::*;
use crate::model::Look;
use review_core::{Camera, Horizon, Projection, Stitch};

impl Review {
  pub(super) fn panorama_controls(&self, shown: Look, width: f32, cx: &mut Context<Self>) -> Div {
    let cam = shown.camera;
    let Some(view) = cam.panorama() else {
      return div();
    };
    let manual = self
      .model
      .look
      .as_ref()
      .is_some_and(|v| v.matches(shown.placement.as_ref(), &shown.shot));
    let action = |camera| Action::LookAround {
      camera: Some(camera),
    };
    let center = |yaw| {
      action(Camera {
        yaw,
        projection: Projection::Panorama(review_core::Panorama {
          horizon: Horizon::Body,
          stitch: view.stitch,
          ..Default::default()
        }),
        ..Default::default()
      })
    };
    let (horizon, next) = match view.horizon {
      Horizon::Level => ("Level", Horizon::Locked),
      Horizon::Locked => ("Lock", Horizon::Body),
      Horizon::Body => ("Body", Horizon::Level),
    };
    let water = view.stitch == Stitch::Water;
    let yaw = cam.yaw.rem_euclid(360.);
    let centered = view.horizon == Horizon::Body && cam.pitch.abs() < 0.1;
    let seam = centered && ((yaw % 180.) - 90.).abs() < 0.1;
    let toggle = |lens| {
      action(Camera {
        projection: Projection::Panorama(lens),
        ..cam
      })
    };
    let mut bar = row()
      .h(px(34.))
      .flex_none()
      .justify_center()
      .gap(px(if width > 560. { 7. } else { 3. }))
      .px(px(4.))
      .overflow_hidden();
    let compact = width < 482.;
    let indicator = if manual {
      if self.model.reference.is_some() {
        "B · Free look"
      } else {
        "Free look"
      }
    } else {
      "360°"
    };
    if !compact {
      bar = bar.child(strong(indicator, if manual { AMBER } else { MINT }, 11.));
    }
    let value = if width > 580. {
      format!(
        "{:+.0}°  {:+.0}°   {:.0}° FOV",
        cam.yaw,
        cam.pitch,
        view.fov_at(cam.zoom)
      )
    } else {
      format!("{:.0}° FOV", view.fov_at(cam.zoom))
    };
    if width > 355. {
      bar = bar.child(mono(value, TEXT, 11.)).child(rule());
    }
    for (id, glyph, label, text, active, op) in [
      (
        "view-front",
        Icon::LookFront,
        "Look through front lens    Center the picture with camera roll",
        "Front",
        centered && yaw.min(360. - yaw) < 0.1,
        center(0.),
      ),
      (
        "view-rear",
        Icon::LookRear,
        "Look through rear lens    Center the picture with camera roll",
        "Rear",
        centered && (yaw - 180.).abs() < 0.1,
        center(180.),
      ),
      (
        "view-seam",
        Icon::Seam,
        "Inspect the lens boundary    Click again for the opposite side. Toggle Water to compare.",
        "Seam",
        seam,
        center(if seam && yaw < 180. { -90. } else { 90. }),
      ),
      (
        "view-horizon",
        Icon::Level,
        "Cycle horizon    Level follows heading, Lock holds the initial heading, Body follows the mount",
        horizon,
        view.horizon != Horizon::Body,
        toggle(review_core::Panorama {
          horizon: next,
          ..view
        }),
      ),
      (
        "view-water",
        Icon::Water,
        "Toggle underwater refraction    Uncovered angles stay black. Uses an estimate without a saved fit.",
        "Water",
        water,
        toggle(review_core::Panorama {
          stitch: if water { Stitch::Air } else { Stitch::Water },
          ..view
        }),
      ),
      (
        "view-return",
        Icon::Reset,
        "Return to the saved view    Double-click the picture",
        "",
        manual,
        Action::LookAround { camera: None },
      ),
    ] {
      let color = if active { MINT } else { TEXT };
      let show = match id {
        "view-horizon" => width > 258.,
        "view-water" => width > 495.,
        "view-seam" => width > 605.,
        _ => width > 710. && !text.is_empty(),
      };
      let content = row()
        .gap_1()
        .child(glyph.draw(color, 15.))
        .when(show, |item| item.child(txt(text, color, 11.)));
      bar = bar.child(
        clickable(id, label)
          .h(px(26.))
          .px(px(6.))
          .flex_none()
          .rounded(px(5.))
          .when(active, |b| b.bg(rgb(SELECTED)))
          .hover(|s| s.bg(rgb(HOVER)))
          .child(self.trace_control(id, content))
          .on_click(cx.listener(move |v, _, w, c| v.apply(op.clone(), w, c))),
      );
    }
    if width > 932. {
      let help = if self.image_zoom.scale != Scale::Fit {
        "Fit to turn · Z"
      } else {
        "Drag to turn · Scroll to zoom"
      };
      bar = bar.child(rule()).child(txt(help, SOFT, 11.));
    }
    bar
  }
}
