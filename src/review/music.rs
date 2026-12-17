mod agent;
mod attacks;
mod clip;
mod drag;
mod envelope;
mod handles;
mod hits;
mod lane;
mod placement;
mod prepare;
mod timing;
mod view;
mod volume;

use super::*;
use crate::fades::{FadeCurve, FadeEdge};
use crate::library::inputs::same_music_source;
use crate::media::MusicPlayer;
use crate::soundtrack::{AudioClip, Region, VolumeCurve, VolumeKey};
pub(super) use drag::Drag;
use handles::Handle;
pub(super) use placement::{SourceUse, aligned_start};
pub(super) use prepare::{Analysis, PreparedPair};
use std::sync::{
  Arc,
  atomic::{AtomicBool, Ordering},
};
use timing::{Action, Placement};
use waveforms::{Builder, Peaks};

const MISSING_MUSIC: &str = "Saved music unavailable. Choose a replacement or remove the track.";
const LILAC: u32 = 0xd4baff;
const MAX_DISTANCE_MS: u64 = 350;
pub(super) const DEFAULT_LEVEL: u8 = 25;

pub(super) fn offset_label(start: i64) -> String {
  let sign = match start.cmp(&0) {
    std::cmp::Ordering::Less => "−",
    std::cmp::Ordering::Greater => "+",
    std::cmp::Ordering::Equal => "",
  };
  format!("{sign}{}", format_time(start.unsigned_abs()))
}

// Only explicit local edits store a file path. The master mute and playback
// position belong to the viewer and stay out of the saved mix.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MusicSettings {
  pub(super) path: PathBuf,
  pub(super) start_ms: i64,
  #[serde(default, skip_serializing_if = "AudioClip::is_default")]
  pub(super) clip: AudioClip,
  #[serde(default, skip_serializing_if = "VolumeCurve::is_empty")]
  pub(super) volume_keys: VolumeCurve,
  pub(super) level: u8,
  pub(super) enabled: bool,
  pub(super) solo: bool,
}

impl MusicSettings {
  fn snapshot(path: PathBuf, start_ms: i64, mix: Mix) -> Self {
    Self {
      path,
      start_ms,
      clip: AudioClip::default(),
      volume_keys: VolumeCurve::default(),
      level: mix.level,
      enabled: mix.enabled,
      solo: mix.solo,
    }
  }

  pub(super) fn validate(&self) -> Result<(), String> {
    // A valid reference may point to an offline volume. Check its shape
    // without requiring the file to be available when reading the edit.
    if !self.path.is_absolute()
      || self.path.file_name().is_none()
      || self.path.to_str().is_none_or(|path| path.contains('\0'))
    {
      return Err("The edit needs an absolute music file path.".into());
    }
    self.validate_mix()
  }

  pub(super) fn validate_mix(&self) -> Result<(), String> {
    if self.level > 100 || self.start_ms == i64::MIN {
      return Err("The music level or offset is invalid.".into());
    }
    self.clip.validate(None)?;
    self.volume_keys.validate(i64::MAX as u64)
  }

  fn mix(&self) -> Mix {
    Mix {
      enabled: self.enabled,
      solo: self.solo,
      level: self.level,
    }
  }
}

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
      level: DEFAULT_LEVEL,
    }
  }
}

impl Mix {
  fn solo_active(self) -> bool {
    self.enabled && self.solo
  }

  fn set_solo(&mut self, solo: bool) {
    self.solo = solo;
    self.enabled |= solo;
  }

  fn levels(self, tape: bool, muted: bool) -> (bool, u8) {
    let active = tape && self.enabled;
    (
      muted || (tape && self.solo_active()),
      if active && !muted { self.level } else { 0 },
    )
  }
}

struct Track {
  path: PathBuf,
  player: Option<MusicPlayer>,
  peaks: Arc<Peaks>,
  hits: hits::Hits,
  placement: Placement,
  curve: VolumeCurve,
  running: bool,
  needs_prime: bool,
  gate: timing::StartGate,
  volume: f32,
  mix: Mix,
}

impl Track {
  fn settings(&self) -> MusicSettings {
    MusicSettings {
      clip: self.placement.clip,
      volume_keys: self.curve.clone(),
      ..MusicSettings::snapshot(self.path.clone(), self.placement.start_ms, self.mix)
    }
  }

