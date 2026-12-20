use super::*;
use review_core::{Content, Effect, Motion, Projection};

fn heading(icon: Icon, label: &'static str) -> Div {
  row()
    .h(px(31.))
    .flex_none()
    .gap(px(7.))
    .child(icon.draw(SOFT, 15.))
    .child(strong(label, TEXT, 12.))
}

fn field(key: impl Into<SharedString>, value: impl Into<SharedString>) -> Div {
  row()
    .flex_none()
    .py(px(3.))
    .gap_1()
    .child(txt(key, SOFT, 12.).flex_none())
    .child(space())
    .child(mono(value, TEXT, 11.))
}

fn detail(label: impl Into<SharedString>) -> Div {
  div()
    .flex_none()
    .text_size(px(12.))
    .text_color(rgb(SOFT))
    .line_height(px(18.))
    .child(label.into())
}

fn section() -> Div {
  column()
    .flex_none()
    .px(px(14.))
    .py(px(9.))
    .gap(px(2.))
    .border_b_1()
    .border_color(rgb(EDGE))
}

fn kind(obj: &Object) -> (Icon, &'static str) {
  match obj {
    Object::Media(m) => match m.media {
      MediaKind::Image { .. } => (Icon::Image, "Image"),
      MediaKind::Video { .. } => (Icon::Video, "Video"),
      MediaKind::Audio { .. } => (Icon::Music, "Audio"),
    },
    Object::Scene2D(_) => (Icon::Layers, "Scene 2D"),
    Object::Animation(_) => (Icon::Animation, "Animation"),
    Object::Clip(_) => (Icon::Shot, "Clip"),
    Object::Shot(_) => (Icon::Camera, "Shot"),
    Object::Sequence(_) => (Icon::Video, "Sequence"),
  }
}

impl Review {
  pub(super) fn thumbnail(&self, id: &Id, width: f32, height: f32) -> Div {
    let base = row()
      .flex_none()
      .justify_center()
      .bg(rgb(DARK))
      .w(px(width))
      .h(px(height))
      .rounded(px(4.))
      .overflow_hidden();
    if let Some(frame) = self.preview.thumbs.get(id) {
      return match frame {
        Ok(still) => base.child(monitor::still(still.clone())),
        Err(_) => base.child(Icon::Hidden.draw(AMBER, 16.)),
      };
    }
    let Ok(entry) = self.model.project.get(id) else {
      return base;
    };
    match &entry.object {
      Object::Animation(a) => base
        .bg(rgb(0x182b2f))
        .p(px(4.))
        .child(monitor::motion(a.clone(), Time::ZERO)),
      Object::Media(m) if matches!(m.media, MediaKind::Audio { .. }) => {
        let used = self
          .model
          .sequence
          .as_ref()
          .and_then(|seq| self.model.project.sequence(seq).ok())
          .is_some_and(|s| s.audio.len() == 1 && s.audio[0].source == *id);
        if used && !self.waveform.data.is_empty() {
          base
            .bg(rgb(0x212f45))
            .px(px(4.))
            .child(monitor::waveform(self.waveform.data.clone(), BLUE))
        } else {
          base.bg(rgb(0x212f45)).child(Icon::Music.draw(BLUE, 17.))
        }
      }
      _ => base.child(kind(&entry.object).0.draw(DIM, 14.)),
    }
  }

  pub(super) fn browser(&self, width: f32, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let mut header = row()
      .h(px(45.))
      .flex_none()
      .px(px(12.))
      .gap_2()
      .border_b_1()
      .border_color(rgb(EDGE));
    for (i, (scope, label)) in [(Scope::Assets, "Assets"), (Scope::Clips, "Clips")]
      .into_iter()
      .enumerate()
    {
      let selected = scope == m.scope;
      header = header.child(
        clickable(("scope", i), label)
          .gap(px(6.))
          .h_full()
          .px_1()
          .border_b_2()
          .border_color(rgb(if selected { MINT } else { PANEL }))
          .hover(|h| h.bg(rgb(RAISED)))
          .child(strong(label, if selected { TEXT } else { SOFT }, 13.))
          .child(mono(
            self.library.group(scope).ids.len().to_string(),
            if selected { MINT } else { DIM },
            11.,
          ))
          .on_click(cx.listener(move |v, _, w, c| v.apply(Action::Scope { scope }, w, c))),
      );
    }
    let scope = m.scope;
    let group = self.library.group(scope);
    let mut list = column().flex_1().overflow_hidden().p(px(7.));
    if group.ids.is_empty() {
      list = list.child(div().p_3().child(detail(if scope == Scope::Assets {
        "No assets in this project."
      } else {
        "No saved selections yet."
      })));
    } else {
      let thumb_w = if width < 204. { 52. } else { 67. };
      let id = if scope == Scope::Assets {
        "assets"
      } else {
        "clips"
      };
      list = list.child(
        gpui::uniform_list(
          id,
          group.ids.len(),
          cx.processor(move |v, range: std::ops::Range<usize>, _, c| {
            v.library.displayed(scope, range.clone());
            v.browser_rows(range, thumb_w, c)
          }),
        )
        .track_scroll(&group.scroll)
        .size_full(),
      );
    }
    column()
      .w(px(width))
      .flex_none()
      .bg(rgb(PANEL))
      .border_r_1()
      .border_color(rgb(DARK))
      .child(header)
      .child(list)
  }

