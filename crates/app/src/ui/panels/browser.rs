use super::*;
use crate::library::Drawer;
use crate::ui::counts::Count;
mod filters;
mod frame;
mod order;

/// Compact library rows preserve the clock. The inspector always has
/// the full time, source type and name.
fn brief_duration(time: Time) -> String {
  let full = seconds(time);
  full
    .strip_suffix(" s")
    .map(|s| format!("{}s", s.trim_end_matches('0').trim_end_matches('.')))
    .unwrap_or_else(|| full.trim_end_matches(".00").to_owned())
}

fn compact_duration(time: Time) -> String {
  if time >= Time::seconds(60) {
    brief_duration(Time::seconds(time.as_seconds().round() as u64))
  } else {
    brief_duration(time)
  }
}

fn duration_label(object: &Object, label: &str, duration: Time, compact: bool) -> String {
  if let Object::Media(m) = object
    && let MediaKind::Frames(frames) = &m.media
  {
    return format!("{}f · {}", frames.members.len(), brief_duration(duration));
  }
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

fn scope_label(scope: Scope) -> &'static str {
  match scope {
    Scope::Assets => "Assets",
    Scope::Clips => "Clips",
    Scope::Scenes => "Scenes",
    Scope::Shots => "Shots",
  }
}

impl Review {
  pub(in crate::ui) fn browser_tools(&self, width: f32, cx: &mut Context<Self>) -> Div {
    let edge = px(if width < 210. { 23. } else { 26. });
    let import = button(
      cx,
      "media-files",
      Icon::Import,
      "Import files and locate originals",
      false,
      Action::MediaPanel { open: true },
    )
    .size(edge);
    row()
      .gap(px(if width < 210. { 1. } else { 3. }))
      .flex_none()
      .child(
        self.trace_control(
          "frame-inputs",
          div().flex_none().child(
            button(
              cx,
              "frame-inputs",
              Icon::FrameInputs,
              if matches!(self.library.page, BrowserPage::Inputs(Some(_))) {
                "Return to shot order"
              } else if self.library.page.inputs() {
                "Return to the full library"
              } else {
                "Show inputs in the displayed frame"
              },
              self.library.page.inputs(),
              Action::FrameInputs {
                open: !self.library.page.inputs(),
              },
            )
            .size(edge),
          ),
        ),
      )
      .child(if self.showing_order().is_some() {
        self.order_filter_button(width, cx)
      } else {
        self.filter_button(width, cx)
      })
      .child(self.trace_control(
        "find-sources",
        div().flex_none().child(self.find_button(cx).size(edge)),
      ))
      .child(self.trace_control("import-files", div().flex_none().child(import)))
  }

  fn collection_count(&self, scope: Scope) -> Count {
    let group = self.library.group(scope);
    if group.loading {
      Count::Loading
    } else if group.error.is_some() {
      Count::Failed
    } else if group.selection.filtered() || !self.library.query.trim().is_empty() {
      Count::Matches(group.ids.len(), group.total)
    } else {
      Count::All(group.total)
    }
  }

  fn collections(&self, width: f32, cx: &mut Context<Self>) -> Stateful<Div> {
    let mut header = row()
      .id("library-tabs")
      .role(gpui::Role::TabList)
      .aria_label("Library")
      .h(px(45.))
      .flex_none()
      .border_b_1()
      .border_color(rgb(EDGE));
    for (i, scope) in Scope::ALL.into_iter().enumerate() {
      let label = scope_label(scope);
      let selected = scope == self.model.scope;
      let group = self.library.group(scope);
      let filtered = group.selection.filtered();
      let count = self.collection_count(scope);
      let mut tip = format!("{label}    {}", count.description());
      if filtered {
        tip.push_str(" · Filtered");
      } else if group.selection.active() {
        tip.push_str(" · Sorted");
      }
      let tab = clickable(("scope", i), tip)
        .role(gpui::Role::Tab)
        .aria_selected(selected)
        .flex_col()
        .justify_center()
        .size_full()
        .border_b_2()
        .border_color(rgb(if selected { MINT } else { PANEL }))
        .hover(|h| h.bg(rgb(RAISED)))
        .child(count.tab(
          label,
          width / Scope::ALL.len() as f32,
          selected,
          filtered,
          if selected || group.selection.active() {
            MINT
          } else {
            DIM
          },
        ))
        .on_click(cx.listener(move |v, _, w, c| v.apply(Action::Scope { scope }, w, c)));
      header = header.child(self.trace_control(
        format!("scope-{}", label.to_ascii_lowercase()),
        div().min_w_0().flex_1().h_full().child(tab),
      ));
    }
    header
  }

