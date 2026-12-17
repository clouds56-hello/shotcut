use super::*;
use crate::scene::Surface;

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

  fn properties_button(&self, open: bool, cx: &Context<Self>) -> Stateful<Div> {
    let (id, icon, hint) = if open {
      (
        "scene-properties",
        Icon::Sliders,
        "Expand camera or layer properties",
      )
    } else {
      (
        "scene-properties-back",
        Icon::Back,
        "Return to the layer stack",
      )
    };
    super::layers::measured(self, id, icon_button(id, icon, false, hint)).on_click(cx.listener(
      move |v, _, w, cx| {
        v.tape.layers.properties = open;
        v.scene_entry = None;
        v.focus_player(w, cx);
        cx.notify()
      },
    ))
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
    let row = Self::layer_entries(stage).find(|(_, _, p)| p.id == selected);
    let item = row.map(|(_, _, p)| p);
    let (s, _) = surface_at(stage, item, at);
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
    let layers = &self.tape.layers;
    let expanded = layers.properties;
    let scroll = &layers.properties_scroll;
    let focus = (selected.to_string(), expanded);
    if layers.properties_focus.borrow().as_ref() != Some(&focus) {
      scroll.set_offset(Default::default());
      layers.properties_focus.replace(Some(focus));
    }
    let heading = line()
      .when(expanded, |b| b.child(self.properties_button(false, cx)))
      .child(
        info(match row {
          Some((number, track, p)) if expanded => {
            format!("V{number} · {}", super::layers::name(track, p))
          }
          _ => title.clone(),
        })
        .text_color(rgb(ACCENT))
        .id("scene-property-title")
        .tooltip(hint(format!("{title}    {selected}"))),
      )
      .when(!is_camera, |b| b.child(self.move_button(selected, cx)))
      .children(self.layer_compare_button(selected, cx))
      .when(!expanded, |b| b.child(self.properties_button(true, cx)));
    let details = div()
      .id("scene-values")
      .min_h(px(0.))
      .flex_1()
      .overflow_y_scroll()
      .track_scroll(scroll)
      .when(!expanded, |b| {
        b.children(item.and_then(|p| self.revision_update(p, cx)))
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
      })
      .children(self.scene_value_rows(selected, stage, s.world, cx));
    let panel = div()
      .relative()
      .min_h(px(0.))
      .flex_1()
      .flex()
      .flex_col()
      .child(details)
      .child(workspace::scroll_indicator(scroll));
    #[cfg(feature = "visual-tests")]
    let panel = panel.when(self.offscreen, |d| {
      d.child(self.measure_monitor("scene-properties-viewport"))
    });
    div()
      .flex()
      .flex_col()
      .min_h(px(0.))
      .flex_1()
      .text_size(px(12.))
      .text_color(rgb(TEXT))
      .when(!expanded, |b| {
        b.child(self.scene_stack(stage, selected, max_lines, cx))
      })
      .children(self.note_inspector_bar(cx))
      .child(heading)
      .when(expanded, |b| b.child(self.layer_key_row(selected, cx)))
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
      .child(panel)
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