  fn browser_rows(
    &self,
    range: std::ops::Range<usize>,
    thumb_w: f32,
    cx: &mut Context<Self>,
  ) -> Vec<Div> {
    let m = &self.model;
    let active = m
      .active_picture()
      .map(|p| {
        p.sources()
          .into_iter()
          .map(|s| s.media.clone())
          .collect::<Vec<_>>()
      })
      .unwrap_or_default();
    let mut rows = Vec::with_capacity(range.len());
    for i in range {
      let Some(id) = self.library.group(m.scope).ids.get(i).cloned() else {
        continue;
      };
      let Ok(entry) = m.project.get(&id) else {
        continue;
      };
      let obj = &entry.object;
      let (glyph, label) = kind(obj);
      let selected = m.source.as_ref() == Some(&id);
      let error = self.preview.thumbs.get(&id).is_some_and(|i| i.is_err());
      let meta = if error {
        "Offline".to_owned()
      } else if let Ok(Some(dt)) = m.project.duration(&id) {
        format!("{label}  ·  {}", seconds(dt))
      } else if let Object::Media(media) = obj
        && let MediaKind::Image { size } = media.media
      {
        format!("{} × {}", size.width, size.height)
      } else {
        label.to_owned()
      };
      let name = entry.name.clone();
      let showing = active.contains(&id);
      rows.push(
        div().w_full().h(px(54.)).pb(px(3.)).child(
          clickable(("source", i), format!("Inspect {name}"))
            .gap(px(9.))
            .w_full()
            .h_full()
            .flex_none()
            .rounded(px(6.))
            .p(px(6.))
            .when(selected, |r| r.bg(rgb(SELECTED)))
            .hover(|s| s.bg(rgb(HOVER)))
            .child(self.thumbnail(&id, thumb_w, thumb_w * 9. / 16.))
            .child(
              column()
                .flex_1()
                .gap(px(4.))
                .child(strong(name, if selected { MINT } else { TEXT }, 12.))
                .child(
                  row()
                    .gap_1()
                    .child(glyph.draw(if showing { MINT } else { DIM }, 12.))
                    .child(txt(meta, if error { AMBER } else { SOFT }, 10.5)),
                ),
            )
            .on_click(cx.listener(move |v, _, w, c| {
              v.apply(
                Action::SelectSource {
                  id: Some(id.clone()),
                },
                w,
                c,
              )
            })),
        ),
      );
    }

    rows
  }

  fn link(&self, id: &Id, key: &'static str, cx: &mut Context<Self>) -> Stateful<Div> {
    let name = self.model.label(id);
    let target = id.clone();
    let image = self
      .model
      .project
      .get(id)
      .map(|e| kind(&e.object).0)
      .unwrap_or(Icon::Image);
    clickable(key, format!("Inspect {name}"))
      .w_full()
      .h(px(31.))
      .gap(px(7.))
      .px_2()
      .rounded(px(5.))
      .bg(rgb(RAISED))
      .hover(|s| s.bg(rgb(HOVER)))
      .child(image.draw(MINT, 15.))
      .child(txt(name, TEXT, 12.))
      .child(space())
      .child(Icon::Arrow.draw(DIM, 13.))
      .on_click(cx.listener(move |v, _, w, c| {
        v.apply(
          Action::SelectSource {
            id: Some(target.clone()),
          },
          w,
          c,
        )
      }))
  }

