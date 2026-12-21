use super::*;
use crate::library::Drawer;
mod filters;

/// Compact library rows preserve the clock. The inspector always has
/// the full time, source type and name.
fn brief_duration(time: Time) -> String {
  let full = seconds(time);
  full
    .strip_suffix(" s")
    .map(|s| format!("{}s", s.trim_end_matches('0').trim_end_matches('.')))
    .unwrap_or_else(|| full.trim_end_matches(".00").to_owned())
}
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
  let clock = brief_duration(duration);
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
      .px(px(if width < 215. { 4. } else { 7. }))
      .gap(px(if width < 230. { 1. } else { 3. }))
      .border_b_1()
      .border_color(rgb(EDGE));
    for (i, (scope, label)) in [(Scope::Assets, "Assets"), (Scope::Clips, "Clips")]
      .into_iter()
      .enumerate()
    {
      let selected = scope == m.scope;
      let group = self.library.group(scope);
      header = header.child(
        clickable(("scope", i), label)
          .gap(px(4.))
          .h_full()
          .px(px(if width < 210. { 3. } else { 4. }))
          .border_b_2()
          .border_color(rgb(if selected { MINT } else { PANEL }))
          .hover(|h| h.bg(rgb(RAISED)))
          .child(
            strong(
              label,
              if selected { TEXT } else { SOFT },
              if width < 210. { 12. } else { 13. },
            )
            .flex_none(),
          )
          .when(width >= 244. || selected, |el| {
            el.child(mono(
              group.count_label(),
              if selected { MINT } else { DIM },
              11.,
            ))
          })
          .on_click(cx.listener(move |v, _, w, c| v.apply(Action::Scope { scope }, w, c))),
      );
    }
    header = header
      .child(space())
      .child(self.filter_button(width, cx))
      .child(
        self
          .find_button(cx)
          .size(px(if width < 210. { 23. } else { 26. })),
      )
      .child(
        button(
          cx,
          "media-files",
          Icon::Import,
          "Import files and locate originals",
          false,
          Action::MediaPanel { open: true },
        )
        .size(px(if width < 210. { 23. } else { 26. })),
      );
    let scope = m.scope;
    let group = self.library.group(scope);
    let mut list = column().flex_1().overflow_hidden().p(px(7.));
    if group.loading {
      list = list.child(div().p_3().child(detail("Counting uses…")));
    } else if let Some(e) = &group.error {
      list = list.child(
        div()
          .p_3()
          .child(detail(format!("Cannot list matches. {e}"))),
      );
    } else if group.ids.is_empty() {
      let other = if scope == Scope::Assets {
        self.library.clips.ids.len()
      } else {
        self.library.assets.ids.len()
      };
      list = list.child(div().p_3().child(detail(if group.selection.active() {
        "No matches. Adjust the filters or reset them above."
      } else if !self.library.query.is_empty() {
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
      .children(self.library_filters(width, cx))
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
      let error = state.is_some()
        || self.preview.thumbs.get(&id).is_some_and(|i| i.is_err())
        || (selected && self.source_wave.missing.is_some());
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
      let source_order =
        self.library.group(m.scope).selection.order == review_core::SourceOrder::SourceTime;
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
      } else if source_order && let Object::Clip(c) = obj {
        let detail = if self.library.clips.selection.source.is_some() {
          brief_duration(c.span.duration)
        } else {
          m.label(&c.source)
        };
        format!("{} · {detail}", elapsed(c.span.start))
      } else if let Some(folder) = parent
        && (self.library.ambiguous.contains(&id) || !self.library.query.is_empty())
      {
        folder.to_owned()
      } else if let Object::Clip(c) = obj {
        let brief = brief_duration(c.span.duration);
        let original = path
          .as_deref()
          .and_then(|p| p.rsplit('/').next())
          .map(str::to_owned)
          .unwrap_or_else(|| m.label(&c.source));
        format!("{brief} · {original}")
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
      let score = match obj {
        Object::Clip(c) => c.image_quality,
        _ => None,
      };
      let uses = self.library.uses(m.scope, &id);
      let mut tip = match (note, path) {
        (Some(at), _) => format!("Inspect {name} at {meta} ({})", elapsed(at)),
        (_, Some(p)) => format!("Inspect {name} · {p}"),
        _ if hint.is_some() => format!("Inspect {name} · {meta}"),
        _ => format!("Inspect {name}"),
      };
      if let Some(q) = score {
        tip.push_str(&format!(" · Image quality {q}/100"))
      }
      if let Some(n) = uses {
        tip.push_str(&format!(" · Uses {n}"))
      }
      rows.push(
        div().w_full().h(px(54.)).pb(px(3.)).child(
          clickable(("source", i), tip)
            .gap(px(9.))
            .w_full()
            .h_full()
            .flex_none()
            .rounded(px(6.))
            .p(px(6.))
            .when(selected, |r| r.bg(rgb(SELECTED)))
            .hover(|s| s.bg(rgb(HOVER)))
            .child(
              self
                .thumbnail(&id, thumb_w, thumb_w * 9. / 16.)
                .relative()
                .when_some(
                  uses.filter(|_| {
                    self.library.group(m.scope).selection.usage
                      != Some(review_core::SourceUsage::Unused)
                  }),
                  |tile, n| {
                    tile.child(
                      mono(format!("×{n}"), TEXT, 10.)
                        .absolute()
                        .bottom_0()
                        .right_0()
                        .px_1()
                        .bg(rgba(0x080b10e0))
                        .rounded_tl(px(3.)),
                    )
                  },
                ),
            )
            .child(
              column()
                .flex_1()
                .gap(px(4.))
                .child(
                  row()
                    .gap_1()
                    .child(strong(name, if selected { MINT } else { TEXT }, 12.).flex_1())
                    .when_some(score, |el, q| {
                      el.child(mono(format!("Q{q}"), SOFT, 10.).flex_none())
                    }),
                )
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
