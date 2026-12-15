//! Recording markers come from the full clip library, independent of
//! placement, trim, speed, and the filters in the Clips browser.
use super::*;

impl Review {
  pub(in crate::review) fn current_file_marker(&self) -> Option<usize> {
    let file = self.files.selected()?;
    if !self.files.active() || !self.snapshot.ready || file.markers.is_empty() {
      return None;
    }
    let time = self.file_time();
    // Only an explicit jump can select a marker from an overlapping take.
    // Keep the active clip and the user's In/Out independent of this choice.
    let target = if let Some(chosen) = self
      .files
      .view
      .selected_marker
      .filter(|m| m.source_ms == time)
    {
      chosen
    } else {
      let clip = self.active_file_clip()?;
      let source = &self.library.clips[clip];
      let point = self.source_marker_at(source, time, None)?;
      FileMarker {
        source_ms: source.time_points[point].time_ms,
        clip,
        point,
      }
    };
    let start = file
      .markers
      .partition_point(|m| m.source_ms < target.source_ms);
    (start..file.markers.len())
      .take_while(|&i| file.markers[i].source_ms == target.source_ms)
      .find(|&i| file.markers[i] == target)
  }

  fn adjacent_file_marker(&self, forward: bool) -> Option<usize> {
    let markers = &self.files.selected()?.markers;
    let time = self.file_time();
    let split = match self
      .current_file_marker()
      .filter(|&i| markers[i].source_ms == time)
    {
      Some(index) => index + usize::from(forward),
      None => markers.partition_point(|m| m.source_ms < time),
    };
    let index = if forward {
      split
    } else {
      split.checked_sub(1)?
    };
    self
      .file_range()
      .contains(&markers.get(index)?.source_ms)
      .then_some(index)
  }

  pub(in crate::review) fn step_file_marker(
    &mut self,
    forward: bool,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let index = self
      .adjacent_file_marker(forward)
      .ok_or("No recording marker in that direction.")?;
    self.seek_file_marker(index, false, cx)
  }

  pub(in crate::review) fn seek_file_marker(
    &mut self,
    index: usize,
    mark: bool,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if !self.files.active()
      || !self.snapshot.ready
      || self.scrub.is_some()
      || self.snapshot.error.is_some()
    {
      return Err("Wait for a playable recording.".into());
    }
    let marker = self
      .files
      .selected()
      .and_then(|file| file.markers.get(index))
      .copied()
      .ok_or("Unknown recording marker.")?;
    let point = &self.library.clips[marker.clip].time_points[marker.point];
    let range = if mark {
      Some(
        self
          .playable_marker(point)
          .ok_or("The marker has no playable range.")?,
      )
    } else {
      None
    };
    let at = range.as_ref().map_or(marker.source_ms, |r| r.start);
    if !self.file_range().contains(&at) {
      return Err("This marker falls outside the loaded video track.".into());
    }
    self.seek_file(at, cx)?;
    self.files.view.selected_marker = Some(marker);
    if let Some(range) = range {
      self.mark_file_range(range, cx)?;
    }
    self.files.marker_focus.set(None);
    cx.notify();
    Ok(())
  }

  pub(super) fn file_marker_list(&self, file: &SourceFile, panel: Div, cx: &Context<Self>) -> Div {
    let markers = &file.markers;
    if markers.is_empty() {
      return panel.child(
        div()
          .p_3()
          .text_color(rgb(MUTED))
          .child("No clip markers in this recording."),
      );
    }
    let active = self.current_file_marker();
    let nearest = active.unwrap_or_else(|| {
      markers
        .partition_point(|m| m.source_ms < self.file_time())
        .min(markers.len() - 1)
    });
    if self.files.marker_focus.replace(Some(nearest)) != Some(nearest) {
      self
        .files
        .marker_scroll
        .scroll_to_item(nearest, ScrollStrategy::Nearest);
    }
    let step = |id: &'static str, icon, tip: &'static str, forward| {
      let enabled = self.snapshot.ready && self.adjacent_file_marker(forward).is_some();
      let button = icon_button(id, icon, false, tip).size(px(23.)).when_else(
        enabled,
        |d| {
          d.on_click(cx.listener(move |v, _, w, cx| {
            let result = v.step_file_marker(forward, cx);
            v.finish_navigation(result, w, cx);
          }))
        },
        |d| d.opacity(0.35).cursor_default(),
      );
      #[cfg(feature = "visual-tests")]
      let button = button.when(self.offscreen && enabled, |d| {
        let key = if forward {
          control::FileButton::NextMarker
        } else {
          control::FileButton::PreviousMarker
        };
        d.child(self.measure_file_button(key, 0))
      });
      button
    };
    let header = div()
      .flex()
      .flex_none()
      .h(px(29.))
      .px_2()
      .items_center()
      .bg(rgb(RAISED))
      .text_color(rgb(MUTED))
      .text_size(px(11.))
      .child(div().flex_1().truncate().child("Source time"))
      .child(step(
        "file-marker-back",
        Icon::MarkerBack,
        "Previous recording marker    ⇧↑",
        false,
      ))
      .child(step(
        "file-marker-next",
        Icon::MarkerNext,
        "Next recording marker    ⇧↓",
        true,
      ));
    let entity = cx.entity();
    let rows = uniform_list("file-markers", markers.len(), move |range, _, cx| {
      let view = entity.read(cx);
      range
        .filter_map(|i| view.file_marker_row(i, active == Some(i), &entity))
        .collect()
    })
    .track_scroll(&self.files.marker_scroll)
    .flex_1()
    .min_h(px(0.));
    panel.child(header).child(rows)
  }

