use super::*;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{num::NonZeroUsize, path::Path};

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Command {
  State {},
  Tracks {},
  Load {
    number: NonZeroUsize,
  },
  Set(Changes),
  Place(placement::Request),
  Clip(clip::Patch),
  Volume(volume::Patch),
  Keys {
    #[serde(default)]
    offset: usize,
    limit: Option<usize>,
  },
  Sample {
    tape_ms: u64,
  },
  Hits {
    #[serde(default)]
    offset: usize,
    limit: Option<usize>,
  },
  Align {},
  Undo {},
  Remove {},
}

enum Edit {
  Placement(Placement),
  Volume(VolumeCurve),
}

fn tracks(paths: &[PathBuf]) -> Value {
  let entries: Vec<_> = paths
    .iter()
    .enumerate()
    .map(|(index, path)| {
      json!({
        "number": index + 1,
        "file_name": path.file_name().unwrap_or_default().to_string_lossy(),
      })
    })
    .collect();
  json!({"tracks": entries})
}

// Two registered songs can have the same filename. Select by position and
// retain the full path only inside the viewer.
fn registered_path(paths: &[PathBuf], number: NonZeroUsize) -> Result<PathBuf, String> {
  paths
    .get(number.get() - 1)
    .cloned()
    .ok_or_else(|| "Unknown music track number.".into())
}