  fn empty_collection(&self, scope: Scope, cx: &mut Context<Self>) -> Div {
    let filtered = self.library.group(scope).selection.active();
    let searching = !self.library.query.is_empty();
    let message = if filtered {
      "No matches. Adjust or reset the filters."
    } else if searching {
      "No matches in this list."
    } else {
      match scope {
        Scope::Assets => "No assets in this project.",
        Scope::Clips => "No saved selections yet.",
        Scope::Scenes => "No scenes in this project.",
        Scope::Shots => "No shots in this project.",
      }
    };
    let mut empty = column().p_3().gap_2().child(detail(message));
    if searching {
      let mut any = false;
      for s in Scope::ALL {
        let group = self.library.group(s);
        if s == scope || group.ids.is_empty() {
          continue;
        }
        any = true;
        let label = scope_label(s);
        let name = format!("{label}  ·  {}", self.collection_count(s).label(100.));
        empty = empty.child(
          clickable(
            ("other-matches", s as usize),
            format!("Show matches in {label}"),
          )
          .h(px(26.))
          .px_2()
          .rounded(px(5.))
          .bg(rgb(RAISED))
          .hover(|d| d.bg(rgb(HOVER)))
          .child(strong(name, MINT, 12.))
          .on_click(cx.listener(move |v, _, w, c| v.apply(Action::Scope { scope: s }, w, c))),
        );
      }
      if !any && !filtered {
        empty = empty.child(detail("Try a shorter word or clear the search."));
      }
    }
    empty
  }

