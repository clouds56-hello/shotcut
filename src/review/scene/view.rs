use super::*;
use crate::scene::{PoseKey, Surface};

pub(in crate::review) struct Selection {
  owner: Option<String>,
  id: String,
}

fn source_label(source: &Source) -> String {
  match source {
    Source::Clip { clip_id } => format!("Clip · {clip_id}"),
    Source::Frames { files, fps } => format!("RGBA · {} frames · {fps} fps", files.len()),
    Source::Sequence { snapshot: s } => format!("{} · revision {}", s.sequence_id, s.revision),
    Source::Text { text, .. } => format!("Title · {text}"),
    Source::Animation { animation: a } => format!("Animation · {}", a.label),
    Source::Light { .. } => "Light".into(),
    Source::Solid { .. } => "Solid".into(),
  }
}

fn layer_color(p: &Placement) -> u32 {
  match p.source {
    Source::Light { .. } | Source::Text { .. } => 0xf5bd79,
    Source::Animation { .. } | Source::Frames { .. } => 0xb8a6fa,
    Source::Sequence { .. } => 0x8abaed,
    _ => ACCENT,
  }
}

fn line() -> Div {
  div()
    .flex()
    .flex_none()
    .items_center()
    .gap_1()
    .h(px(28.))
    .px_2()
}

fn info(s: impl Into<SharedString>) -> Div {
  div().flex_1().min_w(px(0.)).truncate().child(s.into())
}

impl Review {
  pub(in crate::review) fn scene_target(&self) -> Option<&str> {
    let selected = self.scene_selection.as_ref()?;
    if self.preview.is_none() || self.comparison.active() || selected.owner != self.tape.sequence_id
    {
      return None;
    }
    let id = selected.id.as_str();
    Some(
      if id == "primary"
        || id == "camera"
        || self
          .tape
          .recipe
          .scene
          .as_ref()
          .is_some_and(|s| s.entries().any(|p| p.id == id))
      {
        id
      } else {
        "primary"
      },
    )
  }

  pub(in crate::review) fn select_layer(
    &mut self,
    id: String,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) {
    self.set_panels(None, Some(true));
    self.scene_selection = Some(Selection {
      owner: self.tape.sequence_id.clone(),
      id,
    });
    self.focus_player(w, cx);
    cx.notify()
  }