  fn scene_details(&self, scene: &Id, at: Time, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let mut body = section();
    let Ok(Object::Scene2D(s)) = m.project.get(scene).map(|e| &e.object) else {
      return body;
    };
    body = body.child(
      row()
        .child(heading(Icon::Layers, "Layers"))
        .child(space())
        .child(txt("Preview only", SOFT, 10.5)),
    );
    let mut layers = s.layers.iter().collect::<Vec<_>>();
    layers.sort_by(|a, b| a.transform.z.total_cmp(&b.transform.z));
    for (i, layer) in layers.into_iter().rev().enumerate() {
      let key = (scene.clone(), layer.id.clone());
      let hidden = m.visibility.hidden.contains(&key);
      let solo = m.visibility.solo.as_ref() == Some(&key);
      let suppressed = m
        .visibility
        .solo
        .as_ref()
        .is_some_and(|(owner, id)| owner == scene && *id != layer.id);
      let mut line = row().flex_none().gap(px(4.)).h(px(38.));
      let name = m.label(&layer.source);
      let source = layer.source.clone();
      let local = layer.span.local(at).ok().flatten();
      let active = layer.visible && local.is_some();
      let transform = m
        .project
        .layer_at(layer, local.unwrap_or_default())
        .map_or(layer.transform, |v| v.0);
      let keyframed = layer.motion.is_some();
      let depth = if active {
        format!("Z {:+.0}", transform.z)
      } else if layer.visible {
        "Out of range".into()
      } else {
        "Disabled".into()
      };
      line = line.child(
        clickable(("layer", i), format!("Inspect {name}"))
          .flex_1()
          .min_w_0()
          .gap(px(7.))
          .rounded(px(4.))
          .hover(|s| s.bg(rgb(HOVER)))
          .child(self.thumbnail(&layer.source, 34., 22.))
          .child(
            column()
              .flex_1()
              .child(txt(
                name,
                if !active || hidden || suppressed {
                  DIM
                } else {
                  TEXT
                },
                12.,
              ))
              .child(
                row()
                  .gap_1()
                  .child(mono(depth, DIM, 10.))
                  .when(keyframed, |el| el.child(Icon::Animation.draw(MINT, 11.))),
              ),
          )
          .on_click(cx.listener(move |v, _, w, c| {
            v.apply(
              Action::SelectSource {
                id: Some(source.clone()),
              },
              w,
              c,
            )
          })),
      );
      if layer.visible {
        let op = |mode| Action::PreviewLayer {
          scene: scene.clone(),
          layer: layer.id.clone(),
          mode,
        };
        line = line
          .child(
            button(
              cx,
              ("solo", i),
              Icon::Solo,
              if solo { "End solo" } else { "Solo in preview" },
              solo,
              op(if solo {
                LayerMode::ClearSolo
              } else {
                LayerMode::Solo
              }),
            )
            .size(px(23.)),
          )
          .child(
            button(
              cx,
              ("eye", i),
              if hidden || suppressed {
                Icon::Hidden
              } else {
                Icon::Eye
              },
              if hidden || suppressed {
                "Show in preview"
              } else {
                "Hide in preview"
              },
              hidden,
              op(if hidden || suppressed {
                LayerMode::Shown
              } else {
                LayerMode::Hidden
              }),
            )
            .size(px(23.)),
          );
      }
      body = body.child(line);
    }
    body
  }

  fn shot_details(&self, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let mut body = column().flex_none();
    let Some(cut) = m.cut() else {
      return body.child(section().child(detail("No shot at this time.")));
    };
    let Ok(shot) = m.project.shot(&cut.shot) else {
      return body;
    };
    let n = m.cuts.partition_point(|c| c.span.start <= m.at);
    let local = m.at.minus(cut.span.start).unwrap_or_default();
    let Ok(pic) = m.project.picture(&cut.shot, local) else {
      return body.child(section().child(detail("Could not evaluate this shot.")));
    };
    let title = section()
      .gap(px(7.))
      .child(
        row()
          .child(strong(format!("SHOT {n:02}"), MINT, 11.))
          .child(space())
          .child(mono(seconds(cut.span.duration), SOFT, 11.)),
      )
      .child(strong(m.label(&cut.shot), TEXT, 17.))
      .child(self.link(&shot.source, "input", cx));
    body = body.child(title);
    let cam = pic.camera;
    let lens = match cam.projection {
      Projection::Orthographic => "Orthographic",
      Projection::Perspective { .. } => "Perspective",
    };
    let mut camera = section()
      .child(
        row()
          .child(heading(Icon::Camera, "Camera"))
          .child(space())
          .when(shot.motion.is_some(), |el| {
            el.child(card("Animated", MINT, SELECTED))
          }),
      )
      .child(field("Projection", lens))
      .child(field("Position", format!("{:.1}   {:.1}", cam.x, cam.y)))
      .child(field("Zoom", format!("{:.2}×", cam.zoom)));
    if cam.roll != 0. {
      camera = camera.child(field("Roll", format!("{:.1}°", cam.roll)));
    }
    if let Some(Motion::Asset { id }) = &shot.motion {
      camera = camera.child(self.link(id, "motion-input", cx));
    }
    body = body.child(camera);
    if let Content::Scene { scene, at, .. } = &pic.content {
      body = body.child(self.scene_details(scene, *at, cx));
    } else if let Content::Media { input, .. } = &pic.content {
      body = body.child(
        section()
          .child(heading(Icon::Video, "Original"))
          .child(self.link(&input.media, "original", cx))
          .child(field("Source time", seconds(input.at))),
      );
    }
    if !shot.post.is_empty() {
      let mut effects = section().child(heading(Icon::Layers, "Post-processing"));
      for effect in &shot.post {
        effects = effects.child(match effect {
          Effect::Exposure { stops } => field("Exposure", format!("{stops:+.2} EV")),
          Effect::Saturation { amount } => field("Saturation", format!("{:.0}%", amount * 100.)),
          Effect::Contrast { amount } => field("Contrast", format!("{:.0}%", amount * 100.)),
        });
      }
      body = body.child(effects);
    }
    body
  }

