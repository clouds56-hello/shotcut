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
    let span = Span {
      start: range.start,
      end: range.end,
    };
    let at = self.file_time();
    let w = (f32::from(width) - 36.).max(1.);
    let h = if height < px(650.) { 36. } else { 60. };
    let aspect = match self.media {
      MediaState::Loaded { aspect_ratio } => aspect_ratio,
      _ => 16. / 9.,
    };
    let count = (w / (h * aspect)).round().clamp(3., CLIP_THUMBNAILS as f32) as usize;
    let frames = self
      .thumbnails
      .file_strip(path, count, range, window, cx)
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
    let ranges = file.clips.iter().filter_map(|&index| {
      let clip = &self.library.clips[index];
      let start = span.fraction(clip.start_ms);
      let end = span.fraction(clip.end_ms);
      let current = (clip.start_ms..clip.end_ms).contains(&at);
      (end > start).then(|| {
        div()
          .absolute()
          .left(relative(start))
          .right(relative(1. - end))
          .bottom_0()
          .h(px(10.))
          .min_w(px(2.))
          .border_r_1()
          .border_color(rgb(PANEL))
          .bg(rgb(if current { ACCENT } else { 0x387d79 }))
      })
    });
    let track = self
      .track(None, span, w, h + 14., cx)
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
      .children(ranges)
      .children(self.source_selection(span, 14.))
      .child(Self::source_playhead(span, at));
    panel
      .child(self.source_controls(None, span, at, width, cx))
      .child(track)
  }
}
