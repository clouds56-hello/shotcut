use super::*;
use crate::review::{filmstrip::FrameGrid, timeline::Span};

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
    let Some((file, path)) = self
      .files
      .selected()
      .filter(|_| self.snapshot.ready && !range.is_empty())
      .and_then(|file| Some((file, file.path.as_deref()?)))
    else {
      return panel.children(self.file_tape_strip(width, height, window, cx));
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
    let tiles = FrameGrid::recording(self.recording_view(), whole.start, w, h * aspect);
    let frames = self
      .thumbnails
      .file_strip(path, tiles.len(), |i| tiles[i].source_ms, window, cx)
      .into_iter()
      .zip(tiles)
      .map(|(image, tile)| {
        div()
          .absolute()
          .left(px(tile.left))
          .w(px((tile.width - 1.).max(1.)))
          .h_full()
          .overflow_hidden()
          .bg(rgb(RAISED))
          .when_some(image, |d, p| d.child(fitted_frame(p)))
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
          .shots()
          .iter()
          .filter_map(|s| s.placement.usage_strip(span)),
      )
      .children(self.source_selection(span, w, cx))
      .children(self.origin_strip(span, h))
      .when((span.start..=span.end).contains(&at), |t| {
        t.child(Self::source_playhead(span, at))
      })
      .when(
        !self.files.hide_markers && !file.markers.is_empty(),
        |track| self.add_file_pins(track, file, span, w, cx),
      );
    // The overview always uses the full recording, even while its detail
    // strip is magnified. Its red line and clip indicators stay in context.
    let rail = self
      .source_scrubber(whole, if zoomed { 18. } else { 14. }, true, cx)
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
    // Both strips share a decoder. Request the loaded recording's detail
    // frames before the overview so browsing cannot starve the trim ruler.
    panel
      .children(self.file_tape_strip(width, height, window, cx))
      .child(self.source_controls(None, whole, at, width, cx))
      .child(track)
      .child(rail)
  }
}
