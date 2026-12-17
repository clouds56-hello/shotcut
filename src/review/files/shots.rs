//! Match a frame of the complete recording against the retained portions
//! of every working sequence. Overlapping clips may refer to the same frame.
use super::*;
use serde::Serialize;

#[derive(PartialEq, Eq, Serialize)]
pub(in crate::review) struct FileShot {
  pub clip_id: String,
  #[serde(flatten)]
  pub placement: projects::Placement,
}

impl FileShot {
  fn locate_button(
    &self,
    index: usize,
    matched: bool,
    view: &Review,
    entity: &Entity<Review>,
  ) -> Stateful<Div> {
    let link = entity.downgrade();
    let generation = view.media_generation;
    let clip = self.clip_id.clone();
    let sequence = self.placement.sequence_id.clone();
    let name = self.placement.shot_id.clone();
    let button = icon_button(
      ("locate-source-shot", index),
      Icon::MatchFile,
      matched,
      format!("Show {sequence} · {name} in this recording and seek to its start"),
    )
    .w(px(26.));
    if !view.snapshot.ready {
      return button.cursor_default().opacity(0.35);
    }
    #[cfg(feature = "visual-tests")]
    let button = button.when(view.offscreen, |button| {
      button.child(view.measure_file_button(control::FileButton::LocateShot, index))
    });
    button.on_click(move |_, w, cx| {
      let _ = link.update(cx, |v, cx| {
        if v.media_generation == generation {
          let result = v.locate_file_shot(&sequence, &name, &clip, cx);
          v.finish_navigation(result, w, cx);
        }
      });
    })
  }

  pub(in crate::review) fn matches(&self, sequence: &str, shot: &str, clip: &str) -> bool {
    self.placement.sequence_id == sequence && self.placement.shot_id == shot && self.clip_id == clip
  }
}

impl Review {
  // Opening the list on the loaded file is a panel change. On another
  // recording start at its earliest use rather than an unrelated first frame.
  pub(super) fn open_file_uses(
    &mut self,
    index: usize,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let name = &self.files.sources.items[index].name;
    let uses = self
      .files
      .uses
      .get(name)
      .filter(|u| u.count() > 0)
      .ok_or("No working timeline uses for this recording.")?;
    if self.files.forms.contains_key(name) {
      return Err("Finish the clip form for this recording first.".into());
    }
    if self.files.selected_index() == Some(index) {
      self.clear_skim(cx);
    } else if let Some(first) = uses.shots.first() {
      self.open_file_match(index, Origin::shot(first), cx)?;
    } else {
      // A reference inside a pin does not establish an exact source time.
      self.open_files(Some((index, None)), cx)?;
    }
    self.set_panels(None, Some(true));
    self.show_file_uses(cx);
    Ok(())
  }

  pub(in crate::review) fn show_file_uses(&mut self, cx: &mut Context<Self>) {
    self.files.show_layers = false;
    self.select_file_inspector(Inspector::Shots, cx);
  }

  pub(super) fn locate_file_shot(
    &mut self,
    sequence: &str,
    shot: &str,
    clip: &str,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    // The list can be reordered or trimmed between paint and click.
    let origin = self
      .files
      .shots()
      .iter()
      .find(|s| s.matches(sequence, shot, clip))
      .map(Origin::shot)
      .ok_or("This shot is no longer linked to the open recording.")?;
    self.locate_origin(origin, cx)
  }

  pub(in crate::review) fn file_matches(&self) -> impl Iterator<Item = &FileShot> {
    let t = self.file_time();
    self
      .files
      .shots()
      .iter()
      .filter(move |s| self.snapshot.ready && s.placement.retained.contains(&t))
  }

  pub(super) fn file_timeline_button(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
    self.project.as_ref()?;
    if self.files.has_form() {
      return None;
    }
    let mut matches = self.file_matches();
    let enabled = self.files.use_count() > 0 && !self.snapshot.seeking;
    let (tip, active) = if let Some((link, _, at)) = self.file_layer_match() {
      (
        format!("Return to {} at {}", link.destination(), format_time(at)),
        true,
      )
    } else {
      match (matches.next(), matches.next()) {
        (Some(s), None) => (
          format!(
            "Match frame in {} · {}",
            s.placement.sequence_id, s.placement.shot_id
          ),
          true,
        ),
        (Some(_), Some(_)) => ("Choose a matching shot in the Inspector".into(), true),
        _ if self.files.use_count() == 0 => ("Recording unused in timelines".into(), false),
        _ if !self.files.layers().is_empty() => {
          ("Show timeline uses from this recording".into(), false)
        }
        _ => ("Show timeline shots from this recording".into(), false),
      }
    };
    Some(
      icon_button(
        "file-to-timeline",
        Icon::MatchTimeline,
        active,
        format!("{tip}    ⇧F"),
      )
      .when_else(
        enabled,
        |d| d.on_click(cx.listener(|v, _, w, cx| v.match_shortcut(w, cx))),
        |d| d.opacity(0.35).cursor_default(),
      ),
    )
  }

