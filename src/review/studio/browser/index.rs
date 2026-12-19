//! Event numbers are positions in the unfiltered cut. Search only changes
//! which positions appear in the list, including for the agent's pool view.
use super::*;
mod markers;
mod reuse;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum IndexFilter {
  #[default]
  All,
  Transitions,
  Markers,
  Reused,
}

impl Review {
  pub(in crate::review) fn index_rows(
    &self,
    tape: &tape::SourceTape,
    filter: IndexFilter,
    pool: bool,
    cx: &App,
  ) -> PoolRows {
    let events = tape.events();
    let transitions = filter == IndexFilter::Transitions;
    let query = if pool {
      self.pool_search.read(cx).query().trim().to_lowercase()
    } else {
      String::new()
    };
    if filter == IndexFilter::Markers {
      return self.marker_rows(tape, &query);
    }
    if filter == IndexFilter::Reused {
      let reuse = tape.reuses(&self.library.clips);
      return PoolRows::search(reuse.items.len(), &query, |i| {
        let key = tape.shot_key(reuse.items[i].row);
        let clip = &self.library.clips[tape.placements.source(key)];
        [
          tape.shot_name(&self.library.clips, key),
          &clip.segment_id,
          &clip.source_file,
          clip.recording_name(),
        ]
      });
    }
    let hits = (transitions || !query.is_empty()).then(|| {
      let terms: Vec<_> = query.split_whitespace().collect();
      Rc::new(
        events
          .iter()
          .enumerate()
          .filter_map(|(i, event)| {
            if transitions && event.transition.is_none() {
              return None;
            }
            if terms.is_empty() {
              return Some(i);
            }
            let metadata = |row| {
              let key = tape.shot_key(row);
              (
                tape.shot_name(&self.library.clips, key).to_lowercase(),
                &self.search_index[tape.placements.source(key)],
              )
            };
            let (name, source) = metadata(event.row);
            let other = event.transition.map(|kind| {
              let (to, input) = metadata(event.row + 1);
              (format!("{kind:?} {to}").to_lowercase(), input)
            });
            terms
              .iter()
              .all(|term| {
                name.contains(term)
                  || source.contains(term)
                  || other
                    .as_ref()
                    .is_some_and(|(to, input)| to.contains(term) || input.contains(term))
              })
              .then_some(i)
          })
          .collect(),
      )
    });
    PoolRows {
      count: events.len(),
      source_order: false,
      hits,
    }
  }
}

