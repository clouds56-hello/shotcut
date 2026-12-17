use super::*;
use crate::scene::{PoseKey, Surface};

pub(in crate::review) fn source_label(source: &Source) -> String {
  match source {
    Source::Clip { clip_id } => format!("Clip · {clip_id}"),
    Source::Frames { files, fps } => format!("RGBA · {} frames · {fps} fps", files.len()),
    Source::Sequence { snapshot: s } => format!("Pin r{} · {}", s.revision, s.sequence_id),
    Source::Text { text, .. } => format!("Title · {text}"),
    Source::Animation { animation: a } => format!("Animation · {}", a.label),
    Source::Light { .. } => "Light".into(),
    Source::Solid { .. } => "Solid".into(),
  }
}

pub(in crate::review) fn layer_color(p: &Placement) -> u32 {
  match p.source {
    Source::Light { .. } | Source::Text { .. } => 0xf5bd79,
    Source::Animation { .. } | Source::Frames { .. } => 0xb8a6fa,
    Source::Sequence { .. } => 0x8abaed,
    _ => ACCENT,
  }
}

pub(super) fn line() -> Div {
  div()
    .flex()
    .flex_none()
    .items_center()
    .gap_1()
    .h(px(28.))
    .px_2()
}

pub(super) fn info(s: impl Into<SharedString>) -> Div {
  div().flex_1().min_w(px(0.)).truncate().child(s.into())
}

impl Review {
  pub(super) fn scene_change(&mut self, edit: Change, cx: &mut Context<Self>) {
    self.tape.layers.error = self.edit_scene(None, vec![edit], false, cx).err();
    cx.notify()
  }

  pub(in crate::review) fn place_motion(
    &mut self,
    id: &str,
    cx: &mut Context<Self>,
  ) -> Result<String, String> {
    let animation = self.pin_motion(id, true)?;
    let start_ms = self.tape_position();
    let end_ms = self
      .tape
      .duration()
      .min(start_ms + animation.frames as u64 * 1000 / animation.fps as u64);
    if end_ms <= start_ms {
      return Err("Move the playhead inside the sequence.".into());
    }
    let mut n = 1;
    while self.tape.recipe.scene.as_ref().is_some_and(|s| {
      s.tracks.iter().any(|t| t.id == format!("motion-{n}"))
        || s.entries().any(|p| p.id == format!("animation-{n}"))
    }) {
      n += 1
    }
    let track = format!("motion-{n}");
    let id = format!("animation-{n}");
    let create = Change::Track {
      id: track.clone(),
      name: Some(animation.label.clone()),
      hidden: None,
    };
    let placement = Placement {
      id: id.clone(),
      start_ms,
      end_ms,
      source: Source::Animation { animation },
      time: Default::default(),
      surface: Default::default(),
    };
    self.edit_scene(
      None,
      vec![
        create,
        Change::Insert {
          track,
          placement: Box::new(placement),
        },
      ],
      false,
      cx,
    )?;
    Ok(id)
  }

  pub(super) fn scene_eye(
    &self,
    i: usize,
    id: String,
    hidden: bool,
    muted: bool,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let b = icon_button(
      ("layer-eye", i),
      if hidden || muted {
        Icon::Hidden
      } else {
        Icon::Original
      },
      false,
      if muted {
        "Enable the track in the timeline first"
      } else if hidden {
        "Show picture"
      } else {
        "Hide picture"
      },
    )
    .w(px(23.))
    .h(px(22.))
    .relative();
    #[cfg(feature = "visual-tests")]
    let b = if i == 0 {
      b.child(self.measure_monitor("scene-eye"))
    } else {
      b
    };
    b.when(muted || !self.can_trim(), |b| {
      b.opacity(0.45).cursor_default()
    })
    .when(!muted && self.can_trim(), |b| {
      b.on_click(cx.listener(move |v, _, _, cx| {
        let edit = if id == "primary" {
          Change::Primary {
            patch: json!({"hidden":!hidden}),
          }
        } else {
          Change::Patch {
            id: id.clone(),
            patch: json!({"surface":{"hidden":!hidden}}),
          }
        };
        v.scene_change(edit, cx)
      }))
    })
  }