  fn source_details(&self, id: &Id, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let Ok(entry) = m.project.get(id) else {
      return column();
    };
    let (icon, label) = kind(&entry.object);
    let mut info =
      section()
        .child(heading(icon, label))
        .child(strong(entry.name.clone(), TEXT, 17.));
    if let Ok(Some(duration)) = m.project.duration(id) {
      info = info.child(field("Duration", seconds(duration)));
    }
    match &entry.object {
      Object::Media(media) => {
        info = info.child(detail(media.path.clone()));
        if let MediaKind::Image { size } | MediaKind::Video { size, .. } = media.media {
          info = info.child(field("Size", format!("{} × {}", size.width, size.height)));
        }
        let identity = match &media.identity {
          Some(stamp) if stamp.sha256.is_some() => "Sample + full",
          Some(_) => "Sample",
          None => "None",
        };
        info = info.child(field("Saved digest", identity));
        if let Some(Err(message)) = self.preview.thumbs.get(id) {
          info = info.child(detail(format!(
            "{message}. Locate the file under the media root or use relink."
          )));
        }
      }
      Object::Clip(clip) => {
        info = info
          .child(self.link(&clip.source, "clip-original", cx))
          .child(field("In", seconds(clip.span.start)))
          .child(field("Out", seconds(clip.span.end().unwrap_or_default())));
        if let Some(q) = clip.image_quality {
          info = info.child(field("Image quality", format!("{q} / 100")));
        }
        info = info.child(detail(clip.description.clone()));
        for (i, moment) in clip.moments.iter().enumerate() {
          let at = moment.at;
          info = info.child(
            clickable(("moment", i), moment.text.clone())
              .gap(px(6.))
              .py_1()
              .hover(|s| s.bg(rgb(HOVER)))
              .child(mono(seconds(at), MINT, 11.).flex_none())
              .child(txt(moment.text.clone(), TEXT, 12.))
              .on_click(cx.listener(move |v, _, w, c| v.apply(Action::Seek { at }, w, c))),
          );
        }
      }
      Object::Animation(a) => {
        for (i, channel) in a.channels.iter().enumerate() {
          let color = [MINT, BLUE, AMBER, RED][i % 4];
          info = info.child(
            row()
              .h(px(24.))
              .child(Icon::Animation.draw(color, 14.))
              .child(txt(format!("  {:?}", channel.property), SOFT, 12.))
              .child(space())
              .child(mono(
                format!("{:.2}", channel.sample(m.current()).unwrap_or_default()),
                TEXT,
                11.,
              )),
          );
        }
      }
      _ => (),
    }
    let mut body = column().flex_none().child(info);
    if matches!(entry.object, Object::Scene2D(_)) {
      body = body.child(self.scene_details(id, m.current(), cx));
    }
    let users = m.project.dependents(id).unwrap_or_default();
    let mut references = section().child(heading(Icon::Shot, "Used in this sequence"));
    let mut count = 0;
    for (i, cut) in m.cuts.iter().enumerate() {
      if !users.contains(&cut.shot) {
        continue;
      }
      count += 1;
      let placement = cut.placement.clone();
      let name = m.label(&cut.shot);
      references = references.child(
        clickable(("use", i), format!("Go to {name}"))
          .w_full()
          .py(px(6.))
          .gap_2()
          .hover(|s| s.bg(rgb(HOVER)))
          .child(self.thumbnail(&cut.shot, 56., 32.))
          .child(column().flex_1().child(txt(name, TEXT, 12.)).child(mono(
            seconds(cut.span.start),
            SOFT,
            11.,
          )))
          .child(Icon::Arrow.draw(SOFT, 14.))
          .on_click(cx.listener(move |v, _, w, c| {
            v.apply(
              Action::SelectShot {
                placement: placement.clone(),
              },
              w,
              c,
            )
          })),
      );
    }
    if let Some(seq) = m
      .sequence
      .as_ref()
      .and_then(|key| m.project.sequence(key).ok())
    {
      for track in &seq.audio {
        if track.source == *id || users.contains(&track.source) {
          count += 1;
          references = references.child(field("Audio", seconds(track.span.duration)));
        }
      }
    }
    if count == 0 {
      references = references.child(detail("No placements in this sequence."));
    }
    body.child(references)
  }

