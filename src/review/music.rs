mod attacks;
mod hits;
mod timing;
mod view;

use super::*;
use crate::media::MusicPlayer;
use std::sync::{
  Arc,
  atomic::{AtomicBool, Ordering},
};
use timing::{Action, Placement};
use waveforms::{Builder, Peaks};

struct Pending(Arc<AtomicBool>);

impl Drop for Pending {
  fn drop(&mut self) {
    self.0.store(true, Ordering::Relaxed);
  }
}

#[derive(Clone, Copy)]
struct Mix {
  enabled: bool,
  solo: bool,
  level: u8,
}

impl Default for Mix {
  fn default() -> Self {
    Self {
      enabled: true,
      solo: false,
      level: 25,
    }
  }
}

impl Mix {
  fn levels(self, tape: bool, muted: bool) -> (bool, u8) {
    let active = tape && self.enabled;
    (
      muted || (active && self.solo),
      if active && !muted { self.level } else { 0 },
    )
  }
}

struct Track {
  name: String,
  player: MusicPlayer,
  peaks: Arc<Peaks>,
  hits: hits::Hits,
  placement: Placement,
  running: bool,
  needs_prime: bool,
  gate: timing::StartGate,
  volume: u8,
  mix: Mix,
}

impl Track {
  fn update(&mut self, target: Option<u64>, volume: u8) -> bool {
    let tape_ms = target.filter(|_| self.mix.enabled);
    let ready = self.gate.ready(tape_ms, self.running);
    // Start the audio device silently on the first play request, while
    // the picture is still preparing. Opening a file stays silent.
    if self.needs_prime && tape_ms.is_some() {
      self.needs_prime = false;
      if self.player.play() {
        self.player.pause();
      }
    }
    let target = tape_ms.and_then(|position| self.placement.source_at(position));
    if !ready || (target.is_none() && !self.running) {
      return true;
    }
    if self.volume != volume {
      self.player.set_volume(f32::from(volume) / 100.);
      self.volume = volume;
    }
    let action = timing::action(
      target,
      self.player.position_ms(),
      self.player.playing(),
      self.running,
      self.placement.duration_ms,
    );
    self.running = target.is_some();
    match action {
      Action::Start(ms) => {
        self.player.seek(ms);
        if !self.player.play() {
          self.mix.enabled = false;
          self.running = false;
          return false;
        }
      }
      Action::Seek(ms) => self.player.seek(ms),
      Action::Pause => self.player.pause(),
      Action::Hold => {}
    }
    true
  }
}

#[derive(Default)]
pub(super) struct Music {
  track: Option<Track>,
  loading: Option<Pending>,
  error: Option<String>,
}

impl Music {
  pub(super) fn handoff_delay(&self, tape_ms: u64) -> Option<u64> {
    let track = self.track.as_ref()?;
    if !track.running || !track.player.playing() {
      return None;
    }
    let target = track.placement.source_at(tape_ms)?;
    let actual = track.player.position_ms();
    (actual.abs_diff(target) <= 160).then(|| actual.saturating_sub(target))
  }

  pub(super) fn pause(&mut self) {
    if let Some(track) = self.track.as_mut() {
      track.gate = Default::default();
      if !track.running {
        return;
      }
      track.player.pause();
      track.running = false;
    }
  }
}

impl Review {
  pub(crate) fn start_with_music(&mut self, path: PathBuf, cx: &mut Context<Self>) {
    self.tape.enabled = true;
    self.load_music(path, cx);
  }

