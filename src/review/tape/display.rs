//! Window-local display preferences. No track geometry enters the cut.
use super::*;
use crate::session::{TimelineThumbnails, TrackLayout};
use gpui::Size;
use serde::Serialize;
mod view;

pub(in crate::review) const OPTIONS_HEIGHT: f32 = 34.;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::review) enum Track {
  Video,
  Audio,
}

impl Track {
  pub(in crate::review) fn bounds(self) -> [u8; 2] {
    match self {
      Self::Video => [32, 128],
      Self::Audio => [18, 72],
    }
  }

  pub(in crate::review) fn at(self, fraction: f32) -> u8 {
    let [min, max] = self.bounds();
    min + (fraction.clamp(0., 1.) * f32::from(max - min)).round() as u8
  }

  fn fraction(self, height: f32) -> f32 {
    let [min, max] = self.bounds();
    ((height - f32::from(min)) / f32::from(max - min)).clamp(0., 1.)
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub(in crate::review) struct TrackHeights {
  pub(super) video: f32,
  pub(super) source_audio: f32,
  pub(super) music: f32,
}

impl TrackLayout {
  pub(in crate::review) fn validated(self) -> Result<Self, String> {
    for (value, track, name) in [
      (self.video_height, Track::Video, "video_height"),
      (self.audio_height, Track::Audio, "audio_height"),
    ] {
      let [min, max] = track.bounds();
      if value != 0 && !(min..=max).contains(&value) {
        return Err(format!(
          "Use 0 for automatic size or a {name} from {min} to {max}."
        ));
      }
    }
    Ok(self)
  }

  fn fit(self, compact: bool, audio: bool, available: f32) -> TrackHeights {
    let [min_video, _] = Track::Video.bounds();
    let [min_audio, _] = Track::Audio.bounds();
    let video = match self.video_height {
      0 if self.thumbnails == TimelineThumbnails::None => min_video,
      0 if compact => 54,
      0 => 63,
      v => v,
    };
    let source = match self.audio_height {
      0 if compact => 18,
      0 => 24,
      a => a,
    };
    let music = if self.audio_height == 0 && !compact {
      28
    } else {
      source
    };
    // Scale only the space above the minimum. Preserve the requested values
    // so enlarging the window restores the original proportions.
    let base = f32::from(min_video) + f32::from(min_audio) * if audio { 2. } else { 1. };
    let desired = f32::from(video) + f32::from(music) + if audio { f32::from(source) } else { 0. };
    let scale = ((available - base) / (desired - base).max(1.)).clamp(0., 1.);
    let fit = |v: u8, min: u8| f32::from(min) + (f32::from(v - min) * scale).floor();
    TrackHeights {
      video: fit(video, min_video),
      source_audio: if audio { fit(source, min_audio) } else { 0. },
      music: fit(music, min_audio),
    }
  }
}

impl Review {
  fn track_space(&self, height: Pixels) -> f32 {
    let curves = self.motion_layout(true, height < px(715.)).height();
    let mut available = f32::from(height) - curves - navigator::HEIGHT;
    if self.active_panels().viewer_tools && !self.comparison.active() {
      available -= crate::review::viewer::TOOLS_HEIGHT;
    }
    if self.studio.timeline_options || self.studio.playback_options {
      available -= OPTIONS_HEIGHT;
    }
    available
  }

  pub(in crate::review) fn layer_height_limit(&self, height: Pixels) -> f32 {
    // Budget the project, monitor, transport and timeline bars, a small
    // picture and the minimum V1, A1 and A2 heights before adding V2+.
    let video = f32::from(Track::Video.bounds()[0]);
    let audio = f32::from(Track::Audio.bounds()[0]);
    self.track_space(height) - 294. - video - audio * 2.
  }

  pub(in crate::review) fn track_heights(&self, size: Size<Pixels>) -> TrackHeights {
    let small = size.height < px(715.);
    // Keep room for the viewer and its controls, the ruler and music toolbar.
    let mut available = self.track_space(size.height) - 350. - self.layer_height(size.height);
    if self.panel_layout(size.width).notes_below {
      available -= 112.;
    }
    if self.comparing_versions() {
      available -= 64.;
    }
    let mut tracks = self.studio.tracks.fit(
      small,
      !self.waveforms.hidden && self.source_dir.is_some(),
      available,
    );
    // Both gain editors share only the space left after the requested
    // heights. A2 also needs room below its name strip at automatic size.
    let a1 = tracks.source_audio > 0. && self.studio.clip_gain;
    let a2 = self.music.attached() && self.studio.volume_curve;
    let mut spare = (available - tracks.video - tracks.source_audio - tracks.music)
      .floor()
      .max(0.);
    if self.music.attached() && !self.waveforms.hidden && self.studio.tracks.audio_height == 0 {
      let strip = spare.min(14.);
      tracks.music += strip;
      spare -= strip;
    }
    if a1 {
      let share = if a2 { (spare / 2.).ceil() } else { spare };
      let add = share.min((76. - tracks.source_audio).max(0.));
      tracks.source_audio += add;
      spare -= add;
    }
    if a2 {
      tracks.music += spare.min((92. - tracks.music).max(0.));
    }
    tracks
  }

  // Collapsing the tracks leaves the sequence clock, zoom, playback and
  // soundtrack alone. A cut comparison still needs its two trim controls.
  pub(in crate::review) fn timeline_collapsed(&self) -> bool {
    self.preview.is_some()
      && (self.studio.timeline_collapsed
        || self.showing_storyboard_grid()
        || (self.board_lookup()
          && !self.following_shot_inputs()
          && self.comparison_origin().is_some()))
      && !self.comparison.active()
  }

  pub(in crate::review) fn can_resize_timeline(&self) -> bool {
    self.preview.is_some()
      && self.tape.enabled
      && !self.comparison.active()
      && !self.tape.dragging()
      && self.scrub.is_none()
      && !self.source_viewer_dragging()
      && self.slider_drag.is_none()
  }

  pub(in crate::review) fn set_timeline_collapsed(
    &mut self,
    collapsed: bool,
    cx: &mut Context<Self>,
  ) {
    if self.board_lookup() && !self.following_shot_inputs() {
      let _ = self.restore_pool_page(cx);
    }
    if self.studio.timeline_collapsed == collapsed {
      return;
    }
    self.tape.hover = None;
    self.clear_skim(cx);
    if collapsed {
      self.set_timeline_options(false);
      self.set_playback_options(false);
    }
    self.studio.timeline_collapsed = collapsed;
    cx.notify();
  }

  pub(in crate::review) fn toggle_timeline_panel(
    &mut self,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.can_resize_timeline() && !self.active_panels().cinema {
      self.set_timeline_collapsed(!self.timeline_collapsed(), cx);
      self.focus_player(window, cx);
    }
  }

  pub(in crate::review) fn set_playback_options(&mut self, open: bool) {
    if open {
      self.studio.timeline_collapsed = false;
      self.set_timeline_options(false);
    }
    self.studio.playback_options = open;
  }

  pub(in crate::review) fn set_timeline_options(&mut self, open: bool) {
    self.studio.timeline_options = open;
    if open {
      self.studio.timeline_collapsed = false;
      self.studio.playback_options = false;
    }
    if matches!(
      self.slider_drag,
      Some(slider::Slider::Height(_) | slider::Slider::Zoom)
    ) {
      self.slider_drag = None;
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn changes_are_validated_before_applying_any_display_preference() {
    for track in [Track::Video, Track::Audio] {
      let [min, max] = track.bounds();
      for h in min..=max {
        assert_eq!(track.at(track.fraction(f32::from(h))), h);
      }
      assert_eq!(track.at(-1.), min);
      assert_eq!(track.at(2.), max);
    }
    for (video_height, audio_height) in [(1, 0), (129, 40), (80, 17), (0, 73)] {
      assert!(
        TrackLayout {
          video_height,
          audio_height,
          ..TrackLayout::default()
        }
        .validated()
        .is_err()
      );
    }
  }

  #[test]
  fn a_small_viewport_limits_height_without_changing_user_preferences() {
    let tracks = TrackLayout {
      video_height: 128,
      audio_height: 72,
      ..TrackLayout::default()
    };
    let tall = tracks.fit(false, true, 500.);
    assert_eq!(tall.video, 128.);
    assert_eq!(tall.source_audio, 72.);
    assert_eq!(tall.music, 72.);
    let small = tracks.fit(true, true, 114.);
    assert!(small.video + small.source_audio + small.music <= 114.);
    assert!(small.video > 32. && small.music > 18.);
    let tiny = tracks.fit(true, false, 0.);
    assert_eq!(tiny.video, 32.);
    assert_eq!(tiny.music, 18.);
    assert_eq!(tiny.source_audio, 0.);
    assert_eq!(tracks.fit(false, true, 500.), tall);
  }
}