  fn adjust_layer(&mut self, field: &str, step: f32, cx: &mut Context<Self>) {
    let Some(id) = self.scene_target() else {
      return;
    };
    let default = Stage::default();
    let stage = self.tape.recipe.scene.as_deref().unwrap_or(&default);
    let at = self.scene_time();
    let edit = if id == "camera" {
      let mut camera = stage.camera_at(at);
      match field {
        "X" => camera.x += step,
        "Y" => camera.y += step,
        "Z" => camera.z += step,
        "Zoom" => camera.zoom = (camera.zoom + step).max(0.01),
        "Focus Z" => camera.focus_z += step,
        "Aperture" => camera.aperture = (camera.aperture + step).clamp(0., 64.),
        _ => return,
      }
      if stage.camera_keys.is_empty() {
        Change::Camera { camera, keys: None }
      } else {
        let mut keys = stage.camera_keys.clone();
        keys.retain(|k| k.time_ms != at);
        keys.push(CameraKey {
          time_ms: at,
          camera,
        });
        keys.sort_by_key(|k| k.time_ms);
        Change::Camera {
          camera: stage.camera,
          keys: Some(keys),
        }
      }
    } else {
      let item = stage.entries().find(|p| p.id == id);
      let (s, at) = surface_at(stage, item, at);
      let mut pose = s.pose_at(at);
      match field {
        "X" => pose.x += step,
        "Y" => pose.y += step,
        "Z" => pose.z += step,
        "Width" => pose.width = (pose.width + step).max(0.01),
        "Height" => pose.height = (pose.height + step).max(0.01),
        "Opacity" => pose.opacity = (pose.opacity + step).clamp(0., 1.),
        "Blur" => pose.blur = (pose.blur + step).clamp(0., 64.),
        _ => return,
      }
      let patch = if s.keys.is_empty() {
        json!({"pose":pose})
      } else {
        let mut keys = s.keys.clone();
        keys.retain(|k| k.time_ms != at);
        keys.push(PoseKey { time_ms: at, pose });
        keys.sort_by_key(|k| k.time_ms);
        json!({"keys":keys})
      };
      if item.is_none() {
        Change::Primary { patch }
      } else {
        Change::Patch {
          id: id.to_string(),
          patch: json!({"surface":patch}),
        }
      }
    };
    self.scene_change(edit, cx)
  }