  fn load_music(&mut self, path: PathBuf, cx: &mut Context<Self>) {
    let cancelled = Arc::new(AtomicBool::new(false));
    let token = cancelled.clone();
    self.music.loading = Some(Pending(cancelled.clone()));
    self.music.error = None;
    let file = path.clone();
    let read = cx.background_spawn(async move {
      let mut builder = None;
      let mut detector = attacks::Detector::default();
      let duration = media::read_music(&file, |duration, samples| {
        if cancelled.load(Ordering::Relaxed) {
          return false;
        }
        detector.push(&samples);
        builder
          .get_or_insert_with(|| Builder::new(0..duration))
          .push(samples);
        true
      })?;
      let peaks = builder
        .ok_or("The music file has no audio samples.")?
        .finish();
      Ok::<_, String>((
        duration,
        Arc::new(peaks),
        hits::Hits::new(detector.finish()),
      ))
    });
    cx.spawn(async move |view, cx| {
      let decoded = read.await;
      let _ = view.update(cx, |view, cx| {
        if token.load(Ordering::Relaxed) {
          return;
        }
        view.music.loading = None;
        let track = decoded.and_then(|(duration, peaks, hits)| {
          let player = MusicPlayer::open(&path)?;
          let duration_ms = duration.min(player.duration_ms());
          let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
          Ok(Track {
            name,
            player,
            placement: Placement {
              start_ms: 0,
              duration_ms,
            },
            peaks,
            hits,
            running: false,
            needs_prime: true,
            gate: Default::default(),
            volume: 0,
            mix: view
              .music
              .track
              .as_ref()
              .map_or_else(Mix::default, |old| old.mix),
          })
        });
        match track {
          Ok(track) => view.music.track = Some(track),
          Err(message) => view.music.error = Some(message),
        }
        view.sync_music(cx);
        cx.notify();
      });
    })
    .detach();
    cx.notify();
  }

  fn choose_music(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.tape.dragging() || self.scrub.is_some() || self.comparison.playing() {
      return;
    }
    self.focus_player(window, cx);
    if !self.comparison.active() {
      self.tape.stop_autoplay();
    }
    if let Ok(player) = &mut self.player {
      player.pause();
    }
    self.refresh_player(cx);
    let pick = cx.prompt_for_paths(PathPromptOptions {
      files: true,
      directories: false,
      multiple: false,
      prompt: Some("Use music".into()),
    });
    let folder = self.clips_dir.clone();
    cx.spawn(async move |view, cx| {
      let result = pick.await;
      let _ = view.update(cx, |view, cx| {
        if folder != view.clips_dir {
          return;
        }
        match result {
          Ok(Ok(Some(paths))) => {
            if let Some(path) = paths.into_iter().next() {
              view.tape.enabled = true;
              view.load_music(path, cx);
            }
          }
          Ok(Err(_)) => {
            view.music.error = Some("Could not open the audio file picker.".into());
            cx.notify();
          }
          _ => {}
        }
      });
    })
    .detach();
  }

  pub(super) fn sync_music(&mut self, cx: &mut Context<Self>) {
    let enabled = self.tape.enabled;
    let target = if enabled
      && self.music.track.is_some()
      && self.scrub.is_none()
      && matches!(self.media, MediaState::Loaded { .. })
    {
      self.music_position()
    } else {
      None
    };
    let mut mute_source = self.muted;
    if let Some(track) = self.music.track.as_mut() {
      let (muted, volume) = track.mix.levels(enabled, self.muted);
      if track.update(target, volume) {
        mute_source = muted;
      } else {
        self.music.error = Some("Music stopped. Press M to try again.".into());
        cx.notify();
      }
    }
    if let Ok(player) = &mut self.player {
      player.set_muted(mute_source);
    }
  }

  pub(super) fn music_key(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
    if self.tape.dragging() || self.scrub.is_some() {
      return;
    }
    if replace || self.music.track.is_none() {
      if self.music.loading.is_none() {
        self.choose_music(window, cx);
      }
      return;
    }
    if let Some(track) = self.music.track.as_mut() {
      track.mix.enabled = !self.tape.enabled || !track.mix.enabled;
      self.tape.enabled = true;
      self.music.error = None;
      self.focus_player(window, cx);
      self.sync_music(cx);
      cx.notify();
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn master_mute_applies_to_both_tracks_and_solo_only_applies_with_music() {
    let mut mix = Mix::default();
    assert_eq!(mix.levels(true, false), (false, 25));
    assert_eq!(mix.levels(true, true), (true, 0));
    mix.solo = true;
    assert_eq!(mix.levels(true, false), (true, 25));
    assert_eq!(mix.levels(false, false), (false, 0));
    mix.enabled = false;
    assert_eq!(mix.levels(true, false), (false, 0));
    assert_eq!(mix.levels(false, true), (true, 0));
  }
}