  pub(in crate::review) fn file_range_legend(
    &self,
    width: Pixels,
    cx: &Context<Self>,
  ) -> Option<Div> {
    let file = self.files.selected()?;
    let shots = self.files.shots().len();
    let layers = self.files.layers().len();
    if self.files.has_form() {
      return None;
    }
    let item = |id: &'static str, panel: Inspector, color, label: String, tip: &'static str| {
      div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(format!("{tip} · {label}"))
        .tooltip(hint(tip))
        .flex()
        .items_center()
        .gap_1()
        .cursor_pointer()
        .text_color(rgb(MUTED))
        .hover(|d| d.text_color(rgb(TEXT)))
        .child(div().size(px(8.)).bg(rgb(color)))
        .child(label)
        .on_click(cx.listener(move |v, _, w, cx| {
          v.set_panels(None, Some(true));
          v.select_file_inspector(panel, cx);
          v.focus_player(w, cx);
        }))
    };
    Some(
      div()
        .flex()
        .flex_none()
        .gap_3()
        .when(!file.clips.is_empty(), |d| {
          d.child(item(
            "legend-clips",
            Inspector::Clips,
            ACCENT,
            count_label(file.clips.len()),
            "Show saved ranges",
          ))
        })
        .when(
          shots + layers != 0 && width >= px(if layers > 0 && shots > 0 { 890. } else { 780. }),
          |d| {
            d.child(item(
              "legend-shots",
              Inspector::Shots,
              projects::USED,
              projects::usage_label(shots, layers),
              "Show shots and layers in working timelines",
            ))
          },
        ),
    )
  }

  pub(super) fn file_use_list(&self, panel: Div, cx: &Context<Self>) -> Div {
    let shots = self.files.shots();
    let layers = self.files.layers();
    let panel = panel.when(!shots.is_empty() && !layers.is_empty(), |r| {
      let tabs = [
        ("file-shots-list", "Shots", shots.len(), false),
        ("file-layers-list", "Layers", layers.len(), true),
      ];
      r.child(
        div()
          .flex()
          .flex_none()
          .h(px(29.))
          .bg(rgb(BASE))
          .children(tabs.into_iter().map(|(id, title, count, is_layers)| {
            let label = format!("{title}  {count}");
            let tab = tab_button(id, label.clone(), self.files.layers_visible() == is_layers)
              .role(gpui::Role::Button)
              .aria_label(label.clone())
              .tooltip(hint(label))
              .flex_1()
              .h_full()
              .on_click(cx.listener(move |v, _, w, cx| {
                v.files.show_layers = is_layers;
                v.files.shot_focus.set(None);
                v.focus_player(w, cx);
                cx.notify();
              }));
            #[cfg(feature = "visual-tests")]
            let tab = tab.relative().child(self.measure_monitor(id));
            tab
          })),
      )
    });
    if self.files.layers_visible() {
      let entity = cx.entity();
      return panel.child(
        uniform_list("file-layers", layers.len(), move |range, _, cx| {
          let view = entity.read(cx);
          range
            .filter_map(|i| {
              let layer = view.files.layers().get(i)?;
              let row = layer.link.row(i, &layer.clip_ids, view, &entity)?;
              Some(div().w_full().px_2().py(px(2.)).child(row))
            })
            .collect()
        })
        .track_scroll(&self.files.layer_scroll)
        .flex_1()
        .min_h(px(0.)),
      );
    }
    if shots.is_empty() {
      return panel.child(
        div()
          .p_3()
          .text_color(rgb(MUTED))
          .child("No shots from this recording in the working timelines."),
      );
    }
    let at = self.file_time();
    let matched = self
      .files
      .view
      .origin
      .as_ref()
      .and_then(|o| shots.iter().position(|s| o.identifies(s)));
    let row = matched
      .filter(|&i| shots[i].placement.retained.contains(&at))
      .or_else(|| {
        shots
          .iter()
          .position(|s| s.placement.retained.contains(&at))
      })
      .unwrap_or_else(|| {
        shots
          .partition_point(|s| s.placement.retained.start <= at)
          .min(shots.len() - 1)
      });
    if self.files.shot_focus.replace(Some(row)) != Some(row) {
      self
        .files
        .shot_scroll
        .scroll_to_item(row, ScrollStrategy::Nearest);
    }
    let entity = cx.entity();
    let rows = uniform_list("file-shots", shots.len(), move |range, _, cx| {
      let view = entity.read(cx);
      range
        .filter_map(|i| {
          let shot = view.files.shots().get(i)?;
          let placement = &shot.placement;
          let locate = shot.locate_button(i, matched == Some(i), view, &entity);
          Some(
            div()
              .w_full()
              .px_2()
              .py(px(2.))
              .flex()
              .items_center()
              .gap(px(3.))
              .child(locate)
              .child(
                placement
                  .match_row(i, &shot.clip_id, at, &entity)
                  .flex_1()
                  .min_w(px(0.))
                  .h(px(48.)),
              ),
          )
        })
        .collect()
    })
    .track_scroll(&self.files.shot_scroll)
    .flex_1()
    .min_h(px(0.));
    panel.child(rows)
  }
}
