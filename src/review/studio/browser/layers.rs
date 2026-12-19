//! V1 shots and overlapping picture inputs use separate row identities.
//! A layer row addresses a placement, including another use of the same clip.
use super::*;
use crate::scene::{LayerAsset, Placement, Source, Stage, Track};

// Share the clip search index with Clips and V1. Rebuild this map only
// on a reload or an import, never per placement on a playback tick.
#[derive(Default)]
pub(in crate::review::studio) struct LayerSources {
  generation: u64,
  count: usize,
  rows: std::collections::HashMap<String, usize>,
}

// In scripts that do not require spaces between words, a trailing number
// often names a caption. Preserve IDs, timecodes and alphanumeric filenames.
pub(super) fn search_terms(query: &str) -> impl Iterator<Item = &str> {
  query
    .split_whitespace()
    .flat_map(|term| {
      let label = term.trim_end_matches(|c: char| c.is_ascii_digit());
      let split =
        label.len() < term.len() && label.ends_with(|c: char| !c.is_ascii() && c.is_alphabetic());
      if split {
        [Some(label), Some(&term[label.len()..])]
      } else {
        [Some(term), None]
      }
    })
    .flatten()
}

pub(super) fn matches_term(text: &str, term: &str) -> bool {
  // A bare number finds a whole number in an ID or caption. Do not
  // mistake it for the fractional part of an unrelated timecode.
  if term.bytes().all(|b| b.is_ascii_digit()) {
    return text
      .split(|c: char| !c.is_ascii_digit())
      .any(|s| s == term || (!term.starts_with('0') && s.trim_start_matches('0') == term));
  }
  text.contains(term)
    || (!term.is_ascii()
      && term.bytes().any(|b| b.is_ascii_digit())
      && text.split_whitespace().collect::<String>().contains(term))
}

pub(super) fn search_text(t: &Track, p: &Placement) -> String {
  let kind = scene::source_label(&p.source);
  let hidden = if t.hidden || p.surface.hidden {
    "hidden"
  } else {
    ""
  };
  let extra = match &p.source {
    Source::Animation { animation } => animation.id.as_str(),
    Source::Text { .. } => "text",
    Source::Frames { files, .. } if files.len() == 1 => "image frames rgba",
    Source::Frames { .. } => "frames",
    Source::Sequence { .. } => "sequence",
    _ => "",
  };
  format!("{} {} {} {kind} {extra} {hidden}", t.id, t.name, p.id).to_lowercase()
}

impl Review {
  pub(in crate::review) fn layer_entries(
    stage: &Stage,
  ) -> impl Iterator<Item = (usize, &Track, &Placement)> {
    stage
      .tracks
      .iter()
      .enumerate()
      .flat_map(|(i, t)| t.placements.iter().map(move |p| (i + 2, t, p)))
  }

  pub(in crate::review) fn layer_clip_row(&self, source: &Source) -> Option<usize> {
    let Source::Clip { clip_id } = source else {
      return None;
    };
    let mut index = self.studio.layer_sources.borrow_mut();
    let clips = &self.library.clips;
    if index.generation != self.load_generation || index.count != clips.len() {
      index.generation = self.load_generation;
      index.count = clips.len();
      index.rows = clips
        .iter()
        .enumerate()
        .map(|(i, c)| (c.segment_id.clone(), i))
        .collect();
    }
    index.rows.get(clip_id).copied()
  }

  pub(super) fn layer_pool_rows(&self, query: &str) -> PoolRows {
    let stage = self.tape.recipe.scene.as_deref();
    let asset = if let Some(id) = self.browsed_input() {
      let Some(a) = stage.and_then(|s| s.placed_asset(id).ok()) else {
        // A revision may not contain the placement. Never broaden this
        // lookup to the entire layer list when its anchor disappears.
        return self.layer_rows(None, None, None, query);
      };
      Some(a)
    } else {
      None
    };
    self.layer_rows(stage, self.browsed_track(), asset, query)
  }