  fn file_marker_row(&self, i: usize, active: bool, entity: &Entity<Self>) -> Option<Div> {
    let file = self.files.selected()?;
    let marker = *file.markers.get(i)?;
    let clip = &self.library.clips[marker.clip];
    let point = &clip.time_points[marker.point];
    let generation = self.media_generation;
    let click = |mark| {
      let link = entity.downgrade();
      move |_: &gpui::ClickEvent, w: &mut Window, cx: &mut App| {
        let _ = link.update(cx, |v, cx| {
          if v.media_generation == generation
            && v.files.selected().and_then(|f| f.markers.get(i)) == Some(&marker)
          {
            let result = v.seek_file_marker(i, mark, cx);
            v.finish_navigation(result, w, cx);
          }
        });
      }
    };
    let mut clock = format_time(marker.source_ms);
    if let Some(end) = point.end_ms {
      clock.push_str(&format!(" – {}", format_time(end)));
    }
    let label = format!(
      "{}  ·  {}\n{}\n{}  ·  Marker {}",
      i + 1,
      clock,
      point.description,
      clip.segment_id,
      marker.point + 1
    );
    let enabled = self.snapshot.ready && self.file_range().contains(&marker.source_ms);
    let detail = div()
      .id(("file-marker", i))
      .role(gpui::Role::Button)
      .aria_label(label.clone())
      .tooltip(hint(label))
      .min_w(px(0.))
      .flex_1()
      .flex()
      .flex_col()
      .gap(px(1.))
      .when_else(
        enabled,
        |d| {
          d.cursor_pointer()
            .hover(|d| d.text_color(rgb(ACCENT)))
            .on_click(click(false))
        },
        |d| d.opacity(0.65),
      )
      .child(
        div()
          .flex()
          .items_center()
          .gap(px(7.))
          .text_color(rgb(if active { ACCENT } else { TRANSITION }))
          .child(
            timecode(format!("{:02}", i + 1))
              .text_size(px(10.))
              .flex_none(),
          )
          .child(timecode(clock).text_size(px(10.)).flex_none())
          .child(
            div()
              .min_w(px(0.))
              .truncate()
              .text_size(px(10.))
              .text_color(rgb(MUTED))
              .child(clip.segment_id.clone()),
          ),
      )
      .child(
        div()
          .line_clamp(2)
          .text_ellipsis()
          .line_height(px(17.))
          .child(point.description.clone()),
      );
    #[cfg(feature = "visual-tests")]
    let detail = detail.when(self.offscreen && enabled, |d| {
      d.child(self.measure_file_button(control::FileButton::FileMarker, i))
    });
    let row = div()
      .h(px(63.))
      .w_full()
      .flex()
      .items_center()
      .gap_1()
      .px_2()
      .border_b_1()
      .border_color(rgb(BASE))
      .bg(rgb(if active { SELECTED } else { PANEL }))
      .child(detail);
    Some(row.when_some(self.playable_marker(point), |d, range| {
      let button = icon_button(
        ("file-marker-range", i),
        Icon::MarkRange,
        self.files.marked_range(file) == Some(&range),
        "Set source In and Out to this marker and go to In",
      )
      .w(px(24.))
      .on_click(click(true));
      #[cfg(feature = "visual-tests")]
      let button = button.when(self.offscreen, |b| {
        b.child(self.measure_file_button(control::FileButton::MarkerRange, i))
      });
      d.child(button)
    }))
  }
}
