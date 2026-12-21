use super::*;

/// Compact library rows preserve the clock. The inspector always has
/// the full time, source type and name.
fn duration_label(object: &Object, label: &str, duration: Time, compact: bool) -> String {
  let full = seconds(duration);
  if !compact {
    return format!("{label}  ·  {full}");
  }
  let small = match object {
    Object::Scene2D(_) => "2D",
    Object::Scene3D(_) => "3D",
    Object::Animation(_) => "Motion",
    _ => label,
  };
  let clock = if duration.as_seconds() < 60. {
    let s = full.strip_suffix(" s").unwrap_or(&full);
    let short = s.trim_end_matches('0').trim_end_matches('.');
    format!("{short}s")
  } else {
    full.trim_end_matches(".00").to_owned()
  };
  if clock.len() > 6 {
    clock
  } else {
    format!("{small} · {clock}")
  }
}

impl Review {
  pub(in crate::ui) fn browser(&self, width: f32, cx: &mut Context<Self>) -> Div {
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
      let (hint, layer, when) = match self.library.parts.get(&id) {
        Some(review_core::SourceMatch::Layer { layer, source, at }) => (
          Some(format!("{} · {}", layer, m.label(source))),
          Some(layer.clone()),
          Some(*at),
        ),
        Some(review_core::SourceMatch::Light { light }) => {
          (Some(format!("Light · {light}")), None, None)
        }
        None => (None, None, note),
      };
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
        if matches!(obj, Object::Title(_)) {
          "Text unavailable".to_owned()
        } else {
          "Offline".to_owned()
        }
      } else if let Some(detail) = &hint {
        detail.clone()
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
      } else if let Object::Title(title) = obj {
        title.text.replace('\n', "  ·  ")
      } else if let Ok(Some(dt)) = m.project.duration(&id) {
        duration_label(obj, label, dt, thumb_w < 60.)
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
              _ if hint.is_some() => format!("Inspect {name} · {meta}"),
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
                  .when(
                    matches!(obj,Object::Clip(c) if c.suggested_camera.is_some()),
                    |b| b.child(Icon::Camera.draw(MINT, 12.)),
                  )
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
            let action = Action::SelectSource {
              id: Some(id.clone()),
              at: when,
              layer: layer.clone(),
            };
            v.apply(action, w, c)
          })),
        ),
      );
    }

    rows
  }
}