  fn update(&mut self, target: Option<u64>, volume: u8, duration: u64) -> bool {
    let Some(player) = &self.player else {
      return true;
    };
    let tape_ms = target.filter(|_| self.mix.enabled);
    let ready = self.gate.ready(tape_ms, self.running);
    // Start the audio device silently on the first play request, while
    // the picture is still preparing. Opening a file stays silent.
    if self.needs_prime && tape_ms.is_some() {
      self.needs_prime = false;
      if player.play() {
        player.pause();
      }
    }
    let region = self.placement.region(duration);
    let target = tape_ms.and_then(|position| region?.source_at(position));
    if !ready || (target.is_none() && !self.running) {
      return true;
    }
    let volume = region.zip(tape_ms).map_or(0., |(r, t)| {
      r.levels(&self.curve, volume, t as f64).1 as f32
    });
    if self.volume != volume {
      player.set_volume(volume);
      self.volume = volume;
    }
    let action = timing::action(
      target,
      player.position_ms(),
      player.playing(),
      self.running,
      self.placement.retained().end,
    );
    self.running = target.is_some();
    match action {
      Action::Start(ms) => {
        player.seek(ms);
        if !player.play() {
          self.mix.enabled = false;
          self.running = false;
          return false;
        }
      }
      Action::Seek(ms) => player.seek(ms),
      Action::Pause => player.pause(),
      Action::Hold => {}
    }
    true
  }
}

#[derive(Default)]
pub(super) struct Music {
  track: Option<Track>,
  // Retain the intended placement and mix through failed or canceled reads.
  unresolved: Option<MusicSettings>,
  loading: Option<Pending>,
  error: Option<String>,
}

impl Music {
  pub(super) fn region(&self, duration: u64) -> Option<Region> {
    self.track.as_ref()?.placement.region(duration)
  }

  pub(super) fn from_asset(
    analysis: Analysis,
    path: PathBuf,
    start_ms: i64,
    level: u8,
    tape_duration: u64,
    offscreen: bool,
  ) -> Result<Self, String> {
    let settings = MusicSettings::snapshot(
      path,
      start_ms,
      Mix {
        level,
        ..Mix::default()
      },
    );
    settings.validate()?;
    let track = analysis.open(settings, offscreen)?;
    track.placement.at_start(start_ms, tape_duration)?;
    Ok(Self {
      track: Some(track),
      ..Self::default()
    })
  }

  pub(super) fn settings(&self) -> Result<Option<MusicSettings>, String> {
    if self.loading() {
      return Err("Wait for music to finish loading before saving.".into());
    }
    if self.unresolved.is_some() {
      return Err(MISSING_MUSIC.into());
    }
    let Some(track) = &self.track else {
      return Ok(None);
    };
    let settings = track.settings();
    settings.validate()?;
    Ok(Some(settings))
  }

  // A missing file is still a reference that the editor must be able to
  // restore after a remove or a relink. Keep it out of public responses.
  pub(super) fn history_settings(&self) -> Option<MusicSettings> {
    self
      .track
      .as_ref()
      .map(Track::settings)
      .or_else(|| self.unresolved.clone())
  }

  pub(super) fn loading(&self) -> bool {
    self.loading.is_some()
  }

  pub(super) fn changed_since(&self, baseline: Option<&MusicSettings>) -> bool {
    if self.loading() {
      return !self.restoring(baseline);
    }
    match self.settings() {
      Ok(current) => current.as_ref() != baseline,
      Err(_) => self.unresolved.as_ref() != baseline,
    }
  }

  // A baseline restore is safe to abandon. A replacement belongs to the draft.
  pub(super) fn restoring(&self, baseline: Option<&MusicSettings>) -> bool {
    self.loading()
      && self.track.is_none()
      && self.unresolved.is_some()
      && self.unresolved.as_ref() == baseline
  }

  pub(super) fn ready_to_save(&self) -> bool {
    !self.loading() && self.unresolved.is_none()
  }

  fn begin_request(&mut self) -> Arc<AtomicBool> {
    let token = Arc::new(AtomicBool::new(false));
    self.loading = Some(Pending(token.clone()));
    token
  }

  fn finish_request(&mut self, token: &Arc<AtomicBool>) -> bool {
    // A superseded request cannot update a newer selection.
    self
      .loading
      .take_if(|pending| Arc::ptr_eq(&pending.0, token))
      .is_some()
  }

  fn controls(&self) -> (i64, Mix) {
    if let Some(track) = &self.track {
      (track.placement.start_ms, track.mix)
    } else if let Some(saved) = &self.unresolved {
      (saved.start_ms, saved.mix())
    } else {
      (0, Mix::default())
    }
  }

