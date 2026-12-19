//! One composited picture per shot, indexed by output time. The V1 clip
//! remains addressable even when the authored scene hides it completely.
use super::*;
use crate::scene::Source;
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(serde::Serialize)]
struct Layer<'a> {
  number: usize,
  track: &'a str,
  name: &'a str,
  placement_id: &'a str,
  label: String,
  animation_id: Option<&'a str>,
}

impl Review {
  pub(in crate::review) fn program_time(&self, row: usize) -> u64 {
    let range = self.tape.timing().dominant_range(row);
    range.start + (range.end - range.start) / 2
  }

  fn program_layers(&self, at: u64) -> impl Iterator<Item = Layer<'_>> {
    self.tape.recipe.scene.iter().flat_map(move |stage| {
      stage
        .tracks
        .iter()
        .enumerate()
        .filter_map(move |(index, t)| {
          let (p, _, _) = t.active_at(at)?;
          Some(Layer {
            number: index + 2,
            track: &t.id,
            name: &t.name,
            placement_id: &p.id,
            label: scene::source_label(&p.source),
            animation_id: match &p.source {
              Source::Animation { animation } => Some(&animation.id),
              _ => None,
            },
          })
        })
    })
  }

  pub(in crate::review) fn program_sample_info(&self, row: usize) -> Value {
    let at = self.program_time(row);
    let primary = self
      .tape
      .recipe
      .scene
      .as_ref()
      .is_none_or(|s| !s.primary.hidden && s.primary.pose_at(at).opacity > 0.);
    json!({
      "tape_ms":at,
      "source_ms":self.tape.timing().source_ms(row, at),
      "primary_active":primary,
      "layers":self.program_layers(at).collect::<Vec<_>>(),
    })
  }

  pub(super) fn program_matches(&self, row: usize, terms: &[&str]) -> bool {
    let key = self.visible[row];
    let at = self.program_time(row);
    let stamp = format_time(at);
    let title = self.shot_id(key).to_lowercase();
    let clip = &self.search_index[self.tape.placements.source(key)];
    let layers: Vec<_> = self
      .program_layers(at)
      .map(|p| {
        (
          p.number,
          format!(
            "{} {} {} {} {}",
            p.track,
            p.name,
            p.placement_id,
            p.label,
            p.animation_id.unwrap_or_default()
          )
          .to_lowercase(),
        )
      })
      .collect();
    terms.iter().all(|term| {
      if let Some(n) = term.strip_prefix('v').and_then(|s| s.parse::<usize>().ok()) {
        return n == 1 || layers.iter().any(|(track, _)| *track == n);
      }
      (term.contains([':', '.']) && stamp.contains(term))
        || layers::matches_term(&title, term)
        || layers::matches_term(clip, term)
        || layers
          .iter()
          .any(|(_, text)| layers::matches_term(text, term))
    })
  }

  pub(super) fn program_tab(
    &self,
    count: usize,
    searching: bool,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let active = self.studio.scope == Scope::Program;
    let total = self.visible.len();
    let number = if active && searching {
      format!("{count}/{total}")
    } else {
      total.to_string()
    };
    let tab = icon_button(
      "pool-program",
      Icon::RenderShot,
      active,
      format!("Browse Program  ·  {number} shots\nComposited edit before preview-only switches"),
    )
    .on_click(cx.listener(|v, _, w, cx| {
      v.clear_skim(cx);
      v.studio.set_pool_scope(Scope::Program);
      v.focus_player(w, cx);
      cx.notify();
    }));
    #[cfg(feature = "visual-tests")]
    let tab = tab.child(self.measure_monitor("pool-program"));
    tab
  }

  pub(super) fn program_pool_item(
    &self,
    row: usize,
    layout: PoolGrid,
    entity: &Entity<Self>,
  ) -> Option<Stateful<Div>> {
    let key = *self.visible.get(row)?;
    let index = self.tape.placements.source(key);
    let at = self.program_time(row);
    let source_ms = self.tape.timing().source_ms(row, at);
    let stamp = format_time(at);
    let title = self.shot_id(key).to_owned();
    let selected = self.current_row() == Some(row);
    let (picture, failure) = self.shot_poster(at, View::Program, entity);
    let clip = self.clip_at(key);
    let layers: Vec<_> = self.program_layers(at).collect();
    let subtitle = layers
      .iter()
      .find(|l| l.animation_id.is_some())
      .or_else(|| layers.last())
      .map_or_else(
        || {
          if clip.image_sha256.is_some() {
            clip.recording_name().to_owned()
          } else {
            clip.description.clone()
          }
        },
        |l| {
          l.label
            .strip_prefix("Animation · ")
            .unwrap_or(&l.label)
            .to_owned()
        },
      );
    let source_time = if clip.image_sha256.is_some() {
      "Still".to_owned()
    } else {
      format_time(source_ms)
    };
    let mut tip = format!(
      "Program  ·  {title}  ·  {stamp}\nV1  ·  {}  ·  {}",
      clip.recording_name(),
      source_time
    );
    for l in &layers {
      let label: String = l.label.chars().take(54).collect();
      tip.push_str(&format!(
        "\nV{}  ·  {}  ·  {label}",
        l.number, l.placement_id
      ));
    }
    if let Some(error) = &failure {
      tip.push_str(&format!("\nPreview unavailable  ·  {error}"));
    }
    if !self.layer_filter().is_empty() {
      tip.push_str("\nPreview switches only affect the viewer");
    }
    tip.push_str("\nClick to seek  ·  Option-click to load V1 in Source");
    let thumbnail = layout.thumbnail(picture, Some(&stamp), selected);
    #[cfg(feature = "visual-tests")]
    let thumbnail = thumbnail.child(self.measure_pool_thumbnail(row));
    let name = div()
      .w_full()
      .min_w(px(0.))
      .truncate()
      .text_ellipsis_middle()
      .text_color(rgb(if selected { ACCENT } else { TEXT }))
      .child(title);
    let item = div()
      .id(("program-shot", row))
      .role(gpui::Role::Button)
      .aria_label(tip.clone())
      .tooltip(hint(tip))
      .flex_none()
      .flex()
      .overflow_hidden()
      .items_center()
      .cursor_pointer()
      .text_size(px(11.))
      .h(px(layout.row_height()))
      .bg(rgb(if selected && !layout.is_grid {
        SELECTED
      } else {
        PANEL
      }))
      .hover(|s| s.bg(rgb(RAISED)));
    let item = if layout.is_grid {
      item
        .w(px(layout.tile_width()))
        .pt(px(4.))
        .gap(px(2.))
        .flex_col()
        .child(thumbnail)
        .child(name.w(px(layout.picture_width())))
    } else {
      item
        .w_full()
        .px_2()
        .gap_2()
        .border_l_2()
        .border_color(rgb(if selected { ACCENT } else { PANEL }))
        .child(thumbnail)
        .child(
          div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .child(name)
            .child(div().w_full().truncate().child(if failure.is_some() {
              "Preview unavailable".to_owned()
            } else {
              subtitle
            }))
            .child(div().text_size(px(10.)).text_color(rgb(MUTED)).child(stamp)),
        )
    };
    let token = self.tape.picture_token().clone();
    let weak = entity.downgrade();
    Some(item.on_click(move |event, w, cx| {
      let _ = weak.update(cx, |v, cx| {
        if !Arc::ptr_eq(v.tape.picture_token(), &token) || v.studio.scope != Scope::Program {
          return;
        }
        let result = v.require_sequence_seek().and_then(|()| {
          if event.modifiers().alt {
            return v.load_source_viewer(PoolItem::Clip(index), Some(source_ms), w, cx);
          }
          v.select_timeline(cx);
          v.prepare_monitor_view(View::Program);
          v.seek_tape(at, 0., cx);
          Ok(())
        });
        v.finish_navigation(result, w, cx);
      });
    }))
  }
}