  fn scene_number(
    &self,
    (label, value, step): (&'static str, f32, f32),
    cx: &Context<Self>,
  ) -> Div {
    let button = |increase: bool| {
      let name = if increase { "Increase" } else { "Decrease" };
      let delta = if increase { step } else { -step };
      icon_button(
        SharedString::from(format!("scene-{name}-{label}")),
        if increase { Icon::Add } else { Icon::Minus },
        false,
        format!("{name} {label} by {step}"),
      )
      .w(px(24.))
      .h(px(22.))
      .when(!self.can_trim(), |b| b.opacity(0.45).cursor_default())
      .when(self.can_trim(), |b| {
        b.on_click(cx.listener(move |v, _, _, cx| v.adjust_layer(label, delta, cx)))
      })
    };
    line()
      .child(info(label).text_color(rgb(MUTED)))
      .child(button(false))
      .child(div().w(px(60.)).text_center().child(format!("{value:.2}")))
      .child(button(true))
  }

  pub(in crate::review) fn scene_panel(
    &self,
    selected: &str,
    max_lines: usize,
    cx: &Context<Self>,
  ) -> Div {
    let empty = Stage::default();
    let stage = self.tape.recipe.scene.as_deref().unwrap_or(&empty);
    let at = self.scene_time();
    let item = stage.entries().find(|p| p.id == selected);
    let (s, local) = surface_at(stage, item, at);
    let pose = s.pose_at(local);
    let camera = stage.camera_at(at);
    let is_camera = selected == "camera";
    let title = if is_camera {
      "Scene camera".to_string()
    } else {
      item.map_or_else(
        || {
          self.primary_clip().map_or_else(
            || "V1 · Primary picture".to_string(),
            |c| format!("V1 · {}", c.segment_id),
          )
        },
        |p| match &p.source {
          Source::Sequence { snapshot: s } => format!(
            "Pin r{} · {}",
            s.revision,
            self
              .sequence(&s.sequence_id)
              .map_or(s.sequence_id.as_str(), |x| x.name.as_str())
          ),
          other => source_label(other),
        },
      )
    };
    let mut properties = if is_camera {
      vec![
        ("X", camera.x, 0.01),
        ("Y", camera.y, 0.01),
        ("Z", camera.z, 0.05),
        ("Zoom", camera.zoom, 0.05),
        ("Focus Z", camera.focus_z, 0.05),
        ("Aperture", camera.aperture, 1.),
      ]
    } else {
      vec![
        ("X", pose.x, 0.01),
        ("Y", pose.y, 0.01),
        ("Width", pose.width, 0.05),
        ("Height", pose.height, 0.05),
        ("Opacity", pose.opacity, 0.05),
        ("Blur", pose.blur, 1.),
      ]
    };
    if s.world && !is_camera {
      properties.insert(2, ("Z", pose.z, 0.05))
    }
    let details = div()
      .id(SharedString::from(format!("scene-properties-{selected}")))
      .min_h(px(0.))
      .flex_1()
      .overflow_y_scroll()
      .child(
        line()
          .child(info(title).text_color(rgb(ACCENT)))
          .children(self.layer_compare_button(selected, cx)),
      )
      .children(item.and_then(|p| self.revision_update(p, cx)))
      .children(item.and_then(|p| self.input_line(p, at, cx)))
      .when_some(item, |b, p| b.child(self.placement_range(p, cx)))
      .when(!is_camera, |b| {
        let id = selected.to_string();
        let world = s.world;
        b.child(
          line()
            .child(
              icon_button(
                "scene-world",
                Icon::Camera,
                world,
                "Use perspective and scene camera",
              )
              .when(!self.can_trim(), |b| b.opacity(0.45).cursor_default())
              .when(self.can_trim(), |b| {
                b.on_click(cx.listener(move |v, _, _, cx| {
                  let edit = if id == "primary" {
                    Change::Primary {
                      patch: json!({"world":!world}),
                    }
                  } else {
                    Change::Patch {
                      id: id.clone(),
                      patch: json!({"surface":{"world":!world}}),
                    }
                  };
                  v.scene_change(edit, cx)
                }))
              }),
            )
            .child(info(format!(
              "{} · {:?}",
              if world { "World" } else { "Screen" },
              s.blend
            ))),
        )
      })
      .child(self.layer_key_row(selected, cx))
      .children(properties.into_iter().map(|row| self.scene_number(row, cx)));
    div()
      .flex()
      .flex_col()
      .min_h(px(0.))
      .flex_1()
      .text_size(px(12.))
      .text_color(rgb(TEXT))
      .child(self.scene_stack(stage, selected, max_lines, cx))
      .when_some(self.tape.historical, |b, r| {
        b.child(
          line().child(
            info(format!("Preview r{r} · Editing starts a branch")).text_color(rgb(0xf5bd79)),
          ),
        )
      })
      .when_some(self.tape.layers.error.as_ref(), |b, error| {
        b.child(
          line()
            .bg(rgb(BASE))
            .child(
              info(error.clone())
                .text_color(rgb(0xffb782))
                .id("layer-error")
                .tooltip(hint(error.clone())),
            )
            .child(
              icon_button("layer-dismiss", Icon::Close, false, "Dismiss layer error").on_click(
                cx.listener(|v, _, _, cx| {
                  v.tape.layers.error = None;
                  cx.notify()
                }),
              ),
            ),
        )
      })
      .child(details)
  }
}

pub(super) fn surface_at<'a>(
  stage: &'a Stage,
  item: Option<&'a Placement>,
  at: u64,
) -> (&'a Surface, u64) {
  match item {
    Some(p) => (
      &p.surface,
      at.saturating_sub(p.start_ms).min(p.end_ms - p.start_ms - 1),
    ),
    None => (&stage.primary, at),
  }
}
