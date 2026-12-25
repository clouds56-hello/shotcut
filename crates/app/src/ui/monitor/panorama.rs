//! Monitor-only controls. The A side and the shot in the project retain
//! their taking cameras. Only the working pane follows the inspection.
use super::super::camera::zoom_response;
use super::*;
use crate::model::Look;
use review_core::{Camera, Horizon, PanoramaFollow, Projection, Stitch, ZoomResponse};

/// Only show handles while inspecting a paused picture. They are painted
/// after the surface, never into a thumbnail, comparison side or export.
pub(super) fn brackets(window: &mut Window, rect: Rect, targets: &crate::preview::PanoramaTargets) {
  let [w, h] = [rect.size.width, rect.size.height].map(|x| f32::from(x).max(1.));
  for p in &targets.people {
    let [x, y] = p.center;
    let [dx, dy] = p.half_size;
    let mut lines = Vec::with_capacity(8);
    for sx in [-1., 1.] {
      for sy in [-1., 1.] {
        let a = x + sx * (dx + 4. / w);
        let b = y + sy * (dy + 4. / h);
        lines.push(([a, b], [a - sx * (6. / w).min(dx + 2. / w), b]));
        lines.push(([a, b], [a, b - sy * (6. / h).min(dy + 2. / h)]));
      }
    }
    let color = if targets.selected == Some(p.id) {
      0x65ffccff
    } else {
      0xf6f9ffda
    };
    path(window, rect, lines.iter().copied(), 0x0c1736b0, 3.);
    path(window, rect, lines, color, 1.4);
  }
}