  pub(super) fn fader(&self) -> Option<mixer::MusicFader> {
    let mix = self.track.as_ref()?.mix;
    Some(mixer::MusicFader {
      level: mix.level,
      enabled: mix.enabled,
      solo: mix.solo,
    })
  }

  pub(super) fn monitor_levels(&self, tape: bool, muted: bool) -> (bool, u8) {
    self
      .track
      .as_ref()
      .map_or((muted, 0), |track| track.mix.levels(tape, muted))
  }

  pub(super) fn handoff_delay(&self, tape_ms: u64) -> Option<u64> {
    let track = self.track.as_ref()?;
    let player = track.player.as_ref()?;
    if !track.running || !player.playing() {
      return None;
    }
    let target = track.placement.source_at(tape_ms)?;
    let actual = player.position_ms();
    (actual.abs_diff(target) <= 160).then(|| actual.saturating_sub(target))
  }

  pub(super) fn pause(&mut self) {
    if let Some(track) = self.track.as_mut() {
      track.gate = Default::default();
      if !track.running {
        return;
      }
      if let Some(player) = &track.player {
        player.pause();
      }
      track.running = false;
    }
  }
}

impl Review {
  pub(super) fn restore_music(&mut self, settings: Option<MusicSettings>, cx: &mut Context<Self>) {
    self.restore_tab_music(None, settings, cx);
  }

  pub(super) fn tab_music_mut(&mut self, parked: Option<&str>) -> &mut Music {
    match parked {
      Some(id) => &mut self.tabs.get_mut(id).expect("resolved sequence").music,
      None => &mut self.music,
    }
  }

  pub(super) fn revisit_music(
    &mut self,
    parked: Option<&str>,
    saved: Option<MusicSettings>,
    cx: &mut Context<Self>,
  ) {
    if parked.is_none() {
      self.drafts.clear_copy();
    }
    // Reuse the analyzed audio for level and timing changes. A track
    // replacement can decode in the background without reloading V1.
    let music = self.tab_music_mut(parked);
    if let (Some(settings), Some(track)) = (&saved, music.track.as_mut())
      && settings.path == track.path
    {
      let next = Placement {
        start_ms: settings.start_ms,
        clip: settings.clip,
        ..track.placement
      };
      let moved = track.placement != next;
      track.set_placement(next);
      track.curve = settings.volume_keys.clone();
      track.mix = settings.mix();
      music.error = None;
      if moved {
        music.pause();
      }
      if parked.is_none() {
        self.sync_music(cx);
      }
      cx.notify();
    } else {
      self.restore_tab_music(parked, saved, cx);
    }
  }

  pub(super) fn restore_tab_music(
    &mut self,
    parked: Option<&str>,
    settings: Option<MusicSettings>,
    cx: &mut Context<Self>,
  ) {
    *self.tab_music_mut(parked) = Music {
      unresolved: settings.clone(),
      ..Music::default()
    };
    if parked.is_none() {
      self.sync_music(cx);
    }
    if let Some(saved) = settings {
      match saved.validate() {
        Ok(()) => self.read_tab_music(parked, saved.path, false, cx),
        Err(error) => self.tab_music_mut(parked).error = Some(error),
      }
    }
    cx.notify();
  }

  pub(crate) fn start_with_music(&mut self, path: PathBuf, cx: &mut Context<Self>) {
    self.load_tab_music(None, path, cx);
  }

  pub(super) fn any_music_loading(&self) -> bool {
    self.music.loading()
      || self.tabs.values().any(|tab| tab.music.loading())
      || self.parked_heads().any(|(_, tab)| tab.music.loading())
  }

  // A picker or decoder can finish after the reviewer has changed tabs.
  // Follow the unique token, even if the same song is open in both tabs.
  fn with_music_owner(
    &mut self,
    token: &Arc<AtomicBool>,
    cx: &mut Context<Self>,
    finish: impl FnOnce(&mut Self, Option<&str>, &mut Context<Self>),
  ) {
    let owns = |music: &Music| {
      music
        .loading
        .as_ref()
        .is_some_and(|p| Arc::ptr_eq(&p.0, token))
    };
    if owns(&self.music) {
      finish(self, None, cx);
      return;
    }
    if let Some(id) = self
      .tabs
      .iter()
      .find_map(|(id, tab)| owns(&tab.music).then(|| id.clone()))
    {
      finish(self, Some(&id), cx);
      return;
    }
    let hidden = self
      .parked_heads()
      .find_map(|(id, tab)| owns(&tab.music).then(|| id.to_owned()));
    if let Some(id) = hidden {
      self.with_working_tab(Some(&id), cx, |view, cx| finish(view, Some(&id), cx));
    }
  }

