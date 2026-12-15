use super::*;
use std::path::Path;

const CANCELLED: &str = "Music loading canceled.";

// Only the decoded data crosses threads. Each edit owns its player, mix,
// start gate and marker controls even when the two files are identical.
#[derive(Clone)]
pub(in crate::review) struct Analysis {
  pub(in crate::review) duration_ms: u64,
  pub(in crate::review) peaks: Arc<Peaks>,
  hits: Arc<[u64]>,
}

impl Analysis {
  pub(in crate::review) fn read(path: &Path, cancelled: &AtomicBool) -> Result<Self, String> {
    if cancelled.load(Ordering::Relaxed) {
      return Err(CANCELLED.into());
    }
    let mut builder = None;
    let mut detector = attacks::Detector::default();
    let duration_ms = media::read_music(path, |duration, samples| {
      if cancelled.load(Ordering::Relaxed) {
        return false;
      }
      detector.push(&samples);
      builder
        .get_or_insert_with(|| Builder::new(0..duration))
        .push(samples);
      true
    })?;
    // A canceled decoder still reports the full file duration.
    if cancelled.load(Ordering::Relaxed) {
      return Err(CANCELLED.into());
    }
    let peaks = builder
      .ok_or("The music file has no audio samples.")?
      .finish();
    Ok(Self {
      duration_ms,
      peaks: Arc::new(peaks),
      hits: detector.finish().into(),
    })
  }

  pub(super) fn open(self, settings: MusicSettings, offscreen: bool) -> Result<Track, String> {
    let (duration, player) = MusicPlayer::open(&settings.path, offscreen)?;
    let duration_ms = self.duration_ms.min(duration);
    settings.clip.validate(Some(duration_ms))?;
    settings.volume_keys.validate(duration_ms)?;
    Ok(Track {
      mix: settings.mix(),
      curve: settings.volume_keys,
      path: settings.path,
      player,
      placement: Placement {
        start_ms: settings.start_ms,
        duration_ms,
        clip: settings.clip,
      },
      peaks: self.peaks,
      hits: hits::Hits::new(self.hits),
      running: false,
      needs_prime: true,
      gate: Default::default(),
      volume: 0.,
    })
  }
}

struct PreparedTrack {
  settings: MusicSettings,
  analysis: Analysis,
}

pub(in crate::review) struct PreparedPair([Option<PreparedTrack>; 2]);

impl PreparedPair {
  pub(in crate::review) fn prepare(
    settings: [Option<MusicSettings>; 2],
    cancelled: &AtomicBool,
  ) -> Result<Self, String> {
    Self::prepare_with(settings, cancelled, Analysis::read)
  }

  fn prepare_with(
    settings: [Option<MusicSettings>; 2],
    cancelled: &AtomicBool,
    mut read: impl FnMut(&Path, &AtomicBool) -> Result<Analysis, String>,
  ) -> Result<Self, String> {
    let mut tracks: [Option<PreparedTrack>; 2] = [None, None];
    for (i, saved) in settings.into_iter().enumerate() {
      if cancelled.load(Ordering::Relaxed) {
        return Err(CANCELLED.into());
      }
      let Some(settings) = saved else { continue };
      let side = ["A", "B"][i];
      let failed = |reason| format!("Could not read music for {side}. {reason}");
      settings.validate().map_err(failed)?;
      let analysis = match &tracks[0] {
        Some(first) if first.settings.path == settings.path => first.analysis.clone(),
        _ => read(&settings.path, cancelled).map_err(failed)?,
      };
      tracks[i] = Some(PreparedTrack { settings, analysis });
    }
    Ok(Self(tracks))
  }

  // Called on the viewer thread. If B fails, A is dropped before either
  // player can replace the current soundtrack.
  pub(in crate::review) fn open(self, offscreen: bool) -> Result<[Music; 2], String> {
    let mut music = [Music::default(), Music::default()];
    for (i, prepared) in self.0.into_iter().enumerate() {
      if let Some(track) = prepared {
        let side = ["A", "B"][i];
        let opened = track
          .analysis
          .open(track.settings, offscreen)
          .map_err(|error| format!("Could not open music for {side}. {error}"))?;
        music[i].track = Some(opened);
      }
    }
    Ok(music)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn saved(file: &str) -> MusicSettings {
    MusicSettings::snapshot(std::path::absolute(file).unwrap(), -80, Mix::default())
  }

  fn analysis() -> Analysis {
    Analysis {
      duration_ms: 1000,
      peaks: Arc::new(Builder::new(0..1000).finish()),
      hits: Arc::from([500]),
    }
  }

  #[test]
  fn same_file_shares_analysis_and_keeps_both_mixes() {
    let first = saved("song.wav");
    let second = MusicSettings {
      enabled: false,
      solo: true,
      start_ms: 200,
      level: 70,
      ..first.clone()
    };
    let mut reads = 0;
    let pair = PreparedPair::prepare_with(
      [Some(first.clone()), Some(second.clone())],
      &AtomicBool::new(false),
      |_, _| {
        reads += 1;
        Ok(analysis())
      },
    )
    .unwrap();
    let [Some(a), Some(b)] = pair.0 else {
      panic!("Both tracks must be prepared");
    };
    assert_eq!(reads, 1);
    assert_eq!(a.settings, first);
    assert_eq!(b.settings, second);
    assert!(Arc::ptr_eq(&a.analysis.peaks, &b.analysis.peaks));
    assert!(Arc::ptr_eq(&a.analysis.hits, &b.analysis.hits));
  }

  #[test]
  fn different_paths_report_the_failed_side_and_cancellation_skips_the_next_read() {
    let pair = [Some(saved("first.wav")), Some(saved("second.wav"))];
    let cancelled = AtomicBool::new(false);
    let result = PreparedPair::prepare_with(pair.clone(), &cancelled, |path, _| {
      if path.ends_with("first.wav") {
        Ok(analysis())
      } else {
        Err("Unavailable.".into())
      }
    });
    assert_eq!(
      result.err().as_deref(),
      Some("Could not read music for B. Unavailable.")
    );
    let result = PreparedPair::prepare_with(pair, &cancelled, |path, token| {
      assert!(path.ends_with("first.wav"));
      token.store(true, Ordering::Relaxed);
      Ok(analysis())
    });
    assert_eq!(result.err().as_deref(), Some(CANCELLED));
  }

  #[test]
  fn absent_tracks_need_no_player() {
    let pair = PreparedPair::prepare([None, None], &AtomicBool::new(false)).unwrap();
    for music in pair.open(true).unwrap() {
      assert_eq!(music.settings().unwrap(), None);
    }
  }
}