  pub(in crate::review) fn scene_button(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
    self.preview.as_ref()?;
    if self.comparison.active() {
      return None;
    }
    let open = self.scene_target().is_some() && self.active_panels().inspector;
    let button =
      icon_button("scene-open", Icon::Layers, open, "Scene layers and camera").relative();
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor("scene-open"));
    Some(button.on_click(cx.listener(move |v, _, w, cx| {
      if open {
        v.scene_selection = None;
        cx.notify()
      } else {
        let id = v.scene_target().unwrap_or("primary").to_owned();
        v.select_layer(id, w, cx)
      }
    })))
  }

  fn revision_update(&self, p: &Placement, cx: &Context<Self>) -> Option<Div> {
    let Source::Sequence { snapshot } = &p.source else {
      return None;
    };
    let revision = self.drafts.book.head_revision(&snapshot.sequence_id)?;
    if revision == snapshot.revision {
      return None;
    }
    let source = snapshot.sequence_id.clone();
    let id = p.id.clone();
    Some(
      line()
        .child(info(format!("Current revision · {revision}")).text_color(rgb(MUTED)))
        .child(
          icon_button(
            "scene-repin",
            Icon::Refresh,
            false,
            format!("Replace this picture with revision {revision}"),
          )
          .when(!self.can_trim(), |b| b.opacity(0.45).cursor_default())
          .when(self.can_trim(), |b| {
            b.on_click(cx.listener(move |v, _, _, cx| {
              match v.drafts.book.pinned(&v.clips_dir, &source, Some(revision)) {
                Ok(pin) => v.scene_change(
                  Change::Patch {
                    id: id.clone(),
                    patch: json!({"source":{"kind":"sequence","snapshot":pin}}),
                  },
                  cx,
                ),
                Err(error) => {
                  v.status = Some(error);
                  cx.notify()
                }
              }
            }))
          }),
        ),
    )
  }

  fn scene_change(&mut self, edit: Change, cx: &mut Context<Self>) {
    if let Err(error) = self.edit_scene(None, vec![edit], false, cx) {
      self.status = Some(error)
    }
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

  fn scene_eye(&self, i: usize, id: String, hidden: bool, cx: &Context<Self>) -> Stateful<Div> {
    let b = icon_button(
      ("layer-eye", i),
      if hidden { Icon::Hidden } else { Icon::Original },
      false,
      if hidden {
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
    b.when(!self.can_trim(), |b| b.opacity(0.45).cursor_default())
      .when(self.can_trim(), |b| {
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

  fn layer_list(&self, stage: &Stage, selected: &str, cx: &Context<Self>) -> Stateful<Div> {
    let mut stack = div()
      .id("layer-list")
      .flex_none()
      .max_h(px(148.))
      .overflow_y_scroll()
      .bg(rgb(BASE));
    let now = self.tape_position();
    for (i, (t, p)) in stage
      .tracks
      .iter()
      .rev()
      .flat_map(|t| t.placements.iter().map(move |p| (t, p)))
      .enumerate()
    {
      let id = p.id.clone();
      let color = if t.hidden || p.surface.hidden {
        MUTED
      } else {
        layer_color(p)
      };
      let label = if t.placements.len() > 1 {
        match &p.source {
          Source::Animation { animation } => &animation.label,
          _ => &p.id,
        }
      } else if t.name.is_empty() {
        &p.id
      } else {
        &t.name
      };
      let tip = format!(
        "{} · {} – {}",
        source_label(&p.source),
        format_time(p.start_ms),
        format_time(p.end_ms)
      );
      let seek = p.local(now).is_none().then_some(p.start_ms);
      stack = stack.child(
        line()
          .when(id == selected, |r| r.bg(rgb(SELECTED)))
          .child(self.scene_eye(i + 1, id.clone(), p.surface.hidden, cx))
          .child(
            info(label.clone())
              .id(("scene-item", i))
              .text_color(rgb(color))
              .cursor_pointer()
              .tooltip(hint(tip))
              .on_click(cx.listener(move |v, _, w, cx| {
                if let Some(at) = seek {
                  v.seek_tape(at, 0., cx)
                }
                v.select_layer(id.clone(), w, cx)
              })),
          )
          .child(
            div()
              .text_color(rgb(if seek.is_some() { MUTED } else { TEXT }))
              .child(format_time(p.start_ms)),
          ),
      );
    }
    stack.child(
      line()
        .when(selected == "primary", |r| r.bg(rgb(SELECTED)))
        .child(self.scene_eye(0, "primary".into(), stage.primary.hidden, cx))
        .child(
          info("V1 · Primary")
            .id("scene-primary")
            .cursor_pointer()
            .on_click(cx.listener(|v, _, w, cx| v.select_layer("primary".into(), w, cx))),
        ),
    )
  }

  fn adjust_layer(&mut self, field: &str, step: f32, cx: &mut Context<Self>) {
    let Some(id) = self.scene_target() else {
      return;
    };
    let default = Stage::default();
    let stage = self.tape.recipe.scene.as_deref().unwrap_or(&default);
    let at = self.tape_position();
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

  pub(in crate::review) fn scene_panel(&self, selected: &str, cx: &Context<Self>) -> Div {
    let empty = Stage::default();
    let stage = self.tape.recipe.scene.as_deref().unwrap_or(&empty);
    let at = self.tape_position();
    let item = stage.entries().find(|p| p.id == selected);
    let (s, local) = surface_at(stage, item, at);
    let pose = s.pose_at(local);
    let camera = stage.camera_at(at);
    let is_camera = selected == "camera";
    let title = if is_camera {
      format!("Scene camera · {} keys", stage.camera_keys.len())
    } else {
      item.map_or_else(
        || "V1 · Primary picture".to_string(),
        |p| source_label(&p.source),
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
    let header = line()
      .h(px(36.))
      .child(
        icon_button("scene-back", Icon::Back, false, "Return to shot inspector").on_click(
          cx.listener(|v, _, _, cx| {
            v.scene_selection = None;
            cx.notify()
          }),
        ),
      )
      .child(info(format!("Layers · {}", stage.entries().count() + 1)))
      .child(
        icon_button(
          "scene-camera",
          Icon::Camera,
          is_camera,
          "Inspect scene camera",
        )
        .on_click(cx.listener(|v, _, w, cx| v.select_layer("camera".into(), w, cx))),
      );
    let details = div()
      .id("scene-properties")
      .min_h(px(0.))
      .flex_1()
      .overflow_y_scroll()
      .child(line().child(info(title).text_color(rgb(ACCENT))))
      .when_some(item, |b, p| {
        b.child(
          line().child(
            info(format!(
              "{} – {}",
              format_time(p.start_ms),
              format_time(p.end_ms)
            ))
            .text_color(rgb(MUTED)),
          ),
        )
      })
      .children(item.and_then(|p| self.revision_update(p, cx)))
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
              "{} · {:?} · {} keys",
              if world { "World" } else { "Screen" },
              s.blend,
              s.keys.len()
            ))),
        )
      })
      .children(properties.into_iter().map(|row| self.scene_number(row, cx)));
    div()
      .flex()
      .flex_col()
      .min_h(px(0.))
      .flex_1()
      .text_size(px(12.))
      .text_color(rgb(TEXT))
      .child(header)
      .child(self.layer_list(stage, selected, cx))
      .child(details)
  }

  pub(in crate::review) fn layer_height(&self) -> f32 {
    if self.preview.is_none() || self.comparing_versions() {
      return 0.;
    }
    self
      .tape
      .recipe
      .scene
      .as_ref()
      .map_or(0., |s| s.tracks.len().min(3) as f32 * 22.)
  }

  pub(in crate::review) fn scene_lanes(
    &self,
    gutter: f32,
    width: f32,
    cx: &Context<Self>,
  ) -> Option<Stateful<Div>> {
    let stage = self.tape.recipe.scene.as_deref()?;
    let height = self.layer_height();
    if height == 0. {
      return None;
    }
    let viewport = self.projected_viewport();
    let pos = self.tape_position();
    let pixel = |ms| (viewport.fraction(ms) as f32 * width).round();
    let mut lanes = div()
      .id("scene-tracks")
      .flex_none()
      .h(px(height))
      .overflow_y_scroll()
      .text_size(px(11.));
    for (i, t) in stage.tracks.iter().enumerate().rev() {
      let mut row = div()
        .id(("scene-row", i))
        .h(px(22.))
        .flex_none()
        .flex()
        .items_center()
        .border_b_1()
        .border_color(rgb(BASE));
      let track = t.id.clone();
      let hidden = t.hidden;
      let toggle = icon_button(
        ("scene-visible", i),
        if hidden { Icon::Hidden } else { Icon::Original },
        false,
        if hidden { "Show track" } else { "Hide track" },
      )
      .w(px(22.))
      .h(px(20.))
      .when(!self.can_trim() || self.comparison.active(), |b| {
        b.opacity(0.45).cursor_default()
      })
      .when(self.can_trim() && !self.comparison.active(), |b| {
        b.on_click(cx.listener(move |v, _, _, cx| {
          v.scene_change(
            Change::Track {
              id: track.clone(),
              name: None,
              hidden: Some(!hidden),
            },
            cx,
          )
        }))
      });
      let label = if t.name.is_empty() {
        t.id.clone()
      } else {
        t.name.clone()
      };
      row = row.child(
        div()
          .flex()
          .items_center()
          .flex_none()
          .gap_1()
          .w(px(gutter))
          .pr_1()
          .text_color(rgb(MUTED))
          .child(toggle)
          .child(info(format!("V{}  {label}", i + 2))),
      );
      let mut bars = div()
        .relative()
        .flex_1()
        .h_full()
        .overflow_hidden()
        .bg(rgb(0x111519));
      for (j, p) in t.placements.iter().enumerate() {
        if p.start_ms >= viewport.end() || p.end_ms <= viewport.start() {
          continue;
        }
        let left = pixel(p.start_ms.max(viewport.start()));
        let right = pixel(p.end_ms.min(viewport.end()));
        let selected = self.scene_target() == Some(&p.id);
        let label = source_label(&p.source);
        let id = p.id.clone();
        let seek = p.local(pos).is_none().then_some(p.start_ms);
        let tip = format!(
          "{} · {} – {}",
          label,
          format_time(p.start_ms),
          format_time(p.end_ms)
        );
        let bar = div()
          .id(("scene-span", i * 2048 + j))
          .role(gpui::Role::Button)
          .aria_label(tip.clone())
          .absolute()
          .left(px(left))
          .top(px(1.))
          .h(px(19.))
          .w(px((right - left - 1.).max(2.)))
          .rounded(px(3.))
          .bg(rgb(layer_color(p)))
          .text_color(rgb(BASE))
          .overflow_hidden()
          .opacity(if t.hidden || p.surface.hidden {
            0.32
          } else if selected {
            1.
          } else {
            0.76
          })
          .when(selected, |b| b.border_1().border_color(rgb(TEXT)))
          .when(right - left > 34., |b| {
            b.child(div().px_1().truncate().child(label))
          })
          .tooltip(hint(tip))
          .when(!self.comparison.active(), |b| {
            b.cursor_pointer()
              .hover(|b| b.opacity(1.))
              .on_click(cx.listener(move |v, _, w, cx| {
                if let Some(at) = seek {
                  v.seek_tape(at, 0., cx)
                }
                v.select_layer(id.clone(), w, cx)
              }))
          });
        bars = bars.child(bar)
      }
      if viewport.contains(pos) {
        bars = bars.child(
          div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(pixel(pos)))
            .w(px(1.))
            .bg(rgb(PLAYHEAD)),
        )
      }
      lanes = lanes.child(row.child(bars));
    }
    Some(lanes)
  }
}

fn surface_at<'a>(stage: &'a Stage, item: Option<&'a Placement>, at: u64) -> (&'a Surface, u64) {
  match item {
    Some(p) => (
      &p.surface,
      at.saturating_sub(p.start_ms).min(p.end_ms - p.start_ms - 1),
    ),
    None => (&stage.primary, at),
  }
}
