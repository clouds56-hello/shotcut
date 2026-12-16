use super::*;

impl Review {
  pub(super) fn reuse_navigation(&self, cx: &Context<Self>) -> Div {
    let target = self
      .require_sequence_seek()
      .ok()
      .and_then(|_| self.reuse_match());
    let tip = if let Some(next) = target {
      let key = self.tape.shot_key(self.reuses().items[next.index].row);
      format!(
        "Go to the next use of this source time    {} · {}",
        self.shot_id(key),
        playhead::format(next.tape_ms)
      )
    } else {
      "Move to a repeated range to find another use of this source time".into()
    };
    let button = icon_button("match-reuse", Icon::MatchTimeline, false, tip)
      .size(px(21.))
      .when_else(
        target.is_some(),
        |b| {
          b.on_click(cx.listener(move |v, _, w, cx| {
            if v.match_reuse(true, cx).is_ok() {
              v.select_timeline(cx);
              v.focus_player(w, cx);
            }
          }))
        },
        |b| b.opacity(0.35).cursor_default(),
      );
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor("match-reuse"));
    div()
      .flex()
      .items_center()
      .child(div().flex_1().min_w(px(0.)).truncate().child("Reused"))
      .child(button)
  }

  pub(super) fn reuse_item(
    &self,
    index: usize,
    columns: Columns,
    active: bool,
    entity: &Entity<Self>,
  ) -> Option<Stateful<Div>> {
    let item = *self.reuses().items.get(index)?;
    let key = self.tape.shot_key(item.row);
    let clip = self.clip_at(key);
    let name = self.shot_id(key);
    let group = item.group + 1;
    let start = playhead::format(item.tape_ms);
    let end = playhead::format(item.tape_end_ms);
    let duration = format_time(item.tape_end_ms - item.tape_ms);
    let source = format_time(item.source_ms);
    let source_end = format_time(item.source_end_ms);
    let file = clip.recording_name();
    let tip = format!(
      "Reused range {group}   ·   {name}\n{file}\nRecord   {start} – {end}\nSource   {source} – {source_end}"
    );
    let title = div()
      .flex()
      .items_center()
      .gap_1()
      .child(
        div()
          .flex_none()
          .text_color(rgb(item.color()))
          .child(format!("R{group}")),
      )
      .child(
        div()
          .min_w(px(0.))
          .truncate()
          .text_color(rgb(if active { ACCENT } else { TEXT }))
          .child(name.to_owned()),
      );
    let weak = entity.downgrade();
    let button = index_button(("index-reuse", index), active, tip)
      .h(px(44.))
      .child(columns.cells(
        format!("{:02}", index + 1),
        title,
        [start, end, duration, source.clone(), source_end],
      ))
      .child(
        div()
          .flex()
          .items_center()
          .w_full()
          .px_1()
          .gap_1()
          .child(
            div()
              .flex_none()
              .w(px(27.))
              .flex()
              .justify_center()
              .child(div().w(px(17.)).h(px(3.)).bg(rgb(item.color()))),
          )
          .child(source_label(file).min_w(px(0.)).flex_1())
          .when(columns.count() < 4, |d| {
            d.child(
              timecode(format!("SRC {source}"))
                .text_size(px(10.))
                .text_color(rgb(MUTED)),
            )
          }),
      )
      .on_click(move |_, w, cx| {
        let _ = weak.update(cx, |v, cx| {
          if v.reuses().items.get(index) == Some(&item)
            && v.tape.shot_key(item.row) == key
            && v.seek_reuse(index, false, cx).is_ok()
          {
            v.select_timeline(cx);
            v.focus_player(w, cx);
          }
        });
      });
    #[cfg(feature = "visual-tests")]
    let button = button.when(index == 0, |b| {
      b.child(self.measure_monitor("first-index-reuse"))
    });
    Some(button)
  }
}