  pub(super) fn load_tab_music(
    &mut self,
    parked: Option<&str>,
    path: PathBuf,
    cx: &mut Context<Self>,
  ) {
    self.read_tab_music(parked, path, true, cx);
  }

  fn read_tab_music(
    &mut self,
    parked: Option<&str>,
    path: PathBuf,
    replacing: bool,
    cx: &mut Context<Self>,
  ) {
    if let Some(id) = parked {
      self.tabs.get_mut(id).unwrap().tape.enabled = true;
    } else {
      self.tape.enabled = true;
    }
    let music = self.tab_music_mut(parked);
    let Ok(path) = std::path::absolute(path) else {
      music.loading = None;
      music.error = Some("Could not resolve the music file path.".into());
      cx.notify();
      return;
    };
    let token = music.begin_request();
    let cancelled = token.clone();
    music.error = None;
    let file = path.clone();
    let read = cx.background_spawn(async move { prepare::Analysis::read(&file, &cancelled) });
    cx.spawn(async move |view, cx| {
      let decoded = read.await;
      let _ = view.update(cx, |view, cx| {
        view.with_music_owner(&token, cx, |view, owner, cx| {
          let offscreen = view.offscreen;
          let music = view.tab_music_mut(owner);
          if !music.finish_request(&token) {
            return;
          }
          let track = decoded.and_then(|analysis| {
            let (start_ms, mix) = music.controls();
            let mut settings = MusicSettings::snapshot(path, start_ms, mix);
            // Restoring a saved track or relinking missing media retains its
            // source selection. A new song gets its own untrimmed source.
            if let Some(old) = music.history_settings()
              && (!replacing
                || music.unresolved.is_some()
                || same_music_source(&old.path, &settings.path))
            {
              settings.clip = old.clip;
              settings.volume_keys = old.volume_keys;
            }
            analysis.open(settings, offscreen)
          });
          match track {
            Ok(track) => {
              let before = music.history_settings();
              music.track = Some(track);
              music.unresolved = None;
              if replacing {
                view.remember_music(owner, before, cx);
              }
            }
            Err(_) if music.unresolved.is_some() => {
              music.error = Some(MISSING_MUSIC.into());
            }
            Err(message) => music.error = Some(message),
          }
          if owner.is_none() {
            view.sync_music(cx);
          }
          // Publish any edit waiting on this tab's track before reporting
          // a settled viewer to the agent.
          view.flush_history(cx);
          cx.notify();
        });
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
    self.pause_monitor(cx);
    if let Ok(player) = &mut self.player {
      player.pause();
    }
    self.refresh_player(cx);
    let token = self.music.begin_request();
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
        view.with_music_owner(&token, cx, |view, owner, cx| {
          if !view.tab_music_mut(owner).finish_request(&token) || folder != view.clips_dir {
            return;
          }
          match result {
            Ok(Ok(Some(paths))) => {
              if let Some(path) = paths.into_iter().next() {
                view.load_tab_music(owner, path, cx);
              }
            }
            Ok(Err(_)) => {
              view.tab_music_mut(owner).error =
                Some("Could not open the audio file picker.".into());
            }
            _ => {}
          }
          cx.notify();
        });
      });
    })
    .detach();
  }

  pub(super) fn sync_music(&mut self, cx: &mut Context<Self>) {
    if self.sync_monitor_audio() {
      self.music.pause();
      return;
    }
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
    let silent = self.muted;
    let duration = self.tape_duration();
    let mut mute_source = silent;
    if let Some(track) = self.music.track.as_mut() {
      let (muted, volume) = track.mix.levels(enabled, silent);
      if track.update(target, volume, duration) {
        mute_source = muted;
      } else if self.comparing_versions() {
        // Never let a failed soundtrack leave the reviewer auditioning a
        // different mix under a saved version's name.
        self.return_to_review(cx);
        self.drafts.error =
          Some("Music stopped during A/B playback. Check the track and try again.".into());
        return;
      } else {
        self.music.error = Some("Music stopped. Press M to try again.".into());
        cx.notify();
      }
    }
    if let Ok(player) = &mut self.player {
      player.set_muted(mute_source);
    }
  }

