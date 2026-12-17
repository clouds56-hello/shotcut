//! V1 shots and overlapping picture inputs use separate row identities.
//! A layer row addresses a placement, including another use of the same clip.
use super::*;
use crate::scene::{Placement, Source, Stage, Track};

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

  pub(super) fn layer_pool_rows(&self, query: &str) -> PoolRows {
    Self::layer_rows(self.tape.recipe.scene.as_deref(), query)
  }

  pub(in crate::review) fn layer_rows(stage: Option<&Stage>, query: &str) -> PoolRows {
    let terms = query.split_whitespace().collect::<Vec<_>>();
    let mut rows = vec![];
    let mut count = 0;
    if let Some(stage) = stage {
      for (row, (number, t, p)) in Self::layer_entries(stage).enumerate() {
        count += 1;
        if !terms.is_empty() {
          let kind = scene::source_label(&p.source);
          let hidden = if t.hidden || p.surface.hidden {
            "hidden"
          } else {
            ""
          };
          let extra = match &p.source {
            Source::Animation { animation } => animation.id.as_str(),
            Source::Text { .. } => "text",
            Source::Frames { .. } => "frames",
            Source::Sequence { .. } => "sequence",
            _ => "",
          };
          let haystack = format!(
            "v{number} {} {} {} {kind} {extra} {hidden} {} {}",
            t.id,
            t.name,
            p.id,
            format_time(p.start_ms),
            format_time(p.end_ms)
          )
          .to_lowercase();
          if !terms.iter().all(|term| haystack.contains(term)) {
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
    let hidden = t.hidden || p.surface.hidden;
    let active = p.local(self.scene_time()).is_some();
    let selected = self.scene_target() == Some(id.as_str());
    let end = p.end_ms.min(self.tape.duration());
    let reachable = p.start_ms < end;
    let label = scene::source_label(&p.source);
    let color = if hidden || !reachable {
      MUTED
    } else {
      scene::layer_color(p)
    };
    let name = if t.name.is_empty() { &t.id } else { &t.name };
    let status = if !reachable {
      "Past end"
    } else if hidden {
      "Hidden"
    } else if active {
      "Now"
    } else {
      ""
    };
    let range = format!("{} – {}", format_time(p.start_ms), format_time(p.end_ms));
    let tip = format!("V{number} · {name} · {id}\n{label}\n{range}  {status}");
    let frame = if reachable {
      let at = p.start_ms + (end - p.start_ms) / 2;
      let key = self
        .tape
        .layers
        .posters
        .borrow_mut()
        .entry(id.clone())
        .or_insert_with(|| control::fingerprint(&(&p.source, &p.time, p.start_ms)))
        .clone();
      self.thumbnails.layer_poster(
        &key,
        at,
        layout.picture_width(),
        || self.isolated_track(self.render_plan(None, false).ok()?, &t.id),
        window,
        cx,
      )
    } else {
      None
    };
    let poster = div()
      .when_some(frame, |d, f| d.child(fitted_frame(f)))
      .child(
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
      .when(hidden, |d| d.opacity(0.55));
    let tag = if status.is_empty() {
      format_time(p.start_ms)
    } else {
      status.to_string()
    };
    let picture = layout.thumbnail(poster, Some(&tag), selected);
    let title = div()
      .min_w(px(0.))
      .w_full()
      .truncate()
      .text_color(rgb(if selected { ACCENT } else { color }))
      .child(if layout.is_grid {
        match &p.source {
          Source::Animation { animation } => animation.label.clone(),
          Source::Clip { clip_id } => clip_id.clone(),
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
    item = if layout.is_grid {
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
            .child(div().truncate().child(format!("{name}  {status}")))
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
    let weak = entity.downgrade();
    Some(item.when(reachable, |d| {
      d.role(gpui::Role::Button)
        .cursor_pointer()
        .hover(|d| d.bg(rgb(RAISED)))
        .on_click(move |_, w, cx| {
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
            let seek = p.local(v.scene_time()).is_none().then_some(p.start_ms);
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