impl Review {
  pub(super) fn panorama_controls(&self, shown: Look, width: f32, cx: &mut Context<Self>) -> Div {
    let cam = shown.camera;
    let Some(view) = cam.panorama() else {
      return div();
    };
    let inspection = self
      .model
      .look
      .as_ref()
      .filter(|v| v.covers(shown.placement.as_ref(), &shown.shot));
    let manual = inspection.is_some();
    let angles = self
      .preview
      .shown_inspection(&self.model)
      .and_then(|lens| lens.panorama_angles);
    let corrected = angles.is_some_and(|a| a.panini > 0.);
    let comparing = self.model.panorama_pair();
    let compare = comparing || self.preview.can_compare_panorama(&self.model);
    let targets = self.preview.shown_targets(&self.model);
    let width = width - if compare { 34. } else { 0. } - if targets.is_some() { 34. } else { 0. };
    let free = manual && view.follow.is_none();
    let show_projection = free && width > 470.;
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
    let following = view.follow;
    let prefix = if self.model.reference.is_some() {
      "B · "
    } else {
      ""
    };
    let state = match following {
      Some(PanoramaFollow::Ahead) => {
        if targets.is_some_and(|t| t.travel_yaw.is_some()) {
          if targets.is_some_and(|t| t.leader.is_some()) {
            "Auto · Travel"
          } else {
            "Travel"
          }
        } else if targets.is_some_and(|t| t.leader.is_some()) {
          "Auto"
        } else {
          "Ahead"
        }
      }
      Some(PanoramaFollow::Person(_)) => {
        if targets.is_some_and(|t| t.holding) {
          "Lost · Hold"
        } else {
          "Following"
        }
      }
      None if show_projection => {
        if corrected {
          "Free look · Panini"
        } else {
          "Free look · Linear"
        }
      }
      None if manual => "Free look",
      None if shown.placement.is_some() => "Cut",
      None if self.model.project.shot(&shown.shot).is_ok() => "Shot",
      None => "360°",
    };
    if width > 342. {
      let tint = if manual && following.is_none() || targets.is_some_and(|t| t.holding) {
        AMBER
      } else {
        MINT
      };
      let label = match following {
        Some(PanoramaFollow::Person(id)) if width > 425. => format!("{prefix}{state} #{id}"),
        _ => format!("{prefix}{state}"),
      };
      // Crossing the wide-angle threshold must not move the controls
      // under the pointer while the reviewer continues to zoom.
      bar = bar.child(strong(label, tint, 11.).when(show_projection, |s| {
        s.w(px(if prefix.is_empty() { 98. } else { 117. }))
      }));
    }
    let value = if width > 707. {
      format!(
        "{:+4.0}°  {:+3.0}°  {:3.0}° FOV",
        super::super::panorama_yaw(cam),
        cam.pitch,
        view.fov_at(cam.zoom)
      )
    } else {
      format!("{:3.0}° FOV", view.fov_at(cam.zoom))
    };
    if show_projection || width > if targets.is_some() { 528. } else { 355. } {
      let reading = mono(value, TEXT, 11.);
      bar = if let Some(a) = angles {
        let projection = if corrected {
          "Panini reduces edge stretching in wide free look. The saved camera stays unchanged."
        } else {
          "Perspective"
        };
        let hint = format!(
          "{:.1}° horizontal · {:.1}° vertical    {projection}",
          a.horizontal_fov, a.vertical_fov
        );
        bar.child(super::super::icons::hinted(
          reading,
          "view-panorama-fov",
          hint,
        ))
      } else {
        bar.child(reading)
      };
      bar = bar.child(rule());
    }
    if targets.is_some() {
      bar = bar.child(self.people_button(cx));
      let auto = following == Some(PanoramaFollow::Ahead);
      let label = if auto {
        "Stop auto follow    Click a person to follow them. Drag to look around."
      } else {
        "Follow ahead    Click a person to follow them through continuous shots. Double-click for the saved camera."
      };
      let next = action(if auto {
        cam.with_follow(None)
      } else {
        shown.follow_preview(PanoramaFollow::Ahead, &self.model)
      });
      let id = "view-follow";
      bar = bar.child(
        clickable(id, label)
          .h(px(26.))
          .px(px(6.))
          .flex_none()
          .rounded(px(5.))
          .when(following.is_some(), |b| b.bg(rgb(SELECTED)))
          .hover(|s| s.bg(rgb(HOVER)))
          .child(
            self.trace_control(
              id,
              row()
                .child(Icon::FollowPerson.draw(if following.is_some() { MINT } else { TEXT }, 16.)),
            ),
          )
          .on_click(cx.listener(move |v, _, w, c| v.apply(next.clone(), w, c))),
      );

      let on = view.auto_zoom.is_some();
      let config = view
        .auto_zoom
        .or_else(|| inspection.and_then(Look::zoom_settings))
        .or_else(|| {
          self
            .model
            .project
            .shot(&shown.shot)
            .ok()?
            .camera
            .panorama()?
            .auto_zoom
        })
        .unwrap_or_default();
      let switch = match config.response {
        ZoomResponse::Smooth => ZoomResponse::Quick,
        ZoomResponse::Quick => ZoomResponse::Smooth,
      };
      let response = zoom_response(config.response);
      let alternate = zoom_response(switch);
      let label = if on {
        format!(
          "Hold current zoom    {response} · {:.1}% target height. Option-click for {alternate}. Scroll to set zoom manually.",
          config.target_height * 100.
        )
      } else {
        let action = if following.is_some() {
          "Enable auto zoom"
        } else {
          "Follow ahead with auto zoom"
        };
        format!(
          "{action}    {response} · {:.1}% target height. Scroll to take over.",
          config.target_height * 100.
        )
      };
      let next = if on {
        cam.with_auto_zoom(None)
      } else {
        cam
          .with_follow(following.or(Some(PanoramaFollow::Ahead)))
          .with_auto_zoom(Some(config))
      };
      let id = "view-auto-zoom";
      let color = if on { MINT } else { TEXT };
      let content = row()
        .gap(px(4.))
        .child(Icon::AutoZoom.draw(color, 16.))
        .when(on && width > 650., |row| {
          row.child(txt(response, color, 11.))
        })
        .when(width > 460., |row| {
          row.child(mono(super::super::camera::zoom_label(cam.zoom), color, 11.).min_w(px(40.)))
        });
      bar = bar.child(
        clickable(id, label)
          .h(px(26.))
          .px(px(6.))
          .flex_none()
          .rounded(px(5.))
          .when(on, |b| b.bg(rgb(SELECTED)))
          .hover(|s| s.bg(rgb(HOVER)))
          .child(self.trace_control(id, content))
          .on_click(cx.listener(move |v, e: &gpui::ClickEvent, w, c| {
            let next = if on && e.modifiers().alt {
              cam.with_auto_zoom(Some(review_core::PanoramaZoom {
                response: switch,
                ..config
              }))
            } else {
              next
            };
            v.apply(action(next), w, c)
          })),
      );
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
          follow: None,
          auto_zoom: None,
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
        "view-compare",
        Icon::Compare,
        if comparing {
          "End angle comparison    Keep the preview angle"
        } else {
          "Compare angles    A shows the saved camera and B shows your preview"
        },
        "",
        comparing,
        if comparing {
          Action::Compare { revision: None }
        } else {
          Action::ComparePanorama {}
        },
      ),
      (
        "view-return",
        Icon::Reset,
        "Return to the saved camera    Double-click the picture to leave the preview angle or follow",
        "",
        manual,
        Action::LookAround { camera: None },
      ),
    ] {
      if id == "view-compare" && !compare {
        continue;
      }
      let color = if active { MINT } else { TEXT };
      let show = match id {
        "view-horizon" => width > if targets.is_some() { 485. } else { 258. },
        "view-water" => width > 614.,
        "view-seam" => width > 766.,
        _ => width > 872. && !text.is_empty(),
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
    if width > if targets.is_some() { 1088. } else { 932. } {
      let help = if self.image_zoom.scale != Scale::Fit {
        "Fit to turn · Z"
      } else if targets.is_some() {
        "Click to follow · Drag to turn"
      } else {
        "Drag to turn · Scroll to zoom"
      };
      bar = bar.child(rule()).child(txt(help, SOFT, 11.));
    }
    bar
  }
}