fn track_number(paths: &[PathBuf], current: &Path) -> Option<usize> {
  paths
    .iter()
    .position(|path| same_music_source(path, current))
    .map(|index| index + 1)
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Changes {
  start_ms: Option<i64>,
  level: Option<u8>,
  enabled: Option<bool>,
  solo: Option<bool>,
  show_hits: Option<bool>,
}

fn parse(mut args: Value) -> Result<Command, String> {
  let fields = args.as_object_mut().ok_or("Expected a music command.")?;
  if fields.remove("op").as_ref().and_then(Value::as_str) != Some("music") {
    return Err("Expected a music command.".into());
  }
  if fields.is_empty() {
    return Ok(Command::State {});
  }
  fn contains_null(value: &Value) -> bool {
    match value {
      Value::Object(fields) => fields.values().any(contains_null),
      Value::Array(entries) => entries.iter().any(contains_null),
      value => value.is_null(),
    }
  }
  if fields.values().any(contains_null) {
    return Err("Omit unused music fields instead of sending null.".into());
  }
  serde_json::from_value(args).map_err(|_| "Invalid music action or fields.".into())
}

impl Changes {
  // Work on copies so an invalid offset cannot partially change the mix.
  fn check(
    &self,
    mut mix: Mix,
    mut placement: Placement,
    duration: u64,
  ) -> Result<(Mix, Placement), String> {
    if self.start_ms.is_none()
      && self.level.is_none()
      && self.enabled.is_none()
      && self.solo.is_none()
      && self.show_hits.is_none()
    {
      return Err("Supply at least one music setting.".into());
    }
    if let Some(level) = self.level {
      if level > 100 {
        return Err("Music level must be between 0 and 100.".into());
      }
      mix.level = level;
    }
    if let Some(solo) = self.solo {
      if solo && self.enabled == Some(false) {
        return Err("Solo requires enabled music.".into());
      }
      mix.set_solo(solo);
    }
    if let Some(enabled) = self.enabled {
      mix.enabled = enabled;
    }
    if let Some(ms) = self.start_ms {
      placement = placement.at_start(ms, duration)?;
    }
    Ok((mix, placement))
  }
}

fn hit_page(
  times: &[u64],
  placement: Placement,
  duration: u64,
  offset: usize,
  limit: usize,
) -> Result<Value, String> {
  if !(1..=500).contains(&limit) || offset > times.len() {
    return Err("Use a valid hit offset and a limit between 1 and 500.".into());
  }
  let end = offset.saturating_add(limit).min(times.len());
  let hits: Vec<_> = times[offset..end]
    .iter()
    .map(|&source_ms| {
      let tape_ms = source_ms
        .checked_add_signed(placement.start_ms)
        .filter(|&ms| ms < duration && placement.retained().contains(&source_ms));
      json!({ "source_ms": source_ms, "tape_ms": tape_ms })
    })
    .collect();
  Ok(json!({
    "hits": hits,
    "total": times.len(),
    "next_offset": (end < times.len()).then_some(end),
  }))
}

// The UI uses a toggle. Keep the API directional, even on repeated requests.
fn align(
  hits: &mut hits::Hits,
  placement: &mut Placement,
  join: u64,
  duration: u64,
  undo: bool,
) -> Result<(), String> {
  if !hits.visible {
    return Err("Show music hits before adjusting alignment.".into());
  }
  if undo {
    if !hits.can_restore(join) {
      return Err("There is no music alignment to undo at this cut.".into());
    }
  } else {
    let offset = hits
      .offset(*placement, join, duration)
      .ok_or("No nearby music hit at this cut.")?;
    if offset == 0 {
      return Ok(());
    }
    if hits.can_restore(join) {
      return Err("Undo the previous alignment at this cut first.".into());
    }
  }
  hits.align(placement, join, duration);
  Ok(())
}

impl Review {
  pub(in crate::review) fn agent_music_state(&self) -> Value {
    self.music_state_for(None)
  }

  fn music_state_for(&self, parked: Option<&str>) -> Value {
    // Project only the controls. Never serialize the stored track settings.
    let target = self.edit_view(parked);
    let music = target.music;
    let track = music.track.as_ref();
    let join = parked.is_none().then(|| self.comparison_join()).flatten();
    let (start_ms, mix) = music.controls();
    let mixer = target.tape.recipe.mixer;
    let (source_muted, output_level) =
      music.monitor_levels(target.tape.enabled, self.muted || mixer.main.muted);
    let referenced = track.is_some() || music.unresolved.is_some();
    let curve = track
      .map(|t| &t.curve)
      .or_else(|| music.unresolved.as_ref().map(|m| &m.volume_keys));
    let duration = target.tape.duration();
    json!({
      "attached": track.is_some(),
      "file_name": track.and_then(|t| t.path.file_name()?.to_str()),
      "number": track.and_then(|t| track_number(&self.agent_tracks, &t.path)),
      "loading": music.loading(),
      "missing": music.unresolved.is_some() && !music.loading(),
      "failed": music.error.is_some(),
      "read_only": parked.is_none() && self.comparing_versions(),
      "tape_enabled": target.tape.enabled,
      "master_muted": self.muted,
      "source_muted": source_muted || mixer.a1.muted,
      "output_level": output_level,
      "duration_ms": track.map(|t| t.placement.duration_ms),
      "start_ms": referenced.then_some(start_ms),
      "clip": track.map(|t| t.placement.clip).or_else(|| music.unresolved.as_ref().map(|m| m.clip)),
      "region": music.region(duration),
      "volume_key_count":curve.map_or(0, |v| v.keys().len()),
      "volume_id":curve.filter(|v| !v.is_empty()).map(control::fingerprint),
      "drag": target.tape.music_drag.as_ref().map(Drag::state),
      "level": referenced.then_some(mix.level),
      "enabled": referenced.then_some(mix.enabled),
      "solo": referenced.then_some(mix.solo),
      "show_hits": track.is_some_and(|t| t.hits.visible),
      "hit_count": track.map_or(0, |t| t.hits.times.len()),
      "cut_ms": join,
      "cut_offset_ms": track.and_then(|t| t.hits.offset(t.placement, join?, duration)),
      "can_undo": track.is_some_and(|t| join.is_some_and(|ms| t.hits.can_restore(ms))),
    })
  }

  pub(in crate::review) fn agent_music(
    &mut self,
    parked: Option<&str>,
    args: Value,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<Value, String> {
    let command = parse(args)?;
    if matches!(command, Command::State {}) {
      return Ok(self.music_state_for(parked));
    }
    if matches!(command, Command::Tracks {}) {
      return Ok(tracks(&self.agent_tracks));
    }
    let target = self.edit_view(parked);
    if target.music.loading() {
      return Err("Wait for music to finish loading.".into());
    }
    let duration = target.tape.duration();
    if let Command::Sample { tape_ms } = command {
      if tape_ms >= duration {
        return Err("Sample a time inside the timeline.".into());
      }
      let track = target
        .music
        .track
        .as_ref()
        .ok_or("No music track is loaded.")?;
      let region = track.placement.region(duration);
      let (_, level) = track.mix.levels(target.tape.enabled, false);
      let (gain, output) =
        region.map_or((0., 0.), |r| r.levels(&track.curve, level, tape_ms as f64));
      return Ok(json!({
        "tape_ms":tape_ms, "source_ms":region.and_then(|r| r.source_at(tape_ms)),
        "gain":gain, "level_percent":output*100.,
      }));
    }
    if let Command::Keys { offset, limit } = command {
      let track = target
        .music
        .track
        .as_ref()
        .ok_or("No music track is loaded.")?;
      return volume::page(
        &track.curve,
        track.placement,
        duration,
        offset,
        limit.unwrap_or(100),
      );
    }
    if let Command::Hits { offset, limit } = command {
      let track = target
        .music
        .track
        .as_ref()
        .ok_or("No music track is loaded.")?;
      return hit_page(
        &track.hits.times,
        track.placement,
        duration,
        offset,
        limit.unwrap_or(100),
      );
    }
    if parked.is_none() && self.comparing_versions() {
      return Err("Saved version comparison is read-only.".into());
    }
    if matches!(
      command,
      Command::Clip(_) | Command::Place(_) | Command::Volume(_)
    ) && parked.is_none()
      && self.comparison.active()
    {
      return Err("Finish comparing the cut before editing the music clip.".into());
    }
    // Resolve before mutably borrowing the tab. The same plan is returned
    // for a dry run and a committed edit.
    let current = || {
      target
        .music
        .track
        .as_ref()
        .ok_or("No music track is loaded.")
    };
    let plan = match &command {
      Command::Place(request) => {
        if parked.is_none()
          && request.uses_playhead()
          && (self.transport_rate() != 0. || self.snapshot.seeking || self.tape.handoff_pending())
        {
          return Err("Pause on the target frame or specify a timeline position.".into());
        }
        let spot = request.plan(&target)?;
        if request.dry_run {
          return Ok(json!(spot));
        }
        Some((
          Edit::Placement(Placement {
            start_ms: spot.start_ms,
            ..current()?.placement
          }),
          json!(spot),
        ))
      }
      Command::Clip(request) => {
        let mut placement = current()?.placement;
        let edit = request.plan(placement, duration)?;
        if request.dry_run {
          return Ok(json!(edit));
        }
        placement.start_ms = edit.start_ms;
        placement.clip = edit.clip;
        Some((Edit::Placement(placement), json!(edit)))
      }
      Command::Volume(request) => {
        let track = current()?;
        let curve = request.plan(track, target.tape)?;
        let data = json!({"keys":curve,"changed":curve!=track.curve});
        if request.dry_run {
          return Ok(data);
        }
        Some((Edit::Volume(curve), data))
      }
      _ => None,
    };
    if parked.is_none()
      && (self.loading
        || self.drafts.busy()
        || self.tape.dragging()
        || self.scrub.is_some()
        || self.comparison.playing()
        || self.tape.order_exit_pending())
    {
      return Err("Wait for the current review action to finish.".into());
    }
    if let Command::Load { number } = command {
      let path = registered_path(&self.agent_tracks, number)?;
      if parked.is_some() {
        self.load_tab_music(parked, path, cx);
        return Ok(self.music_state_for(parked));
      }
      // Match the file picker's pause behavior, including a queued handoff.
      // Keep the active comparison anchored to its proposed join.
      if !self.comparison.active() {
        self.tape.stop_autoplay();
      }
      self.pause_monitor(cx);
      if let Ok(player) = &mut self.player {
        player.pause();
      }
      self.refresh_player(cx);
      self.drafts.clear_copy();
      self.start_with_music(path, cx);
      return Ok(self.music_state_for(parked));
    }
    let before = target.music.history_settings();
    if matches!(command, Command::Remove {}) {
      if !target.music.attached() && target.music.unresolved.is_none() {
        return Err("No music reference to remove.".into());
      }
      if parked.is_none() {
        self.drafts.clear_copy();
      }
      self.restore_tab_music(parked, None, cx);
      self.remember_music(parked, before, cx);
      return Ok(self.music_state_for(parked));
    }
    let join = parked.is_none().then(|| self.comparison_join()).flatten();
    let join = join.filter(|_| self.comparison.proposed().is_some());
    let mut enable_tape = false;
    let music = self.tab_music_mut(parked);
    let track = music.track.as_mut().ok_or("No music track is loaded.")?;
    let original = track.placement;
    let response = match (command, plan) {
      (_, Some((edit, data))) => {
        match edit {
          Edit::Placement(next) => track.set_placement(next),
          Edit::Volume(curve) => track.curve = curve,
        }
        Some(data)
      }
      (Command::Set(changes), _) => {
        let (mix, placement) = changes.check(track.mix, original, duration)?;
        track.mix = mix;
        track.set_placement(placement);
        if let Some(visible) = changes.show_hits {
          track.hits.visible = visible;
        }
        enable_tape = changes.enabled == Some(true) || changes.solo == Some(true);
        None
      }
      (op @ (Command::Align {} | Command::Undo {}), _) => {
        let join = join.ok_or("Open a cut in Compare and wait for both frames.")?;
        align(
          &mut track.hits,
          &mut track.placement,
          join,
          duration,
          matches!(op, Command::Undo {}),
        )?;
        None
      }
      _ => unreachable!(),
    };
    if track.placement != original {
      music.pause();
    }
    music.error = None;
    self.remember_music(parked, before, cx);
    if let Some(id) = parked {
      if enable_tape {
        self.tabs.get_mut(id).unwrap().tape.enabled = true;
      }
    } else {
      if enable_tape {
        self.tape.enabled = true;
      }
      self.drafts.clear_copy();
      self.focus_player(window, cx);
      self.sync_music(cx);
      cx.notify();
    }
    Ok(response.unwrap_or_else(|| self.music_state_for(parked)))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn placement() -> Placement {
    Placement {
      start_ms: 0,
      duration_ms: 1000,
      clip: Default::default(),
    }
  }

  #[test]
  fn registered_songs_use_numbers_and_only_disclose_the_filename() {
    let paths = [
      PathBuf::from("first").join("song.wav"),
      PathBuf::from("second").join("song.wav"),
    ];
    assert_eq!(
      tracks(&paths),
      json!({
        "tracks": [{"number":1,"file_name":"song.wav"},{"number":2,"file_name":"song.wav"}]
      })
    );
    let Command::Load { number } = parse(json!({"op":"music","action":"load","number":2})).unwrap()
    else {
      panic!()
    };
    let second = registered_path(&paths, number).unwrap();
    assert_eq!(second, paths[1]);
    assert_eq!(track_number(&paths, &second), Some(2));
    assert_eq!(track_number(&paths, Path::new("song.wav")), None);
    assert!(registered_path(&paths, NonZeroUsize::new(3).unwrap()).is_err());
    assert_eq!(tracks(&[]), json!({"tracks":[]}));
  }

  #[test]
  fn queries_and_actions_reject_unexpected_data() {
    assert!(matches!(
      parse(json!({"op":"music"})),
      Ok(Command::State {})
    ));
    assert!(matches!(
      parse(json!({"op":"music","action":"hits","limit":5})),
      Ok(Command::Hits {
        offset: 0,
        limit: Some(5)
      })
    ));
    for invalid in [
      json!({"action":"undo"}),
      json!({"op":"other","action":"remove"}),
      json!({"op":"music","action":"tracks","number":1}),
      json!({"op":"music","action":"load"}),
      json!({"op":"music","action":"load","number":0}),
      json!({"op":"music","action":"load","number":1.5}),
      json!({"op":"music","action":"load","number":1,"path":"track.wav"}),
      json!({"op":"music","action":"load","file_name":"song.wav"}),
      json!({"op":"music","action":"set","path":"track.wav"}),
      json!({"op":"music","action":"set","enabled":null}),
      json!({"op":"music","action":"set","start_ms":0.5}),
      json!({"op":"music","action":"remove","solo":true}),
      json!({"op":"music","action":"hits","offset":-1}),
    ] {
      assert!(parse(invalid).is_err());
    }
  }

  #[test]
  fn a_patch_requires_a_valid_mix_and_at_least_one_millisecond_of_overlap() {
    let request = json!({"op":"music","action":"set","start_ms":-999,"level":0,"solo":true});
    let Command::Set(changes) = parse(request).unwrap() else {
      panic!()
    };
    let old = Mix {
      enabled: false,
      ..Mix::default()
    };
    let (mix, result) = changes.check(old, placement(), 500).unwrap();
    assert!(mix.solo && mix.enabled);
    assert_eq!((mix.level, result.start_ms), (0, -999));
    for invalid in [
      Changes::default(),
      Changes {
        level: Some(101),
        ..Changes::default()
      },
      Changes {
        enabled: Some(false),
        solo: Some(true),
        ..Changes::default()
      },
      Changes {
        level: Some(20),
        start_ms: Some(-1000),
        ..Changes::default()
      },
      Changes {
        start_ms: Some(500),
        ..Changes::default()
      },
    ] {
      assert!(invalid.check(old, placement(), 500).is_err());
    }
  }

  #[test]
  fn hit_pages_preserve_source_time_and_exclude_clipped_tape_positions() {
    let times = [50, 100, 599, 600];
    let song = Placement {
      start_ms: -100,
      ..placement()
    };
    let page = |offset, limit| hit_page(&times, song, 500, offset, limit);
    assert_eq!(
      page(0, 2).unwrap(),
      json!({
        "hits": [{"source_ms":50,"tape_ms":null}, {"source_ms":100,"tape_ms":0}],
        "total":4,"next_offset":2
      })
    );
    assert_eq!(
      page(2, 500).unwrap(),
      json!({
        "hits": [{"source_ms":599,"tape_ms":499}, {"source_ms":600,"tape_ms":null}],
        "total":4,"next_offset":null
      })
    );
    assert!(page(0, 0).is_err());
    assert!(page(0, 501).is_err());
    assert!(page(usize::MAX, 1).is_err());
  }

  #[test]
  fn repeated_alignment_never_toggles_an_undo() {
    let mut hits = hits::Hits::new(vec![420]);
    let mut song = placement();
    for _ in 0..2 {
      align(&mut hits, &mut song, 500, 1000, false).unwrap();
      assert_eq!(song.start_ms, 80);
    }
    assert!(align(&mut hits, &mut song, 501, 1000, true).is_err());
    assert_eq!(song.start_ms, 80);
    align(&mut hits, &mut song, 500, 1000, true).unwrap();
    assert_eq!(song.start_ms, 0);
    assert!(align(&mut hits, &mut song, 500, 1000, true).is_err());
    assert!(align(&mut hits, &mut song, 900, 1000, false).is_err());
    hits.visible = false;
    assert!(align(&mut hits, &mut song, 500, 1000, false).is_err());
    assert_eq!(song.start_ms, 0);
  }
}