  pub(in crate::review) fn layer_rows(
    &self,
    stage: Option<&Stage>,
    track: Option<&str>,
    asset: Option<LayerAsset<'_>>,
    query: &str,
  ) -> PoolRows {
    let mut numbers = vec![];
    let mut terms = vec![];
    for term in search_terms(query) {
      if let Some(digits) = term.strip_prefix('v')
        && digits.bytes().all(|b| b.is_ascii_digit())
        && let Ok(n) = digits.parse::<usize>()
      {
        numbers.push(n);
      } else {
        terms.push(term);
      }
    }
    let search_time = terms.iter().any(|term| term.contains([':', '.']));
    let mut rows = vec![];
    let mut count = 0;
    if let Some(stage) = stage {
      for (row, (number, t, p)) in Self::layer_entries(stage).enumerate() {
        count += 1;
        if track.is_some_and(|id| id != t.id)
          || asset.is_some_and(|a| p.source.asset() != Some(a))
          || numbers.iter().any(|n| *n != number)
        {
          continue;
        }
        if !terms.is_empty() {
          let haystack = search_text(t, p);
          let times =
            search_time.then(|| format!("{} {}", format_time(p.start_ms), format_time(p.end_ms)));
          let clip = self
            .layer_clip_row(&p.source)
            .and_then(|row| self.search_index.get(row));
          if !terms.iter().all(|term| {
            matches_term(&haystack, term)
              || clip.is_some_and(|c| matches_term(c, term))
              || self
                .credited_label(p)
                .is_some_and(|s| matches_term(&s.to_lowercase(), term))
              || (term.contains([':', '.']) && times.as_ref().is_some_and(|t| t.contains(term)))
          }) {
            continue;
          }
        }
        rows.push((p.start_ms, number, row));
      }
    }
    rows.sort_unstable();
    PoolRows {
      count,
      source_order: true,
      hits: Some(Rc::new(rows.into_iter().map(|(_, _, row)| row).collect())),
    }
  }

