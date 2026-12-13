//! The sequence list is indexed by placement. The library list is indexed
//! by source, so a clip can appear in several shots without being duplicated.
use super::*;
use gpui::{ObjectFit, img};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum Scope {
  #[default]
  InCut,
  All,
}

impl Review {
  pub(in crate::review) fn panel_buttons(
    &self,
    pool: bool,
    inspector: bool,
    cx: &Context<Self>,
  ) -> Div {
    div()
      .flex()
      .gap_1()
      .flex_none()
      .child(
        button("sequence-sources", "Clips", pool).on_click(cx.listener(move |v, _, w, cx| {
          v.set_panels(Some(!pool), None);
          v.focus_player(w, cx);
          cx.notify();
        })),
      )
      .child(
        button("sequence-inspector", "Inspector", inspector).on_click(cx.listener(
          move |v, _, w, cx| {
            v.set_panels(None, Some(!inspector));
            v.focus_player(w, cx);
            cx.notify();
          },
        )),
      )
  }

  pub(in crate::review) fn sequence_library(&self, cx: &Context<Self>) -> Div {
    let entity = cx.entity();
    let used = self.studio.scope == Scope::InCut;
    let len = if used {
      self.visible.len()
    } else {
      self.library.clips.len()
    };
    let list = uniform_list(
      if used { "cut-clips" } else { "all-clips" },
      len,
      move |rows, window, cx| {
        let state = entity.read(cx);
        rows
          .filter_map(|row| {
            let key = used.then(|| state.visible.get(row).copied()).flatten();
            let index = if used {
              state.tape.placements.source(key?)
            } else {
              row
            };
            let clip = state.library.clips.get(index)?;
            let selected = if used {
              key == state.selected
            } else {
              state
                .selected
                .is_some_and(|k| state.tape.placements.source(k) == index)
            };
            let picture = state.thumbnails.poster(
              state.source_dir.as_deref(),
              clip,
              clip.start_ms..clip.end_ms,
              window,
              cx,
            );
            let title = key.map_or_else(
              || format!("#{:03}", index + 1),
              |k| state.shot_id(k).to_owned(),
            );
            let time = key.map_or(clip.end_ms - clip.start_ms, |_| {
              state.tape.timing().end_ms(row) - state.tape.timing().start_ms(row)
            });
            let description = clip.description.clone();
            let action = if used {
              "Seek to shot"
            } else {
              "Open in Library"
            };
            let weak = entity.downgrade();
            Some(
              div()
                .id(("sequence-clip", row))
                .w_full()
                .overflow_hidden()
                .h(px(66.))
                .px_2()
                .flex()
                .items_center()
                .gap_2()
                .cursor_pointer()
                .border_l_2()
                .border_color(rgb(if selected { ACCENT } else { PANEL }))
                .bg(rgb(if selected { SELECTED } else { PANEL }))
                .when(!selected, |r| r.hover(|s| s.bg(rgb(RAISED))))
                .tooltip(hint(format!(
                  "{action}    {}    {}",
                  clip.source_file, description
                )))
                .child(
                  div()
                    .flex_none()
                    .w(px(78.))
                    .h(px(44.))
                    .rounded(px(3.))
                    .overflow_hidden()
                    .bg(rgb(BASE))
                    .when_some(picture, |d, p| {
                      d.child(img(p).size_full().object_fit(ObjectFit::Cover))
                    }),
                )
                .child(
                  div()
                    .w(px(LIBRARY_WIDTH - 106.))
                    .flex_none()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .text_size(px(11.))
                    .child(
                      div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                          div()
                            .flex_1()
                            .truncate()
                            .text_color(rgb(if selected { ACCENT } else { TEXT }))
                            .child(title),
                        )
                        .child(
                          div()
                            .text_color(rgb(MUTED))
                            .child(format!("{:.1}s", time as f64 / 1000.)),
                        ),
                    )
                    .child(div().w_full().truncate().child(description))
                    .child(
                      div()
                        .truncate()
                        .text_color(rgb(MUTED))
                        .text_size(px(10.))
                        .child(format!(
                          "{} / 5    {}",
                          clip.image_quality.score,
                          format_time(clip.start_ms)
                        )),
                    ),
                )
                .on_click(move |_, w, cx| {
                  let _ = weak.update(cx, |v, cx| {
                    if v.preview.is_none() || v.tape.dragging() || v.scrub.is_some() {
                      return;
                    }
                    if key.is_some() {
                      if v.visible.get(row).copied() != key {
                        return;
                      }
                      v.seek_tape(v.tape.timing().join_ms(row), 0., cx);
                    } else if let Err(e) =
                      v.open_library_clip(index, v.library.clips[index].start_ms, cx)
                    {
                      v.studio.error = Some(e);
                      cx.notify();
                    }
                    v.focus_player(w, cx);
                  });
                }),
            )
          })
          .collect()
      },
    )
    .when(used, |l| l.track_scroll(&self.scroll))
    .flex_1()
    .min_h(px(0.));
    let tab = |id: &'static str, label: String, scope| {
      button(id, label, self.studio.scope == scope)
        .flex_1()
        .h(px(23.))
        .text_size(px(11.))
        .on_click(cx.listener(move |v, _, w, cx| {
          v.studio.scope = scope;
          v.focus_player(w, cx);
          cx.notify();
        }))
    };
    div()
      .flex_none()
      .w(px(LIBRARY_WIDTH))
      .flex()
      .flex_col()
      .bg(rgb(PANEL))
      .border_r_1()
      .border_color(rgb(BASE))
      .child(section_header("Clips"))
      .child(
        div()
          .flex()
          .px_2()
          .gap_1()
          .h(px(33.))
          .items_center()
          .flex_none()
          .child(tab(
            "in-cut",
            format!("In cut   {}", self.visible.len()),
            Scope::InCut,
          ))
          .child(tab(
            "all-sources",
            format!("All   {}", self.library.clips.len()),
            Scope::All,
          )),
      )
      .child(list)
  }
}