  /// Publish a human edit on release, before a watcher can observe the
  /// committed mix with the previous revision. Agent writes record their
  /// operation and actor in the dispatcher instead.
  fn record_music_input(&mut self, before: Option<MusicSettings>, cx: &mut Context<Self>) {
    self.remember_music(None, before, cx);
    self.flush_history(cx);
  }

  pub(super) fn music_key(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
    if self.tape.dragging() || self.scrub.is_some() {
      return;
    }
    if replace || self.music.track.is_none() {
      if !self.music.loading() {
        self.choose_music(window, cx);
      }
      return;
    }
    let before = self.music.history_settings();
    if let Some(track) = self.music.track.as_mut() {
      track.mix.enabled = !self.tape.enabled || !track.mix.enabled;
      self.tape.enabled = true;
      self.music.error = None;
      self.record_music_input(before, cx);
      self.focus_player(window, cx);
      self.sync_music(cx);
      cx.notify();
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn saved() -> MusicSettings {
    MusicSettings {
      path: std::path::absolute("reference.wav").unwrap(),
      start_ms: -725,
      clip: AudioClip::default(),
      volume_keys: VolumeCurve::default(),
      level: 65,
      enabled: false,
      solo: true,
    }
  }

  #[test]
  fn local_music_round_trips_the_offset_and_mix_without_viewer_state() {
    let original = saved();
    let mut json = serde_json::to_value(&original).unwrap();
    assert_eq!(json.as_object().unwrap().len(), 5);
    let decoded: MusicSettings = serde_json::from_value(json.clone()).unwrap();
    decoded.validate().unwrap();
    assert_eq!(decoded, original);
    json["muted"] = serde_json::Value::Bool(true);
    assert!(serde_json::from_value::<MusicSettings>(json).is_err());
  }

  #[test]
  fn saved_music_checks_paths_levels_and_offsets_without_opening_files() {
    for settings in [
      MusicSettings {
        path: "relative.wav".into(),
        ..saved()
      },
      MusicSettings {
        path: std::path::absolute("broken\0file.wav").unwrap(),
        ..saved()
      },
      MusicSettings {
        level: 101,
        ..saved()
      },
      MusicSettings {
        start_ms: i64::MIN,
        ..saved()
      },
    ] {
      assert!(settings.validate().is_err());
    }
    MusicSettings {
      start_ms: 750,
      level: 100,
      ..saved()
    }
    .validate()
    .unwrap();
  }

  #[test]
  fn canceling_a_restore_keeps_the_reference_until_relink_or_explicit_removal() {
    let mut music = Music {
      unresolved: Some(saved()),
      ..Music::default()
    };
    let token = music.begin_request();
    assert!(music.restoring(Some(&saved())));
    assert!(!music.restoring(None));
    assert!(!music.ready_to_save());
    assert!(music.settings().is_err());
    music.loading = None;
    assert!(token.load(Ordering::Relaxed));
    assert!(!music.loading());
    assert!(!music.ready_to_save());
    assert_eq!(music.settings().unwrap_err(), MISSING_MUSIC);
    let (start, mix) = music.controls();
    let path = std::path::absolute("replacement.wav").unwrap();
    let replacement = MusicSettings::snapshot(path.clone(), start, mix);
    assert_eq!(replacement, MusicSettings { path, ..saved() });
    music = Music::default();
    assert!(music.ready_to_save());
    assert_eq!(music.settings().unwrap(), None);
  }

  #[test]
  fn old_reads_cannot_finish_a_replacement_or_another_edit() {
    let mut music = Music::default();
    let old = music.begin_request();
    let current = music.begin_request();
    assert!(old.load(Ordering::Relaxed));
    assert!(!music.finish_request(&old));
    let mut other = Music::default();
    let unrelated = other.begin_request();
    assert!(!other.finish_request(&current));
    assert!(other.loading());
    assert!(music.finish_request(&current));
    assert!(!music.loading());
    drop(other);
    assert!(unrelated.load(Ordering::Relaxed));
  }

  #[test]
  fn solo_uses_the_visible_state_when_reenabling_a_disabled_track() {
    let mut mix = Mix {
      enabled: false,
      solo: true,
      level: 55,
    };
    assert!(!mix.solo_active());
    mix.set_solo(!mix.solo_active());
    assert_eq!(mix.levels(true, false), (true, 55));
    mix.set_solo(!mix.solo_active());
    assert_eq!(mix.levels(true, false), (false, 55));
    assert_eq!(Music::default().monitor_levels(true, false), (false, 0));
  }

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
