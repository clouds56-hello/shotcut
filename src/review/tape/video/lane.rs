use super::*;
use gpui::rgba;
use std::ops::Range;

impl Review {
  // Keep the duration between the slopes, clear of both hit targets. A
  // cropped handle outside the viewport doesn't need padding.
  pub(in crate::review::tape) fn video_label_span(
    &self,
    row: usize,
    cell: Range<f32>,
  ) -> Range<f32> {
    let key = self.tape.shot_key(row);
    let view = self.tape.viewport;
    let range = self.tape.timing().placement_range(row);
    let visible = range.start.max(view.start())..range.end.min(view.end());
    let span = self.video_span(key, self.displayed_video(key));
    if visible.is_empty()
      || span.time(FadeEdge::In) >= visible.end
      || span.time(FadeEdge::Out) <= visible.start
    {
      return cell.start..cell.start;
    }
    let [head, tail] = fades::grips(span, range, visible, cell.end - cell.start - 1.);
    cell.start + head.map_or(0., |r| r.end)..tail.map_or(cell.end, |r| cell.start + r.start)
  }

  pub(in crate::review::tape) fn video_fade_layer(
    &self,
    row: usize,
    bounds: Range<f32>,
    height: f32,
    reserved: &transitions::Overlays,
    cx: &Context<Self>,
  ) -> Div {
    let key = self.tape.shot_key(row);
    let view = self.tape.viewport;
    let range = self.tape.timing().placement_range(row);
    let visible = range.start.max(view.start())..range.end.min(view.end());
    let width = (bounds.end - bounds.start - 1.).max(1.);
    let video = self.displayed_video(key);
    let span = self.video_span(key, video);
    let drag = self.tape.video_drag.filter(|d| d.key == key);
    let enabled = self.can_edit_video();
    let layer = div()
      .group("v1-fades")
      .absolute()
      .inset_0()
      .h(px(height - 2.))
      .when(video.opacity_pct < 100, |d| {
        d.bg(rgba(u32::from(100 - video.opacity_pct) * 2))
      })
      .when(span.active(), |d| {
        d.child(waveforms::fade_overlay(
          span,
          visible.clone(),
          0.,
          true,
          VIDEO,
        ))
      });
    if visible.is_empty() || width < 16. || !enabled && drag.is_none() {
      return layer;
    }
    let scale = (visible.end - visible.start) as f64 / f64::from(width);
    let slots = fades::grips(span, range, visible, width);
    layer.children(
      [FadeEdge::In, FadeEdge::Out]
        .into_iter()
        .zip(slots)
        .filter_map(|(edge, slot)| {
          let slot = slot?;
          let area = bounds.start + slot.start..bounds.start + slot.end;
          let top = reserved.grip_top(area, height)?;
          let field = Field::for_edge(edge);
          let selected = drag.is_some_and(|d| d.field == field);
          let shown = span.duration(edge) > 0
            || drag.is_some()
            || self.studio.section == studio::Section::Video && self.video_key() == Some(key);
          let title = format!(
            "V1 {}   {} ms   ·   {}",
            field.label(),
            span.duration(edge),
            self.shot_id(key)
          );
          let tip = format!(
            "{title}\nDrag to adjust · Double-click to reset · Hold ⌥ to ignore the playhead"
          );
          let button = div()
            .id((field.control(), key))
            .role(gpui::Role::Slider)
            .aria_label(title)
            .aria_description(tip.clone())
            .absolute()
            .top(px(top))
            .left(px(slot.start))
            .w(px(slot.end - slot.start))
            .h(px(11.))
            .rounded(px(2.))
            .flex()
            .items_center()
            .justify_center()
            .when(!shown, |d| {
              d.opacity(0.).group_hover("v1-fades", |s| s.opacity(1.))
            })
            .child(
              div()
                .size(px(8.))
                .rounded(px(2.))
                .border_1()
                .border_color(rgb(BASE))
                .bg(rgb(if selected {
                  GOLD
                } else if span.duration(edge) == 0 {
                  TEXT
                } else {
                  VIDEO
                })),
            )
            .when(enabled, |d| {
              d.cursor_col_resize()
                .tooltip(hint(tip))
                .hover(|s| s.bg(rgba(0x00000085)))
                .on_mouse_down(
                  MouseButton::Left,
                  cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    v.start_video_drag(key, field, (e.position.x, scale), e, w, cx);
                  }),
                )
            });
          #[cfg(feature = "visual-tests")]
          let button = button.when(self.offscreen && enabled, |b| {
            b.child(self.measure_video_fade(key, edge))
          });
          Some(button)
        }),
    )
  }

  pub(in crate::review::tape) fn video_fade_guide(&self, width: f32, bottom: f32) -> Option<Div> {
    let drag = self.tape.video_drag?;
    let edge = drag.field.edge()?;
    let span = self.video_span(drag.key, drag.preview);
    let time = span.time(edge);
    let x = self.projected_viewport().fraction(time) as f32 * width;
    let prefix = if drag.snapped { "Playhead " } else { "" };
    let label = format!(
      "V1 {}  {} ms  →  {prefix}{}",
      drag.field.label(),
      span.duration(edge),
      format_time(time)
    );
    Some(waveforms::drag_guide(
      label,
      x,
      width,
      bottom,
      if drag.snapped { GOLD } else { VIDEO },
    ))
  }
}