  pub(super) fn layer_pool_item(
    &self,
    row: usize,
    layout: PoolGrid,
    window: &Window,
    cx: &App,
    entity: &Entity<Self>,
  ) -> Option<Stateful<Div>> {
    let stage = self.tape.recipe.scene.as_deref()?;
    let (number, t, p) = Self::layer_entries(stage).nth(row)?;
    let id = p.id.clone();
    let hidden = self.layer_filter().hidden(t, p);
    let temporary = hidden != (t.hidden || p.surface.hidden);
    let active = p.local(self.scene_time()).is_some();
    let selected = self.scene_target() == Some(id.as_str());
    let end = p.end_ms.min(self.tape.duration());
    let reachable = p.start_ms < end;
    let label = self.layer_title(t, p).to_owned();
    let color = if hidden || !reachable {
      MUTED
    } else {
      scene::layer_color(p)
    };
    let name = if t.name.is_empty() { &t.id } else { &t.name };
    let status = if !reachable {
      "Past end"
    } else if temporary {
      if hidden { "Preview off" } else { "Preview on" }
    } else if hidden {
      "Hidden"
    } else if active {
      "Now"
    } else {
      ""
    };
    let range = format!("{} – {}", format_time(p.start_ms), format_time(p.end_ms));
    let description = self
      .layer_clip_row(&p.source)
      .map(|i| self.library.clips[i].description.trim())
      .filter(|s| !s.is_empty());
    let mut tip = format!(
      "V{number} · {name}\n{}\n{range}  {status}",
      self.layer_tip(p)
    );
    let browsing = self.browsed_track().is_some();
    let uses = self.browsed_input().is_some();
    let wide_width = f32::from(layout.width.saturating_sub(18));
    let key = self.layer_poster_key(p);
    let sample = if reachable {
      let at = p.start_ms + (end - p.start_ms) / 2;
      self.thumbnails.layer_poster(
        &key,
        at,
        if layout.is_grid {
          layout.picture_width()
        } else {
          wide_width
        },
        || self.layer_input(p),
        window,
        cx,
      )
    } else {
      None
    };
    let (poster_time, frame) = sample.unzip();
    if let Some(ms) = poster_time {
      tip.push_str(&format!(
        "\nOption-click to go to the poster at {}",
        format_time(ms)
      ));
    }
    let wide = !layout.is_grid
      && frame.as_ref().is_some_and(|image| {
        let size = image.size(0);
        size.width.0 > size.height.0 * 2
      });
    let poster = div()
      .when_some(frame, |d, f| d.child(fitted_frame(f)))
      .when(!wide, |d| {
        d.child(
          div()
            .absolute()
            .top_0()
            .left_0()
            .bg(gpui::rgba(0x101318dd))
            .px_1()
            .text_size(px(10.))
            .text_color(rgb(color))
            .child(format!("V{number}")),
        )
      })
      .when(hidden, |d| d.opacity(0.55));
    let tag = if status.is_empty() {
      format_time(p.start_ms)
    } else {
      status.to_string()
    };
    let picture = if wide {
      poster.relative().flex_none().w(px(wide_width)).h(px(40.))
    } else {
      layout.thumbnail(poster, Some(&tag), selected)
    };
    let title = div()
      .min_w(px(0.))
      .w_full()
      .truncate()
      .text_color(rgb(if selected { ACCENT } else { color }))
      .child(if uses {
        id.clone()
      } else if (browsing || wide)
        && let Some(text) = description
      {
        text.to_owned()
      } else if layout.is_grid {
        match &p.source {
          Source::Animation { animation } => animation.label.clone(),
          Source::Clip { .. } => label,
          Source::Text { text, .. } => text.clone(),
          Source::Sequence { snapshot } => format!("r{} · {name}", snapshot.revision),
          _ => name.clone(),
        }
      } else {
        label
      });
    let mut item = div()
      .id(("layer-input", row))
      .flex()
      .flex_none()
      .items_center()
      .overflow_hidden()
      .h(px(layout.row_height()))
      .text_size(px(11.))
      .bg(rgb(if selected { SELECTED } else { PANEL }))
      .tooltip(hint(tip.clone()))
      .aria_label(tip);
    item = if wide {
      let time = if browsing {
        format_time(p.start_ms)
      } else {
        format!("V{number}  {}", format_time(p.start_ms))
      };
      item
        .w_full()
        .flex_col()
        .justify_center()
        .px_2()
        .border_l_2()
        .border_color(rgb(if selected {
          ACCENT
        } else if active {
          color
        } else {
          PANEL
        }))
        .child(picture)
        .child(
          div()
            .flex()
            .items_center()
            .w_full()
            .gap_1()
            .child(div().flex_1().min_w(px(0.)).child(title))
            .when(!status.is_empty(), |d| {
              d.child(div().text_color(rgb(color)).child(status))
            })
            .child(div().text_size(px(10.)).text_color(rgb(MUTED)).child(time)),
        )
    } else if layout.is_grid {
      item
        .flex_col()
        .w(px(layout.tile_width()))
        .pt(px(4.))
        .gap(px(2.))
        .child(picture)
        .child(div().w(px(layout.picture_width())).child(title))
    } else {
      item
        .w_full()
        .px_2()
        .gap_2()
        .border_l_2()
        .border_color(rgb(if selected { ACCENT } else { PANEL }))
        .child(picture)
        .child(
          div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .child(title)
            .child(div().truncate().child(if browsing {
              format!("{status}  {id}").trim_start().to_owned()
            } else {
              format!("{name}  {status}")
            }))
            .child(
              div()
                .truncate()
                .text_size(px(10.))
                .text_color(rgb(MUTED))
                .child(range),
            ),
        )
    };
    #[cfg(feature = "visual-tests")]
    if row == 0 {
      item = item
        .relative()
        .child(self.measure_monitor("pool-first-layer"))
    }
    #[cfg(feature = "visual-tests")]
    if (browsing || uses) && active {
      item = item
        .relative()
        .child(self.measure_monitor("pool-current-layer"));
    }
    #[cfg(feature = "visual-tests")]
    if uses && !selected {
      item = item
        .relative()
        .child(self.measure_monitor("pool-other-use"));
    }
    let weak = entity.downgrade();
    Some(item.when(reachable, |d| {
      d.role(gpui::Role::Button)
        .cursor_pointer()
        .hover(|d| d.bg(rgb(RAISED)))
        .on_click(move |event, w, cx| {
          let _ = weak.update(cx, |v, cx| {
            if v.preview.is_none() || v.tape.dragging() || v.scrub.is_some() || v.notes.composing()
            {
              return;
            }
            let Some(p) = v
              .tape
              .recipe
              .scene
              .as_deref()
              .and_then(|s| s.entries().find(|p| p.id == id))
            else {
              return;
            };
            if p.start_ms >= v.tape.duration() {
              return;
            }
            let seek = if event.modifiers().alt {
              let Some(ms) = poster_time else { return };
              if p.local(ms).is_none() || ms >= v.tape.duration() || v.layer_poster_key(p) != key {
                return;
              }
              Some(ms)
            } else {
              p.local(v.scene_time()).is_none().then_some(p.start_ms)
            };
            v.select_timeline(cx);
            if let Some(ms) = seek {
              v.seek_tape(ms, 0., cx)
            }
            v.select_layer(id.clone(), w, cx);
          });
        })
    }))
  }
}
