//! Event numbers are positions in the unfiltered cut. Search only changes
//! which positions appear in the list, including for the agent's pool view.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum IndexFilter {
  #[default]
  All,
  Transitions,
}

impl Review {
  pub(in crate::review) fn index_rows(
    &self,
    tape: &tape::SourceTape,
    pool: bool,
    cx: &App,
  ) -> PoolRows {
    let events = tape.events();
    let transitions = pool && self.studio.index_filter == IndexFilter::Transitions;
    let query = if pool {
      self.pool_search.read(cx).query().trim().to_lowercase()
    } else {
      String::new()
    };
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
      hits,
    }
  }
}

const TRANSITION: u32 = 0xf2b76a;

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

  fn header(self) -> Div {
    let labels = [
      "Record In",
      "Record Out",
      "Duration",
      "Source In",
      "Source Out",
    ];
    self
      .cells("#".into(), div().child("Event"), labels.map(str::to_owned))
      .h(px(24.))
      .flex_none()
      .bg(rgb(BASE))
      .text_size(px(10.))
      .text_color(rgb(MUTED))
  }
}

impl Review {
  pub(super) fn index_panel(&self, width: u16, cx: &Context<Self>) -> Div {
    let rows = self.index_rows(&self.tape, true, cx);
    let total = self.tape.events().len();
    let overlaps = total - self.tape.keys().len();
    let count = rows.len();
    let filter = self.studio.index_filter;
    let tab = |id: &'static str, label: &str, value, full| {
      let number = if filter == value && count != full {
        format!("{count}/{full}")
      } else {
        format!("{full}")
      };
      tab_button(id, format!("{label}   {number}"), value == filter)
        .h(px(29.))
        .text_size(px(11.))
        .px_1()
        .when_else(
          value == IndexFilter::All,
          |t| t.flex_none().min_w(px(66.)),
          |t| t.flex_1(),
        )
        .on_click(cx.listener(move |v, _, w, cx| {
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
      .child(tab("index-all", "All", IndexFilter::All, total))
      .child(tab(
        "index-transitions",
        "Transitions",
        IndexFilter::Transitions,
        overlaps,
      ));
    let panel = self.pool_panel(width, tabs, cx);
    let current = self.tape.event_at(self.tape_position());
    let selected = current.and_then(|i| rows.position(i));
    let focus = (filter, selected);
    let scroll = &self.studio.index_scroll;
    if self.studio.index_focus.replace(Some(focus)) != Some(focus) && count != 0 {
      scroll.scroll_to_item_strict(selected.unwrap_or(0), ScrollStrategy::Center);
    }
    if count == 0 {
      return panel.child(div().px_3().py_2().text_color(rgb(MUTED)).child(
        if filter == IndexFilter::Transitions && overlaps == 0 {
          "This cut has no transitions."
        } else {
          "No matching events"
        },
      ));
    }
    let columns = Columns(width);
    let entity = cx.entity();
    let list = uniform_list("edit-index", count, move |range, _, cx| {
      let view = entity.read(cx);
      range
        .filter_map(|line| {
          let index = rows.get(line)?;
          view.index_item(index, columns, Some(index) == current, &entity)
        })
        .collect()
    })
    .track_scroll(scroll)
    .flex_1()
    .min_h(px(0.));
    panel.child(columns.header()).child(list)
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
      let file = &self.clip_at(key).source_file;
      let source = self.tape.shot_range(event.row)?;
      let (start, end) = (format_time(source.start), format_time(source.end));
      let tip = format!("{name}   ·   {file}\nSource   {start} – {end}");
      (name.to_owned(), file.clone(), start, end, tip)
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
    let item = div()
      .id(("index-event", index))
      .w_full()
      .h(px(40.))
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
      .tooltip(hint(tip))
      .on_click(move |_, w, cx| {
        let _ = weak.update(cx, |v, cx| {
          if v.preview.is_none()
            || v.tape.dragging()
            || v.scrub.is_some()
            || v.notes.composing()
            || v.comparison.adjusted()
            || v.tape.events().get(index) != Some(&event)
            || v.tape.shot_key(event.row) != key
          {
            return;
          }
          v.seek_tape(event.seek_ms(v.tape.timing()), 0., cx);
          v.focus_player(w, cx);
        });
      });
    Some(item)
  }
}