  pub(in crate::ui) fn browser(
    &mut self,
    width: f32,
    compact: bool,
    cx: &mut Context<Self>,
  ) -> Div {
    if self.files.open {
      return self.media_browser(width, compact, cx);
    }
    match self.library.page {
      BrowserPage::Inputs(_) => return self.frame_browser(width, cx),
      BrowserPage::Order(side) => return self.order_browser(side, width, cx),
      BrowserPage::Collections => {}
    }
    let m = &self.model;
    let header = self.collections(width, cx);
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
      list = list.child(self.empty_collection(scope, cx));
    } else {
      let thumb_w = if width < 204. { 52. } else { 67. };
      list = list
        .on_scroll(cx.listener(move |v, e: &gpui::ScrollEvent, w, _| {
          if v.library.group(scope).scroll.is_scrollable()
            && e.delta.pixel_delta(w.line_height()).y != px(0.)
          {
            v.library.browsed(scope);
          }
        }))
        .child(
          gpui::uniform_list(
            ("sources", scope as usize),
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
      .when(scope == Scope::Shots, |panel| {
        panel.children(self.sequence_order_link(width, cx))
      })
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
    let active = self.preview.frame_inputs(m);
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
      let cue = self.library.cues.get(&id);
      let note = cue.map(|c| c.at);
      let tile = Tile::live(id.clone(), note);
      let error = state.is_some()
        || self.preview.tile(&tile).is_some_and(|i| i.is_err())
        || (selected && self.source_wave.missing.is_some());
      let (hint, layer, when) = match self.library.parts.get(&id) {
        Some(review_core::SourceMatch::Layer { layer, source, at }) => (
          Some(format!(
            "{} · {}",
            crate::model::part_name(&m.project, &id, layer),
            m.label(source)
          )),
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
      let selection = &self.library.group(m.scope).selection;
      let source_order = selection.order == review_core::SourceOrder::SourceTime;
      let trims = self.library.clip_inputs.get(&id).map(|ranges| ranges.len());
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
      } else if let Some(crate::library::Cue {
        at,
        member: Some(frame),
      }) = cue
      {
        format!("#{}  ·  {}", frame.number, elapsed(*at))
      } else if let Some(at) = note
        && let Object::Clip(clip) = obj
      {
        let text = clip
          .moments
          .iter()
          .find(|m| m.at == at)
          .map_or("", |m| m.text.as_str());
        format!("{}  ·  {text}", seconds(at))
      } else if !source_order
        && let Some(folder) = parent
        && (self.library.ambiguous.contains(&id) || !self.library.query.is_empty())
      {
        folder.to_owned()
      } else if let Object::Clip(c) = obj
        && thumb_w < 60.
      {
        // Long shared prefixes often hide the recording time in the
        // name. Retain it beside the duration in the compact browser.
        let at = elapsed(c.span.start);
        let start = at.trim_end_matches('0').trim_end_matches('.');
        format!("{start} · {}", compact_duration(c.span.duration))
      } else if source_order && let Object::Clip(c) = obj {
        let detail = if selection.source.is_some() {
          brief_duration(c.span.duration)
        } else {
          m.label(&c.source)
        };
        format!("{} · {detail}", elapsed(c.span.start))
      } else if let Object::Clip(c) = obj {
        let brief = brief_duration(c.span.duration);
        let original = if self.library.ambiguous.contains(&c.source) {
          path
            .as_deref()
            .and_then(|p| p.rsplit('/').next())
            .map(str::to_owned)
            .unwrap_or_else(|| c.source.to_string())
        } else {
          m.label(&c.source)
        };
        format!("{brief} · {original}")
      } else if let Some(count) = trims
        && let Object::Media(media) = obj
      {
        let clips = count_label(count, "clip");
        if let MediaKind::Image { size } = media.media {
          format!("{clips} · {}×{}", size.width, size.height)
        } else if let Ok(Some(duration)) = m.project.duration(&id) {
          if thumb_w < 60. {
            format!("{clips} · {}", compact_duration(duration))
          } else {
            format!("{} · {clips}", brief_duration(duration))
          }
        } else {
          clips
        }
      } else if let Object::Shot(shot) = obj {
        let input = m.label(&shot.source);
        let duration = m
          .project
          .duration(&id)
          .ok()
          .flatten()
          .map(brief_duration)
          .unwrap_or_default();
        format!("{duration} · {input}")
      } else if let Some(stage) = obj.stage() {
        let space = if matches!(obj, Object::Scene2D(_)) {
          "2D"
        } else {
          "3D"
        };
        let layers = count_label(stage.layers.len(), "layer");
        if thumb_w < 60. {
          format!("{space} · {layers}")
        } else {
          format!("{space} · {layers} · {}", brief_duration(stage.duration))
        }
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
      let name = if self.library.ambiguous.contains(&id)
        && matches!(m.scope, Scope::Scenes | Scope::Shots)
      {
        format!("{id} · {}", entry.name)
      } else {
        entry.name.clone()
      };
      let showing = active.iter().any(|r| r.id == id);
      let camera = matches!(obj, Object::Clip(c) if c.suggested_camera.is_some());
      let score = match obj {
        Object::Clip(c) => c.image_quality,
        _ => None,
      };
      let uses = self.library.uses(&id);
      let mut tip = match (note, path) {
        (Some(at), _) => format!("Inspect {name} at {meta} ({})", elapsed(at)),
        (_, Some(p)) => format!("Inspect {name} · {p}"),
        _ if hint.is_some() || matches!(m.scope, Scope::Scenes | Scope::Shots) => {
          format!("Inspect {name} · {meta}")
        }
        _ => format!("Inspect {name}"),
      };
      if let Some(frame) = cue.and_then(|cue| cue.member.as_ref()) {
        tip.push_str(&format!("    {}", frame.path));
      }
      if let Some(q) = score {
        tip.push_str(&format!(" · Image quality {q}/100"))
      }
      if let Some(count) = trims {
        tip.push_str(&format!(
          " · {} from this input",
          count_label(count, "clip")
        ));
      }
      uses.describe(&mut tip);
      rows.push(
        self.trace_control(
          format!("source-row-{id}"),
          div()
            .w_full()
            .h(px(crate::library::ROW_HEIGHT))
            .pb(px(3.))
            .child(
              clickable(SharedString::from(format!("source-{id}")), tip)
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
                    .source_tile(&tile, thumb_w, thumb_w * 9. / 16.)
                    .relative()
                    .when_some(self.use_badge(&id, uses, Some(selection)), |tile, badge| {
                      tile.child(
                        badge
                          .absolute()
                          .bottom_0()
                          .right_0()
                          .px_1()
                          .bg(rgba(0x080b10e0))
                          .rounded_tl(px(3.)),
                      )
                    }),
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
                        .when(!camera || thumb_w >= 60., |r| {
                          r.child(glyph.draw(if showing { MINT } else { DIM }, 12.))
                        })
                        .when(camera, |r| r.child(Icon::Camera.draw(MINT, 12.)))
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
        ),
      );
    }

    rows
  }
}
