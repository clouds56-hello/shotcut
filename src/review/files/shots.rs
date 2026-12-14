//! Match a frame of the complete recording against the retained portions
//! of every working sequence. Overlapping clips may refer to the same frame.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum Inspector {
  #[default]
  Clips,
  Shots,
}

#[derive(PartialEq, Eq, Serialize)]
pub(in crate::review) struct FileShot {
  pub clip_id: String,
  #[serde(flatten)]
  pub placement: projects::Placement,
}

impl Review {
  pub(in crate::review) fn refresh_file_shots(&mut self, cx: &mut Context<Self>) {
    let Some(file) = self.files.selected().filter(|_| self.project.is_some()) else {
      self.files.shots.clear();
      self.files.usage_id = None;
      return;
    };
    let uses = self.clip_uses();
    let mut shots = Vec::new();
    for &index in &file.clips {
      let clip = &self.library.clips[index];
      for p in uses.placements(clip).unwrap_or_default() {
        shots.push(FileShot {
          clip_id: clip.segment_id.clone(),
          placement: p.clone(),
        });
      }
    }
    shots.sort_by_key(|s| (s.placement.retained.start, s.placement.retained.end));
    if self.files.shots != shots {
      self.files.usage_id = (!shots.is_empty()).then(|| control::fingerprint(&shots));
      self.files.shots = shots;
      self.files.shot_focus.set(None);
      cx.notify();
    }
    self.files.view.sync_shot(&self.files.shots);
  }

  pub(in crate::review) fn file_matches(&self) -> impl Iterator<Item = &FileShot> {
    let t = self.file_time();
    self
      .files
      .shots
      .iter()
      .filter(move |s| self.snapshot.ready && s.placement.retained.contains(&t))
  }

  pub(in crate::review) fn select_file_inspector(
    &mut self,
    panel: Inspector,
    cx: &mut Context<Self>,
  ) {
    self.files.inspector = panel;
    self.files.shot_focus.set(None);
    self.files.focus.set(None);
    cx.notify();
  }

  pub(super) fn file_timeline_button(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
    self.project.as_ref()?;
    if self.files.has_form() {
      return None;
    }
    let mut matches = self.file_matches();
    let enabled = !self.files.shots.is_empty() && !self.snapshot.seeking;
    let (tip, active) = match (matches.next(), matches.next()) {
      (Some(s), None) => (
        format!(
          "Match frame in {} · {}",
          s.placement.sequence_id, s.placement.shot_id
        ),
        true,
      ),
      (Some(_), Some(_)) => ("Choose a matching shot in the Inspector".into(), true),
      _ if self.files.shots.is_empty() => ("Recording unused in timelines".into(), false),
      _ => ("Show timeline shots from this recording".into(), false),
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
    let shots = self.files.shots.len();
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
        .when(shots != 0 && width >= px(780.), |d| {
          d.child(item(
            "legend-shots",
            Inspector::Shots,
            projects::USED,
            if shots == 1 {
              "1 shot".into()
            } else {
              format!("{shots} shots")
            },
            "Show shots in working timelines",
          ))
        }),
    )
  }

  pub(super) fn file_inspector_tabs(&self, clips: usize, cx: &Context<Self>) -> Div {
    if self.project.is_none() {
      return section_header("Clips").child(div().text_color(rgb(MUTED)).child(clips.to_string()));
    }
    let tab = |id: &'static str, panel: Inspector, title: String, tip: &'static str| {
      let active = self.files.inspector == panel;
      let color = if panel == Inspector::Clips {
        ACCENT
      } else {
        projects::USED
      };
      let label = format!("{tip} · {title}");
      tab_button(id, title, active)
        .when(active, |d| {
          d.border_color(rgb(color)).text_color(rgb(color))
        })
        .role(gpui::Role::Button)
        .aria_label(label)
        .tooltip(hint(tip))
        .flex_1()
        .h_full()
        .on_click(cx.listener(move |v, _, w, cx| {
          v.select_file_inspector(panel, cx);
          v.focus_player(w, cx);
        }))
    };
    div()
      .flex()
      .flex_none()
      .h(px(34.))
      .border_b_1()
      .border_color(rgb(BASE))
      .child(tab(
        "file-inspector-clips",
        Inspector::Clips,
        format!("Clips  {clips}"),
        "Show saved ranges",
      ))
      .child(tab(
        "file-inspector-uses",
        Inspector::Shots,
        format!("Shots  {}", self.files.shots.len()),
        "Show shots in working timelines",
      ))
  }

  pub(super) fn file_shot_list(&self, panel: Div, cx: &Context<Self>) -> Div {
    let shots = &self.files.shots;
    if shots.is_empty() {
      return panel.child(
        div()
          .p_3()
          .text_color(rgb(MUTED))
          .child("No shots from this recording in the working timelines."),
      );
    }
    let at = self.file_time();
    let row = shots
      .iter()
      .position(|s| s.placement.retained.contains(&at))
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
          let shot = view.files.shots.get(i)?;
          let placement = &shot.placement;
          Some(
            div().px_2().py(px(2.)).child(
              placement
                .match_row(i, &shot.clip_id, at, &entity)
                .w_full()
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
