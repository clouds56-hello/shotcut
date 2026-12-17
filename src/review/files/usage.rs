//! A recording can have many clips and each clip can have several uses.
//! Key by the resolved recording name so folder rescans and relinking do
//! not move a usage indicator to the wrong tile.
use super::shots::FileShot;
use super::*;
use std::collections::BTreeMap;

// Unused files are absent. A standalone folder may have a "used" tag
// without any known project placements.
pub(super) type FileUses = BTreeMap<String, Uses>;

#[derive(serde::Serialize)]
pub(super) struct FileLayer {
  pub clip_ids: Vec<String>,
  #[serde(flatten)]
  pub link: projects::LayerUse,
}

#[derive(Default, serde::Serialize)]
pub(super) struct Uses {
  pub shots: Vec<FileShot>,
  pub layers: Vec<FileLayer>,
}

impl Uses {
  pub fn count(&self) -> usize {
    self.shots.len() + self.layers.len()
  }
  pub fn label(&self) -> String {
    projects::usage_label(self.shots.len(), self.layers.len())
  }
}

#[derive(Default, Clone, Copy, serde::Serialize)]
pub(in crate::review) struct Counts {
  pub all: usize,
  pub used: usize,
  pub unused: usize,
}

impl Browser {
  pub(super) fn index_usage(&mut self, clips: &[Clip], uses: &projects::ClipUses) -> bool {
    let mut next = FileUses::new();
    for file in &self.sources.items {
      let mut slots = HashMap::new();
      for clip in file.clips.iter().map(|&i| &clips[i]) {
        if !uses.used(clip) {
          continue;
        }
        let list = next.entry(file.name.clone()).or_default();
        if let Some(placements) = uses.placements(clip) {
          list.shots.extend(placements.iter().map(|p| FileShot {
            clip_id: clip.segment_id.clone(),
            placement: p.clone(),
          }));
          for link in uses.layers(clip) {
            // A pin can reference many clips from this recording. It still
            // has just one location in the parent timeline.
            let slot = *slots.entry(&link.usage_id).or_insert_with(|| {
              list.layers.push(FileLayer {
                clip_ids: vec![],
                link: link.clone(),
              });
              list.layers.len() - 1
            });
            list.layers[slot].clip_ids.push(clip.segment_id.clone());
          }
        }
      }
    }
    for list in next.values_mut() {
      list
        .shots
        .sort_by_key(|s| (s.placement.retained.start, s.placement.retained.end));
    }
    let membership_changed = self.uses.keys().ne(next.keys());
    self.pool_usage_id = (!next.is_empty()).then(|| control::fingerprint(&next));
    self.uses = next;
    membership_changed
  }

  fn selected_uses(&self) -> Option<&Uses> {
    self.selected().and_then(|file| self.uses.get(&file.name))
  }

  pub(in crate::review) fn shots(&self) -> &[FileShot] {
    self.selected_uses().map_or(&[], |u| &u.shots)
  }
  pub(super) fn layers(&self) -> &[FileLayer] {
    self.selected_uses().map_or(&[], |u| &u.layers)
  }
  pub(in crate::review) fn use_count(&self) -> usize {
    self.selected_uses().map_or(0, Uses::count)
  }

  pub(super) fn layers_visible(&self) -> bool {
    !self.layers().is_empty() && (self.show_layers || self.shots().is_empty())
  }

  pub(super) fn sync_selected_uses(&mut self) {
    let uses = self
      .selected
      .and_then(|i| self.sources.items.get(i))
      .and_then(|file| self.uses.get(&file.name));
    let id = uses.filter(|u| u.count() > 0).map(control::fingerprint);
    if id != self.usage_id {
      self.usage_id = id;
      self.shot_focus.set(None);
    }
    self.view.sync_origin(uses);
  }

  pub(super) fn filter(&mut self, query: &str, thumbnails: &Thumbnails) {
    let mut counts = Counts::default();
    self.visible.clear();
    self.visible_clip_count = 0;
    for (i, file) in self.sources.items.iter().enumerate() {
      let in_scope = match self.scope {
        Scope::All => true,
        Scope::Clipped => !file.clips.is_empty(),
        Scope::Unclipped => file.clips.is_empty(),
        Scope::Marked => self.selections.contains_key(&file.name),
      };
      if !in_scope || (!query.is_empty() && !file.name.to_lowercase().contains(query)) {
        continue;
      }
      let used = self.uses.contains_key(&file.name);
      counts.all += 1;
      if used {
        counts.used += 1;
      } else {
        counts.unused += 1;
      }
      if self.usage.matches(used) {
        self.visible.push(i);
        self.visible_clip_count += file.clips.len();
      }
    }
    self.counts = counts;
    self.order_rows(thumbnails);
  }
}