fn index_button(id: (&'static str, usize), active: bool, tip: String) -> Stateful<Div> {
  div()
    .id(id)
    .w_full()
    .role(gpui::Role::Button)
    .aria_label(tip.clone())
    .flex()
    .flex_col()
    .justify_center()
    .cursor_pointer()
    .text_size(px(11.))
    .border_b_1()
    .border_color(rgb(BASE))
    .bg(rgb(if active { SELECTED } else { PANEL }))
    .text_color(rgb(if active { ACCENT } else { MUTED }))
    .hover(move |s| s.bg(rgb(if active { 0x2d5053 } else { RAISED })))
    .tooltip(hint(tip))
}

#[derive(Clone, Copy)]
struct Columns(u16);

impl Columns {
  fn count(self) -> usize {
    match self.0 {
      ..=268 => 1,
      269..=349 => 2,
      350..=509 => 3,
      _ => 5,
    }
  }

  fn cells(self, number: String, title: Div, times: impl IntoIterator<Item = String>) -> Div {
    div()
      .flex()
      .items_center()
      .w_full()
      .px_1()
      .child(
        div()
          .w(px(31.))
          .flex_none()
          .text_size(px(10.))
          .child(number),
      )
      .child(title.flex_1().min_w(px(0.)))
      .children(
        times
          .into_iter()
          .take(self.count())
          .map(|time| timecode(time).w(px(75.)).text_right().text_size(px(10.))),
      )
  }

  fn header(self, label: Div) -> Div {
    let labels = [
      "Record In",
      "Record Out",
      "Duration",
      "Source In",
      "Source Out",
    ];
    self
      .cells("#".into(), label, labels.map(str::to_owned))
      .h(px(24.))
      .flex_none()
      .bg(rgb(BASE))
      .text_size(px(10.))
      .text_color(rgb(MUTED))
  }
}

impl Review {
  pub(super) fn index_panel(&self, width: u16, cx: &Context<Self>) -> Div {
    let filter = self.studio.index_filter;
    let rows = self.index_rows(&self.tape, filter, true, cx);
    let total = self.tape.events().len();
    let overlaps = total - self.tape.keys().len();
    let count = rows.len();
    let markers = filter == IndexFilter::Markers;
    let reused = filter == IndexFilter::Reused;
    let reuse_count = self.reuses().items.len();
    let tab = |id: &'static str, label: &str, value: IndexFilter, full| {
      let matched = if value == filter { count } else { full };
      let tip = format!("{label}    {matched} of {full}");
      let (icon, color) = match value {
        IndexFilter::All => (Icon::EditIndex, TEXT),
        IndexFilter::Transitions => (Icon::Transition, TRANSITION),
        IndexFilter::Markers => (Icon::Marker, SPEED),
        IndexFilter::Reused => (Icon::Reuse, 0xffac45),
      };
      let compact = width < 304 || (width < 394 && value != filter);
      let caption = if compact {
        String::new()
      } else {
        format!("{label}  {matched}")
      };
      let button = tab_button(id, caption, value == filter)
        .h(px(29.))
        .text_size(px(11.))
        .px_1()
        .role(gpui::Role::Button)
        .aria_label(tip.clone())
        .tooltip(hint(tip))
        .when_else(
          compact,
          |t| {
            t.gap_1()
              .when_else(width < 304, |t| t.flex_1(), |t| t.w(px(54.)).flex_none())
              .child(icon.glyph(color).size(px(14.)).flex_none())
              .child(div().truncate().min_w(px(0.)).child(matched.to_string()))
          },
          |t| t.flex_1(),
        );
      #[cfg(feature = "visual-tests")]
      let button = button.child(self.measure_monitor(id));
      button.on_click(cx.listener(move |v, _, w, cx| {
        v.studio.index_filter = value;
        v.focus_player(w, cx);
        cx.notify();
      }))
    };
    let tabs = div()
      .flex()
      .items_center()
      .flex_none()
      .px_1()
      .child(tab("index-all", "Edits", IndexFilter::All, total))
      .child(tab(
        "index-transitions",
        "Transitions",
        IndexFilter::Transitions,
        overlaps,
      ))
      .child(tab(
        "index-markers",
        "Markers",
        IndexFilter::Markers,
        self.tape.clip_markers().len(),
      ))
      .child(tab(
        "index-reused",
        "Reused",
        IndexFilter::Reused,
        reuse_count,
      ));
    let panel = self.pool_panel(width, tabs, cx);
    let current = if reused {
      self.current_reuse()
    } else if markers {
      self.current_index_marker()
    } else {
      self.tape.event_at(self.tape_position())
    };
    let selected = current.and_then(|i| rows.position(i));
    let focus = (filter, selected);
    let scroll = &self.studio.index_scroll;
    let previous = self.studio.index_focus.replace(Some(focus));
    if count != 0 && previous != Some(focus) {
      // Leaving a marker or dissolve is not a reason to lose the user's
      // scroll position. Reset only on a fresh filter or search.
      if let Some(line) = selected {
        scroll.scroll_to_item_strict(line, ScrollStrategy::Center);
      } else if previous.is_none_or(|(last, _)| last != filter) {
        scroll.scroll_to_item_strict(0, ScrollStrategy::Top);
      }
    }
    if count == 0 {
      return panel.child(div().px_3().py_2().text_color(rgb(MUTED)).child(
        if reused && reuse_count == 0 {
          "No repeated source ranges in this cut."
        } else if reused {
          "No matching reused footage"
        } else if markers && self.tape.clip_markers().is_empty() {
          "No clip markers in the retained footage."
        } else if markers {
          "No matching markers"
        } else if filter == IndexFilter::Transitions && overlaps == 0 {
          "This cut has no transitions."
        } else {
          "No matching events"
        },
      ));
    }
    let columns = Columns(width);
    let label = if reused {
      self.reuse_navigation(cx)
    } else if markers {
      self.marker_navigation(&rows, cx)
    } else {
      div().child("Event")
    };
    let entity = cx.entity();
    let list = uniform_list("edit-index", count, move |range, _, cx| {
      let view = entity.read(cx);
      range
        .filter_map(|line| {
          let index = rows.get(line)?;
          if reused {
            view.reuse_item(index, columns, Some(index) == current, &entity)
          } else if markers {
            view.marker_item(index, columns, Some(index) == current, &entity)
          } else {
            view.index_item(index, columns, Some(index) == current, &entity)
          }
        })
        .collect()
    })
    .track_scroll(scroll)
    .flex_1()
    .min_h(px(0.));
    panel.child(columns.header(label)).child(list)
  }

  fn index_item(
    &self,
    index: usize,
    columns: Columns,
    active: bool,
    entity: &Entity<Self>,
  ) -> Option<Stateful<Div>> {
    let event = *self.tape.events().get(index)?;
    let timing = self.tape.timing();
    let record = event.record(timing);
    let key = self.tape.shot_key(event.row);
    let name = self.shot_id(key);
    let duration_ms = record.end - record.start;
    let duration = format!("{}.{:03} s", duration_ms / 1000, duration_ms % 1000);
    let (title, detail, source_in, source_out, tip) = if let Some(kind) = event.transition {
      let next = self.shot_id(self.tape.shot_key(event.row + 1));
      let pair = format!("{name} → {next}");
      (
        format!("{kind:?}"),
        pair.clone(),
        "—".into(),
        "—".into(),
        format!("{kind:?}   ·   {pair}"),
      )
    } else {
      let clip = self.clip_at(key);
      let source = self.tape.shot_range(event.row)?;
      let (start, end) = (format_time(source.start), format_time(source.end));
      let tip = format!(
        "{name}   ·   {}\nSource   {start} – {end}",
        clip.recording_tip()
      );
      (
        name.to_owned(),
        clip.recording_name().to_owned(),
        start,
        end,
        tip,
      )
    };
    let start = playhead::format(record.start);
    let end = playhead::format(record.end);
    let tip = format!(
      "{tip}\nRecord   {start} – {end}\nDuration   {duration}   ·   Go to {}",
      playhead::format(event.seek_ms(timing))
    );
    let color = match (active, event.transition) {
      (true, _) => ACCENT,
      (false, Some(_)) => TRANSITION,
      _ => TEXT,
    };
    let label = div()
      .flex()
      .gap_1()
      .items_center()
      .when(event.transition.is_some(), |d| {
        d.child(Icon::Transition.glyph(TRANSITION).size(px(13.)))
      })
      .when(
        event.transition.is_none() && timing.retimed(event.row),
        |d| d.child(Icon::Curves.glyph(ACCENT).size(px(12.))),
      )
      .child(
        div()
          .min_w(px(0.))
          .truncate()
          .text_color(rgb(color))
          .child(title),
      );
    let weak = entity.downgrade();
    let item = index_button(("index-event", index), active, tip)
      .h(px(40.))
      .child(columns.cells(
        format!("{:02}", index + 1),
        label,
        [start, end, duration.clone(), source_in, source_out],
      ))
      .child(
        div()
          .flex()
          .items_center()
          .px_1()
          .text_size(px(10.))
          .text_color(rgb(MUTED))
          .child(div().w(px(31.)).flex_none())
          .child(if event.transition.is_some() {
            div().truncate().min_w(px(0.)).flex_1().child(detail)
          } else {
            source_label(&detail).flex_1()
          })
          .when(columns.count() < 3, |d| {
            d.child(timecode(duration).ml_1().text_size(px(10.)))
          }),
      )
      .on_click(move |_, w, cx| {
        let _ = weak.update(cx, |v, cx| {
          if v.tape.events().get(index) == Some(&event)
            && v.tape.shot_key(event.row) == key
            && v.seek_event(event, false, cx).is_ok()
          {
            v.select_timeline(cx);
            v.focus_player(w, cx);
          }
        });
      });
    Some(item)
  }
}
