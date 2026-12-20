use super::*;
use crate::preview::Tile;
use review_core::{Content, Effect, Motion, Projection};
use std::{cell::RefCell, collections::BTreeSet, rc::Rc};

/// Layer details and project uses have variable heights. Collect actual
/// visible rows after layout, independently of the library's scroll range.
#[derive(Default)]
pub struct InspectorThumbnails {
  visible: Rc<RefCell<BTreeSet<Tile>>>,
  scheduled: BTreeSet<Tile>,
}

impl InspectorThumbnails {
  pub(super) fn begin_frame(&self) {
    self.visible.borrow_mut().clear();
  }

  fn observe(&self, tile: Tile, thumbnail: Div) -> Div {
    let visible = self.visible.clone();
    thumbnail.on_children_prepainted(move |children, window, _| {
      let clip = window.content_mask().bounds;
      if children.iter().any(|bounds| clip.intersects(bounds)) {
        visible.borrow_mut().insert(tile.clone());
      }
    })
  }

  pub fn changed(&self) -> bool {
    self.scheduled != *self.visible.borrow()
  }

  pub fn schedule(&mut self, samples: &mut Vec<Tile>) {
    self.scheduled.clone_from(&self.visible.borrow());
    samples.extend(self.scheduled.iter().cloned());
  }
}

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

pub(super) fn detail(label: impl Into<SharedString>) -> Div {
  div()
    .flex_none()
    .text_size(px(12.))
    .text_color(rgb(SOFT))
    .line_height(px(18.))
    .child(label.into())
}

pub(super) fn section() -> Div {
  column()
    .flex_none()
    .px(px(14.))
    .py(px(9.))
    .gap(px(2.))
    .border_b_1()
    .border_color(rgb(EDGE))
}

