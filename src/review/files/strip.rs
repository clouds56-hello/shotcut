use super::*;
use crate::{review::timeline::Span, thumbnails::CLIP_THUMBNAILS};
use gpui::{ObjectFit, img};

impl Review {
  pub(in crate::review) fn file_timeline(
    &self,
    width: Pixels,
    height: Pixels,
    window: &Window,
    cx: &mut Context<Self>,
  ) -> Div {
    let panel = div()
      .flex_none()
      .flex()
      .flex_col()
      .bg(rgb(PANEL))
      .border_t_1()
      .border_color(rgb(BASE))
      .px(px(18.))
      .pb_3();
    let range = self.file_range();
    let Some(file) = self
      .files
      .selected()
      .filter(|_| self.snapshot.ready && !range.is_empty())
    else {
      return panel;
    };
    let Some(path) = file.path.as_deref() else {
      return panel;
    };
    let whole = Span {
      start: range.start,
      end: range.end,
    };
    let span = self.file_view_span();
    let zoomed = span.start != whole.start || span.end != whole.end;
    let at = self.file_time();
    let w = (f32::from(width) - 36.).max(1.);
    let h = if height < px(650.) { 36. } else { 60. };
    let wave_height = self.source_wave_height(height);
    let aspect = match self.media {
      MediaState::Loaded { aspect_ratio } => aspect_ratio,
      _ => 16. / 9.,
    };
    let count = (w / (h * aspect)).round().clamp(3., CLIP_THUMBNAILS as f32) as usize;
    let frames = self
      .thumbnails
      .file_strip(path, count, span.start..span.end, window, cx)
      .into_iter()
      .map(|image| {
        div()
          .flex_1()
          .h_full()
          .min_w(px(0.))
          .overflow_hidden()
          .bg(rgb(RAISED))
          .when_some(image, |d, p| {
            d.child(img(p).size_full().object_fit(ObjectFit::Cover))
          })
      });
    // Draw the current range last so a nested clip cannot cover it.
    let active = self.active_file_clip();
    let ranges = file
      .clips
      .iter()
      .copied()
      .filter(|&i| Some(i) != active)
      .chain(active)
      .filter_map(|index| {
        let clip = &self.library.clips[index];
        let start = whole.fraction(clip.start_ms);
        let end = whole.fraction(clip.end_ms);
        let current = Some(index) == active;
        (end > start).then(|| {
          div()
            .absolute()
            .left(relative(start))
            .right(relative(1. - end))
            .top(px(3.))
            .bottom(px(3.))
            .min_w(px(2.))
            .border_r_1()
            .border_color(rgb(PANEL))
            .bg(rgb(if current { ACCENT } else { 0x387d79 }))
        })
      });
    let track = self
      .track(None, span, w, h + wave_height, cx)
      .child(
        div()
          .absolute()
          .top(px(31.))
          .left_0()
          .right_0()
          .h(px(h))
          .flex()
          .gap(px(1.))
          .overflow_hidden()
          .children(frames),
      )
      .when_some(self.file_audio_lane(w), |track, wave| {
        track.child(
          wave
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(px(wave_height)),
        )
      })
      .children(
        self
          .files
          .shots
          .iter()
          .filter_map(|s| s.placement.usage_strip(span)),
      )
      .children(self.source_selection(span, w, cx))
      .children(self.origin_strip(span, h))
      .when((span.start..=span.end).contains(&at), |t| {
        t.child(Self::source_playhead(span, at))
      });
    // The overview always uses the full recording, even while its detail
    // strip is magnified. Its red line and clip indicators stay in context.
    let rail = self
      .source_scrubber(
        "recording-overview",
        whole,
        if zoomed { 18. } else { 14. },
        cx,
      )
      .mt(px(3.))
      .bg(rgb(BASE))
      .children(ranges)
      .when(zoomed, |rail| {
        let left = relative(whole.fraction(span.start));
        let right = relative(1. - whole.fraction(span.end));
        rail.child(
          div()
            .absolute()
            .left(left)
            .right(right)
            .top_0()
            .bottom_0()
            .min_w(px(3.))
            .bg(gpui::rgba(0xe7e8ef36))
            .border_1()
            .border_color(rgb(TEXT)),
        )
      })
      .child(
        div()
          .absolute()
          .left(relative(whole.fraction(at)))
          .ml(px(-1.))
          .top_0()
          .bottom_0()
          .w(px(2.))
          .bg(rgb(PLAYHEAD)),
      );
    panel
      .child(self.source_controls(None, whole, at, width, cx))
      .child(track)
      .child(rail)
  }
}
