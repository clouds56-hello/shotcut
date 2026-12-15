//! Search the individual time point rather than the parent clip's aggregate
//! search text. A hit on one action must not select its siblings.
use super::*;

impl Review {
  pub(super) fn marker_rows(&self, tape: &tape::SourceTape, query: &str) -> PoolRows {
    let markers = tape.clip_markers();
    let hits = (!query.is_empty()).then(|| {
      let terms: Vec<_> = query.split_whitespace().collect();
      let indices = markers.iter().enumerate().filter_map(|(index, m)| {
        let key = tape.shot_key(m.row);
        let clip = &self.library.clips[tape.placements.source(key)];
        let fields = [
          tape.shot_name(&self.library.clips, key),
          &clip.segment_id,
          &clip.source_file,
          &clip.time_points[m.point].description,
        ]
        .map(str::to_lowercase);
        terms
          .iter()
          .all(|term| fields.iter().any(|s| s.contains(term)))
          .then_some(index)
      });
      Rc::new(indices.collect())
    });
    PoolRows {
      count: markers.len(),
      source_order: false,
      hits,
    }
  }

  pub(in crate::review) fn step_index_marker(
    &mut self,
    forward: bool,
    window: &Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_sequence_seek()?;
    let filter = self.studio.pool_mode == PoolMode::Index
      && self.studio.index_filter == IndexFilter::Markers
      && self.panel_layout(window.viewport_size().width).media_pool > 0;
    let rows = self.index_rows(&self.tape, IndexFilter::Markers, filter, cx);
    let index = self
      .neighbor_marker(&rows, forward)
      .ok_or("No matching clip marker in that direction.")?;
    self.seek_index_marker(index, false, cx)
  }

  fn neighbor_marker(&self, rows: &PoolRows, forward: bool) -> Option<usize> {
    let markers = self.tape.clip_markers();
    let time = self.tape_position();
    // A freeze keeps the source clock stationary. Navigate according to
    // output time, including same-time points in their original order.
    let exact = self
      .current_index_marker()
      .filter(|&i| markers[i].tape_ms == time);
    let split = if let Some(index) = exact {
      index + usize::from(forward)
    } else {
      markers.partition_point(|m| m.tape_ms < time)
    };
    let split = rows
      .hits
      .as_ref()
      .map_or(split, |hits| hits.partition_point(|&i| i < split));
    rows.get(if forward {
      split
    } else {
      split.checked_sub(1)?
    })
  }

  pub(super) fn marker_navigation(&self, rows: &PoolRows, cx: &Context<Self>) -> Div {
    let step = |id: &'static str, icon, tip: &'static str, forward| {
      let enabled =
        self.neighbor_marker(rows, forward).is_some() && self.require_sequence_seek().is_ok();
      let button = icon_button(id, icon, false, tip).size(px(21.)).when_else(
        enabled,
        |b| b.on_click(cx.listener(move |v, _, w, cx| v.jump_marker(forward, w, cx))),
        |b| b.opacity(0.35).cursor_default(),
      );
      #[cfg(feature = "visual-tests")]
      let button = button.child(self.measure_monitor(id));
      button
    };
    div()
      .flex()
      .items_center()
      .child(div().flex_1().min_w(px(0.)).truncate().child("Marker"))
      .child(step(
        "index-marker-back",
        Icon::MarkerBack,
        "Previous matching marker    ⇧↑",
        false,
      ))
      .child(step(
        "index-marker-next",
        Icon::MarkerNext,
        "Next matching marker    ⇧↓",
        true,
      ))
  }

  pub(super) fn marker_item(
    &self,
    index: usize,
    columns: Columns,
    active: bool,
    entity: &Entity<Self>,
  ) -> Option<Stateful<Div>> {
    let marker = *self.tape.clip_markers().get(index)?;
    let key = self.tape.shot_key(marker.row);
    let clip = self.clip_at(key);
    let name = self.shot_id(key);
    let point = clip.time_points.get(marker.point)?;
    let start = playhead::format(marker.tape_ms);
    let source = format_time(marker.source_ms);
    let end = marker.tape_end_ms.map(playhead::format);
    let source_end = marker.source_end_ms.map(format_time);
    let duration = marker
      .tape_end_ms
      .map(|ms| format_time(ms - marker.tape_ms));
    let span = |from: &str, to: &Option<String>| {
      to.as_ref()
        .map_or_else(|| from.to_owned(), |to| format!("{from} – {to}"))
    };
    let tip = format!(
      "{}\n{name}   ·   {}\nRecord   {}\nSource   {}",
      point.description,
      clip.source_file,
      span(&start, &end),
      span(&source, &source_end)
    );
    let color = if active { ACCENT } else { TEXT };
    let title = div()
      .flex()
      .items_center()
      .gap_1()
      .child(
        Icon::Marker
          .glyph(if active { ACCENT } else { SPEED })
          .size(px(13.))
          .flex_none(),
      )
      .child(
        div()
          .min_w(px(0.))
          .truncate()
          .text_color(rgb(color))
          .child(name.to_owned()),
      );
    let weak = entity.downgrade();
    let value = |s: Option<String>| s.unwrap_or_else(|| "—".into());
    let item = index_button(("index-marker", index), active, tip)
      .h(px(44.))
      .child(columns.cells(
        format!("{:02}", index + 1),
        title,
        [
          start,
          value(end),
          value(duration),
          source,
          value(source_end),
        ],
      ))
      .child(
        div()
          .px_2()
          .w_full()
          .truncate()
          .text_color(rgb(if active { TEXT } else { MUTED }))
          .child(point.description.clone()),
      )
      .on_click(move |_, w, cx| {
        let _ = weak.update(cx, |v, cx| {
          if v.tape.clip_markers().get(index) == Some(&marker)
            && v.tape.shot_key(marker.row) == key
            && v.seek_index_marker(index, false, cx).is_ok()
          {
            v.focus_player(w, cx);
          }
        });
      });
    #[cfg(feature = "visual-tests")]
    let item = item.when(index == 0, |item| {
      item.child(self.measure_monitor("first-index-marker"))
    });
    Some(item)
  }
}