pub(super) fn kind(obj: &Object) -> (Icon, &'static str) {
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
  fn inspector_thumbnail(&self, id: &Id, width: f32, height: f32) -> Div {
    self
      .inspector_thumbnails
      .observe(Tile(id.clone(), None), self.thumbnail(id, width, height))
  }

  fn transition_thumbnail(&self, id: &Id, at: Time) -> Div {
    // During playback use the nearest already scheduled timeline sample.
    // A pause requests the exact time without disturbing frame lookahead.
    let tile = Tile(id.clone(), Some(at));
    let moving = self.transport.playing() || self.scrub.is_some();
    let still = if moving {
      self.preview.nearest(&tile)
    } else {
      self.preview.tile(&tile)
    };
    let base = row()
      .flex_none()
      .justify_center()
      .w(px(48.))
      .h(px(27.))
      .bg(rgb(DARK))
      .rounded(px(3.))
      .overflow_hidden();
    let content = match still {
      Some(Ok(still)) => base.child(monitor::still(still.clone())),
      Some(Err(_)) => base.child(Icon::Hidden.draw(AMBER, 13.)),
      None if moving => self.thumbnail(id, 48., 27.),
      None => base.child(space()),
    };
    if moving {
      content
    } else {
      self.inspector_thumbnails.observe(tile, content)
    }
  }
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
        .child(plots::motion_thumbnail(a)),
      _ if crate::model::is_audio(&self.model.project, id) => {
        let used = self
          .model
          .sequence
          .as_ref()
          .and_then(|seq| self.model.project.sequence(seq).ok())
          .is_some_and(|s| s.audio.len() == 1 && s.audio[0].source == *id);
        let wave = if self.model.source.as_ref() == Some(id) {
          Some(&self.source_wave)
        } else {
          used.then_some(&self.waveform)
        };
        if let Some(w) = wave.filter(|w| !w.data.is_empty()) {
          base
            .bg(rgb(0x212f45))
            .px(px(4.))
            .child(plots::waveform(w.data.clone(), BLUE))
        } else {
          base.bg(rgb(0x212f45)).child(Icon::Music.draw(BLUE, 17.))
        }
      }
      _ => base.child(kind(&entry.object).0.draw(DIM, 14.)),
    }
  }

  pub(super) fn browser(&self, width: f32, cx: &mut Context<Self>) -> Div {
    if self.files.open {
      return self.media_browser(width, cx);
    }
    let m = &self.model;
    let mut header = row()
      .h(px(45.))
      .flex_none()
      .px(px(if width < 215. { 5. } else { 10. }))
      .gap(px(if width < 230. { 2. } else { 4. }))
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
          .when(width >= 223. || selected, |el| {
            el.child(mono(
              self.library.group(scope).ids.len().to_string(),
              if selected { MINT } else { DIM },
              11.,
            ))
          })
          .on_click(cx.listener(move |v, _, w, c| v.apply(Action::Scope { scope }, w, c))),
      );
    }
    header = header.child(space()).child(self.find_button(cx)).child(
      button(
        cx,
        "media-files",
        Icon::Import,
        "Import files and locate originals",
        false,
        Action::MediaPanel { open: true },
      )
      .size(px(26.)),
    );
    let scope = m.scope;
    let group = self.library.group(scope);
    let mut list = column().flex_1().overflow_hidden().p(px(7.));
    if group.ids.is_empty() {
      let other = if scope == Scope::Assets {
        self.library.clips.ids.len()
      } else {
        self.library.assets.ids.len()
      };
      list = list.child(div().p_3().child(detail(if !self.library.query.is_empty() {
        match (scope, other) {
          (_, 0) => "No matches. Try a shorter word or clear the search.",
          (Scope::Assets, _) => "Matching selections are in Clips.",
          (Scope::Clips, _) => "Matching sources are in Assets.",
        }
      } else if scope == Scope::Assets {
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
      .children(self.find_bar(cx))
      .child(list)
  }

  fn browser_rows(
    &self,
    range: std::ops::Range<usize>,
    thumb_w: f32,
    cx: &mut Context<Self>,
  ) -> Vec<Div> {
    let m = &self.model;
    let active = m.active_inputs();
    let mut rows = Vec::with_capacity(range.len());
    for i in range {
      let Some(id) = self.library.group(m.scope).ids.get(i).cloned() else {
        continue;
      };
      let Ok(entry) = m.project.get(&id) else {
        continue;
      };
      let obj = &entry.object;
      let (glyph, label) = if crate::model::is_audio(&m.project, &id) {
        (Icon::Music, "Audio")
      } else {
        kind(obj)
      };
      let selected = m.source.as_ref() == Some(&id);
      let state = self
        .files
        .link(&id)
        .map(|l| l.state)
        .filter(|s| s.offline());
      let error = state.is_some() || self.preview.thumbs.get(&id).is_some_and(|i| i.is_err());
      let note = self.library.notes.get(&id).copied();
      let path = match obj {
        Object::Media(media) => Some(self.file_location(media.folder.as_ref(), &media.path)),
        Object::Clip(clip) => {
          m.project
            .get(&clip.source)
            .ok()
            .and_then(|entry| match &entry.object {
              Object::Media(media) => Some(self.file_location(media.folder.as_ref(), &media.path)),
              _ => None,
            })
        }
        _ => None,
      };
      let parent = path
        .as_deref()
        .and_then(|p| p.rsplit_once('/').map(|(d, _)| d));
      let meta = if let Some(state) = state {
        crate::media_files::state_name(state).to_owned()
      } else if error {
        "Offline".to_owned()
      } else if let Some(at) = note
        && let Object::Clip(clip) = obj
      {
        let text = clip
          .moments
          .iter()
          .find(|m| m.at == at)
          .map_or("", |m| m.text.as_str());
        format!("{}  ·  {text}", seconds(at))
      } else if let Some(folder) = parent
        && (self.library.ambiguous.contains(&id) || !self.library.query.is_empty())
      {
        folder.to_owned()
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
          clickable(
            ("source", i),
            match (note, path) {
              (Some(at), _) => format!("Inspect {name} at {meta} ({})", elapsed(at)),
              (_, Some(p)) => format!("Inspect {name} · {p}"),
              _ => format!("Inspect {name}"),
            },
          )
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
                  .child(txt(
                    meta,
                    if error {
                      AMBER
                    } else if note.is_some() {
                      MINT
                    } else {
                      SOFT
                    },
                    10.5,
                  )),
              ),
          )
          .on_click(cx.listener(move |v, _, w, c| {
            let action = if let Some(at) = note {
              Action::InspectInput { id: id.clone(), at }
            } else {
              Action::SelectSource {
                id: Some(id.clone()),
              }
            };
            v.apply(action, w, c)
          })),
        ),
      );
    }

    rows
  }

  fn link(&self, id: &Id, at: Time, key: &'static str, cx: &mut Context<Self>) -> Stateful<Div> {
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
          Action::InspectInput {
            id: target.clone(),
            at,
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
    let mut layers = s
      .layers
      .iter()
      .map(|layer| {
        let local = layer.span.local(at).ok().flatten();
        let transform = m
          .project
          .layer_at(layer, local.unwrap_or_default())
          .map_or(layer.transform, |v| v.0);
        (layer, local, transform)
      })
      .collect::<Vec<_>>();
    layers.sort_by(|a, b| a.2.z.total_cmp(&b.2.z));
    for (i, (layer, local, transform)) in layers.into_iter().rev().enumerate() {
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
      let active = layer.visible && local.is_some();
      let source_time = layer
        .offset
        .plus(local.unwrap_or_default())
        .unwrap_or(layer.offset);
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
          .child(self.inspector_thumbnail(&layer.source, 34., 22.))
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
              Action::InspectInput {
                id: source.clone(),
                at: source_time,
              },
              w,
              c,
            )
          })),
      );
      if let Some(Motion::Asset { id }) = &layer.motion {
        line = line.child(
          button(
            cx,
            ("motion", i),
            Icon::Animation,
            "Inspect layer animation",
            false,
            Action::InspectInput {
              id: id.clone(),
              at: local.unwrap_or_default(),
            },
          )
          .size(px(23.)),
        );
      }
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
    let Some(cut) = m.inspected_cut() else {
      return section().child(detail("No shot at this time."));
    };
    let n = m.cuts.partition_point(|c| c.span.start <= cut.span.start);
    let local = m.at.minus(cut.span.start).unwrap_or_default();
    let mut body = column().flex_none();
    if let Some(pair) = m.overlap() {
      let name = blend_name(pair.transition.blend);
      let mut info = section()
        .gap_1()
        .child(
          row()
            .child(heading(Icon::Blend, name))
            .child(space())
            .child(mono(seconds(pair.transition.duration), SOFT, 11.)),
        )
        .child(
          row()
            .w_full()
            .h(px(3.))
            .rounded(px(2.))
            .bg(rgb(EDGE))
            .child(
              div()
                .h_full()
                .w(gpui::relative(pair.progress as f32))
                .rounded(px(2.))
                .bg(rgb(MINT)),
            ),
        );
      for (i, (label, side)) in [("Outgoing", pair.outgoing), ("Incoming", pair.incoming)]
        .into_iter()
        .enumerate()
      {
        let selected = side.placement == cut.placement;
        let placement = side.placement.clone();
        let title = m.label(&side.shot);
        let time = m.at.minus(side.span.start).unwrap_or_default();
        let thumb = self.transition_thumbnail(&side.shot, time);
        info = info.child(
          clickable(
            ("transition-side", i),
            format!("Inspect {label} · {title} at {}", elapsed(time)),
          )
          .gap_2()
          .w_full()
          .h(px(47.))
          .px_1()
          .rounded(px(5.))
          .bg(rgb(if selected { SELECTED } else { RAISED }))
          .hover(|s| s.bg(rgb(HOVER)))
          .child(thumb)
          .child(
            column()
              .flex_1()
              .gap(px(2.))
              .child(strong(title, if selected { MINT } else { TEXT }, 12.))
              .child(
                row()
                  .gap_1()
                  .child(txt(label, SOFT, 10.5))
                  .child(space())
                  .child(mono(seconds(time), SOFT, 10.5).flex_none()),
              ),
          )
          .on_click(cx.listener(move |v, _, w, c| {
            v.apply(
              Action::InspectTransition {
                placement: placement.clone(),
              },
              w,
              c,
            )
          })),
        );
      }
      body = body.child(info);
    }
    body.child(self.take_details(&cut.shot, local, format!("SHOT {n:02}"), cx))
  }

  fn take_details(&self, id: &Id, local: Time, context: String, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let mut body = column().flex_none();
    let Ok(shot) = m.project.shot(id) else {
      return body;
    };
    let Ok(pic) = m.project.picture(id, local) else {
      return body.child(section().child(detail("Could not evaluate this shot.")));
    };
    let title = section()
      .gap(px(7.))
      .child(
        row()
          .child(strong(context, MINT, 11.))
          .child(space())
          .child(mono(format!("{} total", seconds(shot.duration)), SOFT, 11.)),
      )
      .child(strong(m.label(id), TEXT, 17.))
      .child(self.link(
        &shot.source,
        shot.offset.plus(local).unwrap_or_default(),
        "input",
        cx,
      ));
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
      camera = camera.child(self.link(id, local, "motion-input", cx));
    }
    body = body.child(camera);
    if let Content::Scene { scene, at, .. } = &pic.content {
      body = body.child(self.scene_details(scene, *at, cx));
    } else if let Content::Media { input, .. } = &pic.content {
      body = body.child(
        section()
          .child(heading(Icon::Video, "Original"))
          .child(self.link(&input.media, input.at, "original", cx))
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
        info = info.child(detail(
          self.file_location(media.folder.as_ref(), &media.path),
        ));
        if let Some(folder) = &media.folder {
          info = info.child(field("Source folder", folder.to_string()));
        }
        if let MediaKind::Image { size } | MediaKind::Video { size, .. } = media.media {
          info = info.child(field("Size", format!("{} × {}", size.width, size.height)));
        }
        let identity = match &media.identity {
          Some(stamp) if stamp.sha256.is_some() => "Sample + full",
          Some(_) => "Sample",
          None => "None",
        };
        info = info.child(field("Saved digest", identity));
        if self.files.open && self.show_library {
          info = info.child(self.file_details(id, media, cx));
        } else if self.preview.thumbs.get(id).is_some_and(|r| r.is_err())
          || self.source_wave.error.is_some()
          || self.files.link(id).is_some_and(|link| link.state.offline())
        {
          info = info.child(self.locate_file(cx));
        }
      }
      Object::Clip(clip) => {
        info = info
          .child(self.link(
            &clip.source,
            clip.span.start.plus(m.current()).unwrap_or_default(),
            "clip-original",
            cx,
          ))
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
          let color = plots::channel_color(i);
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
    let mut body = if matches!(entry.object, Object::Shot(_)) {
      self.take_details(id, m.current(), "FILMED INPUT".into(), cx)
    } else {
      column().flex_none().child(info)
    };
    if matches!(entry.object, Object::Scene2D(_)) {
      body = body.child(self.scene_details(id, m.current(), cx));
    }
    let mut references = section().child(heading(Icon::Shot, "Used in project"));
    let uses = match &m.occurrences {
      Ok(uses) => uses,
      Err(err) => return body.child(references.child(detail(err.clone()))),
    };
    for (i, usage) in uses.iter().enumerate() {
      let sequence = usage.sequence.clone();
      let destination = m.label(&sequence);
      let matched = if m.duration() == Time::ZERO {
        None
      } else {
        usage.sequence_time(m.current()).ok().flatten()
      };
      let at = matched.unwrap_or(usage.span.start);
      let time = if !usage.enabled {
        "Disabled"
      } else if matched.is_some() {
        "Match"
      } else {
        "Start"
      };
      let name = usage
        .shot
        .as_ref()
        .map(|key| m.label(key))
        .unwrap_or_else(|| format!("Audio · {}", usage.placement));
      let thumb = match &usage.shot {
        Some(id) => self.inspector_thumbnail(id, 52., 30.),
        None => row()
          .w(px(52.))
          .h(px(30.))
          .justify_center()
          .bg(rgb(0x212f45))
          .rounded(px(4.))
          .child(Icon::Music.draw(BLUE, 17.)),
      };
      references = references.child(
        clickable(
          ("use", i),
          format!("Go to {destination} · {name} at {}", seconds(at)),
        )
        .w_full()
        .py(px(5.))
        .gap_2()
        .hover(|s| s.bg(rgb(HOVER)))
        .child(thumb)
        .child(
          column()
            .flex_1()
            .child(row().gap_1().child(Icon::Video.draw(DIM, 11.)).child(txt(
              destination,
              SOFT,
              11.,
            )))
            .child(strong(name, TEXT, 12.))
            .child(mono(
              format!("{time}  {}", seconds(at)),
              if matched.is_some() && usage.enabled {
                MINT
              } else {
                SOFT
              },
              10.5,
            )),
        )
        .child(Icon::Arrow.draw(SOFT, 14.))
        .on_click(cx.listener(move |v, _, w, c| {
          v.apply(
            Action::Visit {
              sequence: sequence.clone(),
              at,
            },
            w,
            c,
          )
        })),
      );
    }
    if uses.is_empty() {
      references = references.child(detail("No placements in this project."));
    }
    body.child(references)
  }

  fn working_files(&self, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let files = &self.alternatives;
    let mut panel = section()
      .child(
        row()
          .gap_1()
          .child(strong("Working files", TEXT, 13.))
          .child(space())
          .when(files.busy(), |s| s.child(txt("Reading…", SOFT, 11.)))
          .child(
            button(
              cx,
              "refresh-alternatives",
              Icon::Refresh,
              "Find working files in this folder",
              files.busy(),
              Action::RefreshAlternatives {},
            )
            .size(px(24.)),
          ),
      )
      .child(
        row()
          .gap_2()
          .child(strong(files.active_name(), MINT, 13.))
          .child(card("Live", MINT, SELECTED)),
      )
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
      ));
    if let Some(message) = &files.error {
      panel = panel.child(detail(message.clone()).text_color(rgb(AMBER)));
    }
    let token = m.reference.as_ref().and_then(|r| match &r.source {
      ReferenceSource::Working { status, .. } => Some(status.token),
      _ => None,
    });
    if token.is_some() && !files.files.iter().any(|f| Some(f.status.token) == token) {
      panel = panel.child(
        detail("A is an older snapshot. Select a file to compare its current state.")
          .text_color(rgb(BLUE)),
      );
    }
    for (i, file) in files.files.iter().enumerate() {
      let selected = token == Some(file.status.token);
      let action = if selected {
        Action::Compare { revision: None }
      } else {
        Action::CompareWorking {
          token: file.status.token,
        }
      };
      let label = if selected {
        "End comparison".to_owned()
      } else {
        format!("Compare a snapshot of {}", file.name)
      };
      panel = panel.child(
        clickable(("other-work", i), label)
          .w_full()
          .gap_2()
          .flex_none()
          .p_2()
          .mt_1()
          .rounded(px(5.))
          .bg(rgb(if selected { 0x283650 } else { RAISED }))
          .hover(|s| s.bg(rgb(HOVER)))
          .child(
            column()
              .flex_1()
              .gap_1()
              .child(strong(
                file.name.clone(),
                if selected { BLUE } else { TEXT },
                12.,
              ))
              .child(txt(
                format!(
                  "{}  ·  Snapshot {}",
                  m.revision_name(file.status.base),
                  file.status.generation
                ),
                SOFT,
                11.,
              )),
          )
          .child(Icon::Compare.draw(if selected { BLUE } else { SOFT }, 16.))
          .when(!files.busy(), |s| {
            s.on_click(cx.listener(move |v, _, w, c| v.apply(action.clone(), w, c)))
          }),
      );
    }
    panel
  }

  fn versions(&self, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let mut panel = column().flex_none().child(self.working_files(cx));
    let Some(info) = &m.info else {
      return panel.child(section().child(detail(
        "History offline. Reconnect the matching project file to compare revisions.",
      )));
    };
    panel = panel.child(heading(Icon::History, "Published revisions").mx_3());
    for (i, r) in info.revisions.iter().enumerate().rev() {
      let selected = m.reference.as_ref().and_then(|p| p.revision()) == Some(r.id);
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
      (SharedString::from("history-scroll"), self.versions(cx))
    } else if let Some(id) = &self.model.source {
      (
        SharedString::from(format!("source-scroll-{id}")),
        self.source_details(id, cx),
      )
    } else {
      (SharedString::from("shot-scroll"), self.shot_details(cx))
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