impl Review {
  pub(in crate::review) fn refresh_file_usage(&mut self, cx: &mut Context<Self>) {
    let changed = self
      .files
      .index_usage(&self.library.clips, &self.library_uses);
    self.files.sync_selected_uses();
    if changed {
      // A background edit may change the counts without changing membership
      // of the visible list. Keep a manually scrolled grid and skim in place.
      let query = self.file_search.read(cx).query().trim().to_lowercase();
      let old = std::mem::take(&mut self.files.visible);
      self.files.filter(&query, &self.thumbnails);
      if self.files.visible != old {
        self.files.rows_generation += 1;
        if self.files.active() {
          self.rebuild_file_index(cx);
          self.clear_skim(cx);
        }
      }
    }
  }

  pub(super) fn usage_count_button(
    &self,
    index: usize,
    uses: &Uses,
    entity: &Entity<Self>,
    current: impl Fn(&Self) -> bool + Copy + 'static,
  ) -> Stateful<Div> {
    let name = &self.files.sources.items[index].name;
    let enabled = !self.files.forms.contains_key(name);
    let tip = if enabled {
      format!("Show {} from {name} in the Inspector", uses.label())
    } else {
      "Finish this recording’s clip form to show its shots".to_owned()
    };
    let hover = entity.downgrade();
    let show = hover.clone();
    let badge = projects::usage_badge(uses.count())
      .id(("file-uses", index))
      .role(gpui::Role::Button)
      .aria_label(tip.clone())
      .tooltip(hint(tip))
      .occlude()
      .when_else(
        enabled,
        |d| {
          d.cursor_pointer()
            .hover(|d| d.bg(rgb(0x254c70)).text_color(rgb(TEXT)))
        },
        |d| d.cursor_default().opacity(0.45),
      )
      .on_mouse_move(move |_, _, cx| {
        cx.stop_propagation();
        let _ = hover.update(cx, |v, cx| {
          if current(v) && !v.skim.pinned() {
            v.clear_skim(cx);
          }
        });
      })
      .on_click(move |_, w, cx| {
        // The badge sits over a skimmable picture and a selectable file.
        cx.stop_propagation();
        let _ = show.update(cx, |v, cx| {
          if enabled && current(v) {
            let result = v.open_file_uses(index, cx);
            v.finish_navigation(result, w, cx);
          }
        });
      });
    #[cfg(feature = "visual-tests")]
    let badge = badge.when(self.offscreen && enabled, |button| {
      button.child(self.measure_file_button(control::FileButton::Usage, index))
    });
    badge
  }

  pub(super) fn file_usage_controls(&self, cx: &Context<Self>) -> Div {
    let counts = self.files.counts;
    let choices = [
      (Usage::Used, "Used", counts.used),
      (Usage::Unused, "Unused", counts.unused),
    ];
    let source = if self.project.is_some() {
      "Working timelines"
    } else {
      "Saved clip usage labels"
    };
    div()
      .flex()
      .flex_none()
      .items_center()
      .gap_1()
      .px_2()
      .py(px(5.))
      .border_b_1()
      .border_color(rgb(BASE))
      .child(Icon::MatchTimeline.glyph(projects::USED).size(px(16.)))
      .child(
        div()
          .text_size(px(11.))
          .text_color(rgb(MUTED))
          .mr_1()
          .child("Usage"),
      )
      .children(
        choices
          .into_iter()
          .enumerate()
          .map(|(i, (usage, title, count))| {
            let active = self.files.usage == usage;
            let label = if count > 999 {
              format!("{title}  999+")
            } else {
              format!("{title}  {count}")
            };
            let action = if active {
              "Clear usage filter"
            } else {
              "Filter recordings"
            };
            let tip = format!("{action}  ·  {source}  ·  {title}  ·  {count}");
            button(("file-usage", i), label, active)
              .role(gpui::Role::Button)
              .aria_label(tip.clone())
              .tooltip(hint(tip))
              .flex_1()
              .h(px(23.))
              .px(px(2.))
              .text_size(px(11.))
              .when(active, |d| {
                d.bg(rgb(0x273d55)).text_color(rgb(projects::USED))
              })
              .on_click(cx.listener(move |v, _, w, cx| {
                v.files.usage = if active { Usage::All } else { usage };
                v.filter_files(cx);
                v.focus_player(w, cx);
              }))
          }),
      )
  }
}