  fn versions(&self, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let mut panel = column().flex_none().child(
      section()
        .child(strong("Working copy", TEXT, 14.))
        .child(field("Based on", m.revision_name(m.status.base)))
        .child(field(
          "State",
          if m.status.dirty {
            "Modified"
          } else if m.info.is_none() {
            "Detached"
          } else {
            "Published"
          },
        ))
        .when(m.info.is_some(), |el| {
          el.child(detail(
            "Select a saved revision to compare it with your current shot.",
          ))
        }),
    );
    let Some(info) = &m.info else {
      return panel.child(section().child(detail(
        "History offline. Reconnect the matching project file to compare revisions.",
      )));
    };
    for (i, r) in info.revisions.iter().enumerate().rev() {
      let selected = m.reference.as_ref().is_some_and(|p| p.revision == r.id);
      let revision = (!selected).then_some(r.id);
      let label = m.revision_name(r.id);
      let active = m.status.base == r.id;
      let heads = info
        .branches
        .iter()
        .filter(|(_, rev)| **rev == r.id)
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>();
      let labels = info
        .checkpoints
        .iter()
        .filter(|(name, rev)| **rev == r.id && name.as_str() != label)
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>();
      panel = panel.child(
        clickable(
          ("revision", i),
          if selected {
            "End comparison"
          } else {
            "Compare with this revision"
          },
        )
        .w_full()
        .gap_2()
        .px_3()
        .py_3()
        .border_b_1()
        .border_color(rgb(EDGE))
        .when(selected, |s| s.bg(rgb(SELECTED)))
        .hover(|s| s.bg(rgb(HOVER)))
        .child(
          column()
            .flex_1()
            .gap_1()
            .child(
              row()
                .gap_2()
                .child(strong(label, if selected { MINT } else { TEXT }, 13.))
                .when(active, |b| b.child(card("Base", MINT, SELECTED))),
            )
            .when(!heads.is_empty(), |el| {
              el.child(txt(format!("{} · Head", heads.join(", ")), MINT, 11.))
            })
            .when(!labels.is_empty(), |el| {
              el.child(txt(labels.join(", "), SOFT, 11.))
            })
            .child(detail(r.message.clone()))
            .child(txt(
              format!("Revision {}  ·  {:?}", i + 1, r.actor),
              DIM,
              11.,
            )),
        )
        .child(Icon::Compare.draw(if selected { MINT } else { SOFT }, 16.))
        .on_click(cx.listener(move |v, _, w, c| v.apply(Action::Compare { revision }, w, c))),
      );
    }
    panel
  }

  pub(super) fn inspector(&self, width: f32, cx: &mut Context<Self>) -> Div {
    let mut head = row()
      .flex_none()
      .h(px(45.))
      .px_3()
      .gap_3()
      .border_b_1()
      .border_color(rgb(EDGE));
    for (name, history) in [("Inspector", false), ("History", true)] {
      let selected = self.show_history == history;
      head = head.child(
        clickable(name, name)
          .h_full()
          .px_1()
          .border_b_2()
          .border_color(rgb(if selected { MINT } else { PANEL }))
          .hover(|s| s.bg(rgb(RAISED)))
          .child(strong(name, if selected { TEXT } else { SOFT }, 13.))
          .on_click(
            cx.listener(move |v, _, w, c| v.apply(Action::HistoryPanel { open: history }, w, c)),
          ),
      );
    }
    let (key, body) = if self.show_history {
      ("history-scroll", self.versions(cx))
    } else if let Some(id) = &self.model.source {
      ("source-scroll", self.source_details(id, cx))
    } else {
      ("shot-scroll", self.shot_details(cx))
    };
    column()
      .w(px(width))
      .flex_none()
      .bg(rgb(PANEL))
      .border_l_1()
      .border_color(rgb(DARK))
      .child(head)
      .child(column().flex_1().id(key).overflow_y_scroll().child(body))
  }
}
