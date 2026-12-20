use super::*;
use transport::Transport as Playback;

pub(super) const TRANSPORT: &[&str] = &[
  "play",
  "play_around",
  "loop_shot",
  "seek_gap",
  "match_reuse",
  "pause",
  "mute",
  "step_forward",
  "step_back",
  "jog",
  "previous",
  "next",
  "previous_edit",
  "next_edit",
  "previous_placement",
  "next_placement",
  "previous_recording",
  "next_recording",
  "previous_key",
  "next_key",
  "previous_volume_key",
  "next_volume_key",
  "forward",
  "reverse",
];
pub(super) const CUTS: &[&str] = &[
  "compare", "single", "select", "step", "apply", "reset", "original", "play", "previous", "next",
  "pair",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Seek {
  tape_ms: Option<u64>,
  shot_ms: Option<u64>,
  event: Option<usize>,
  index_marker: Option<usize>,
  index_reuse: Option<usize>,
  key_index: Option<usize>,
  inspector_section: Option<studio::Section>,
  #[serde(default)]
  inspect: bool,
  timecode: Option<String>,
  source_time: Option<String>,
  #[serde(alias = "clip_id")]
  segment_id: Option<String>,
  shot_id: Option<String>,
  source_ms: Option<u64>,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Transport {
  Play {},
  LoopShot {
    shot_id: Option<String>,
  },
  PlayAround {
    before_ms: Option<u64>,
    after_ms: Option<u64>,
  },
  Pause {},
  SeekGap {},
  MatchReuse {},
  Mute {
    muted: bool,
  },
  StepForward {},
  StepBack {},
  Jog {
    frames: i16,
  },
  Previous {},
  Next {},
  PreviousEdit {},
  NextEdit {},
  PreviousPlacement {
    track: Option<String>,
  },
  NextPlacement {
    track: Option<String>,
  },
  PreviousRecording {},
  NextRecording {},
  PreviousKey {
    inspector_section: Option<studio::Section>,
  },
  NextKey {
    inspector_section: Option<studio::Section>,
  },
  PreviousVolumeKey {},
  NextVolumeKey {},
  Forward {},
  Reverse {},
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Cut {
  Compare { incoming_shot: Option<usize> },
  Single {},
  Select { side: tape::Side },
  Step { side: tape::Side, forward: bool },
  Apply {},
  Reset {},
  Original {},
  Play {},
  Previous {},
  Next {},
  Pair {},
}

impl Review {
  pub(super) fn require_frame(&self) -> Result<(), String> {
    if self.snapshot.ready && !self.snapshot.seeking && self.snapshot.error.is_none() {
      Ok(())
    } else {
      Err("Wait for a playable frame.".into())
    }
  }

  fn keep_cut(&self) -> Result<(), String> {
    if self.comparison.adjusted() {
      return Err("Apply, save or reset the proposed cut first.".into());
    }
    Ok(())
  }

  pub(super) fn agent_seek(&mut self, target: Seek, cx: &mut Context<Self>) -> Result<(), String> {
    self.keep_cut()?;
    if let Some(offset) = target.shot_ms {
      self.require_sequence_seek()?;
      if target.tape_ms.is_some()
        || target.source_ms.is_some()
        || target.source_time.is_some()
        || target.segment_id.is_some()
        || target.timecode.is_some()
        || target.event.is_some()
        || target.key_index.is_some()
        || target.inspector_section.is_some()
        || target.index_marker.is_some()
        || target.index_reuse.is_some()
        || target.inspect
      {
        return Err("Provide shot_ms alone or with a shot_id.".into());
      }
      let row = match target.shot_id.as_deref() {
        Some(id) => self.agent_row(None, Some(id))?,
        None => {
          self
            .tape
            .timing()
            .at(self.scene_time())
            .ok_or("Select a shot.")?
            .0
        }
      };
      let range = self.tape.timing().dominant_range(row);
      let at = range
        .start
        .checked_add(offset)
        .filter(|n| range.contains(n))
        .ok_or("Shot time is outside the shot's visible interval.")?;
      self.clear_skim(cx);
      self.follow_shot_side(row, at);
      self.seek_tape(at, 0., cx);
      return Ok(());
    }
    if let Some(value) = target.source_time {
      if target.tape_ms.is_some()
        || target.event.is_some()
        || target.index_marker.is_some()
        || target.index_reuse.is_some()
        || target.key_index.is_some()
        || target.inspector_section.is_some()
        || target.inspect
        || target.timecode.is_some()
        || target.segment_id.is_some()
        || target.shot_id.is_some()
        || target.source_ms.is_some()
      {
        return Err("Use source_time alone on a recording or clip.".into());
      }
      self.require_frame()?;
      return self.seek_source_time(&value, cx);
    }
    if let Some(number) = target.index_marker.or(target.index_reuse) {
      if (target.index_marker.is_some() && target.index_reuse.is_some())
        || target.tape_ms.is_some()
        || target.event.is_some()
        || target.key_index.is_some()
        || target.inspector_section.is_some()
        || target.timecode.is_some()
        || target.segment_id.is_some()
        || target.shot_id.is_some()
        || target.source_ms.is_some()
      {
        return Err("Use index_marker or index_reuse alone on an open sequence.".into());
      }
      if target.index_reuse.is_some() {
        let index = number.checked_sub(1).ok_or("Reuse numbers start at one.")?;
        return self.seek_reuse(index, target.inspect, cx);
      }
      let index = number
        .checked_sub(1)
        .ok_or("Clip marker numbers start at one.")?;
      return self.seek_index_marker(index, target.inspect, cx);
    }
    if let Some(index) = target.key_index {
      if self.preview.is_none()
        || target.event.is_some()
        || target.timecode.is_some()
        || target.tape_ms.is_some()
        || target.segment_id.is_some()
        || target.source_ms.is_some()
      {
        return Err("Use key_index as the only position on an open sequence.".into());
      }
      return self.seek_key(
        target.shot_id.as_deref(),
        target.inspector_section.unwrap_or(self.studio.section),
        index,
        target.inspect,
        cx,
      );
    }
    if target.inspector_section.is_some() {
      return Err("Specify a key_index to seek in an Inspector section.".into());
    }
    if self.files.active() {
      if target.segment_id.is_none()
        && target.shot_id.is_none()
        && target.event.is_none()
        && !target.inspect
        && target.timecode.is_none()
      {
        match (target.source_ms, target.tape_ms) {
          (Some(at), None) => return self.seek_file(at, cx),
          (None, Some(at)) => return self.seek_file_tape(at, cx),
          _ => {}
        }
      }
      return Err("Use source_ms in the recording or tape_ms on the active File Tape.".into());
    }
    if let Some(number) = target.event {
      if target.timecode.is_some()
        || target.tape_ms.is_some()
        || target.segment_id.is_some()
        || target.shot_id.is_some()
        || target.source_ms.is_some()
        || self.preview.is_none()
      {
        return Err("Use event alone on an open sequence.".into());
      }
      let event = number
        .checked_sub(1)
        .and_then(|i| self.tape.events().get(i))
        .ok_or("Choose a one-based event number from the edit index.")?;
      return self.seek_event(*event, target.inspect, cx);
    }
    if target.inspect {
      return Err("Choose an event or key number to inspect.".into());
    }
    let tape_ms = if let Some(value) = target.timecode {
      if target.tape_ms.is_some() || self.preview.is_none() {
        return Err("Use timecode alone on an open sequence.".into());
      }
      Some(
        self
          .output_target(&value)
          .ok_or("Expected HH:MM:SS:FF within the current timeline.")?,
      )
    } else {
      target.tape_ms
    };
    match (tape_ms, target.segment_id, target.shot_id, target.source_ms) {
      (Some(time), None, None, None)
        if self.tape_duration() > 0 && time <= self.tape_duration() =>
      {
        self.seek_tape(time, 0., cx)
      }
      (None, id, shot, ms) if id.is_some() || ms.is_some() || shot.is_some() => {
        let row = if id.is_some() || shot.is_some() {
          self.agent_row(id.as_deref(), shot.as_deref())?
        } else {
          self.current_row().ok_or("Select a clip.")?
        };
        let clip = self.playback_clip(self.visible[row]);
        let time = ms.unwrap_or(clip.start_ms);
        if !(clip.start_ms..clip.end_ms).contains(&time) {
          return Err("Source time is outside the retained interval.".into());
        }
        self.seek_row(row, time, 0., cx);
      }
      _ => {
        return Err(
          "Provide one timeline position (tape_ms, timecode or event), or a shot and optional source_ms."
            .into(),
        );
      }
    }
    self.clear_skim(cx);
    Ok(())
  }

  pub(super) fn agent_transport(
    &mut self,
    action: Transport,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    // A boundary is known even when the current clip cannot decode.
    if matches!(action, Transport::PreviousEdit {} | Transport::NextEdit {}) {
      return self.jump_edit(matches!(action, Transport::NextEdit {}), cx);
    }
    if let Transport::PreviousPlacement { track } | Transport::NextPlacement { track } = &action {
      let forward = matches!(action, Transport::NextPlacement { .. });
      return self.step_placement(track.as_deref(), forward, window, cx);
    }
    // Allow skipping away from an offline recording without decoding it.
    if matches!(
      action,
      Transport::PreviousRecording {} | Transport::NextRecording {}
    ) {
      return self.jump_recording(matches!(action, Transport::NextRecording {}), window, cx);
    }
    if self.files.active() && matches!(action, Transport::Previous {} | Transport::Next {}) {
      self.move_file(
        if matches!(action, Transport::Next {}) {
          1
        } else {
          -1
        },
        cx,
      );
      return Ok(());
    }
    if matches!(action, Transport::Pause {}) {
      if self.comparison.playing() {
        self.stop_trial(cx);
      } else {
        self.transport(Playback::Stop, window, cx);
      }
      return Ok(());
    }
    // The outgoing player is paused while the next shot warms up. Toggling
    // here would cancel the queued play, including its direction and speed.
    if matches!(action, Transport::Play {})
      && !self.comparison.active()
      && self.transport_rate() != 0.
    {
      return Ok(());
    }
    self.require_frame()?;
    if let Transport::Mute { muted } = action {
      if self.muted != muted {
        self.toggle_mute(window, cx);
      }
      return Ok(());
    }
    if self.comparison.active() {
      return Err("Use cut controls or switch to single view.".into());
    }
    let command = match action {
      Transport::Jog { frames } => {
        return self.jog_by(playhead::Target::Primary, frames, window, cx);
      }
      Transport::SeekGap {} => return self.seek_playback_gap(cx),
      Transport::MatchReuse {} => return self.match_reuse(false, cx),
      Transport::LoopShot { shot_id } => return self.loop_shot(shot_id.as_deref(), cx),
      Transport::PlayAround {
        before_ms,
        after_ms,
      } => {
        return self.play_around(
          before_ms.unwrap_or(transport::DEFAULT_ROLL_MS),
          after_ms.unwrap_or(transport::DEFAULT_ROLL_MS),
          window,
          cx,
        );
      }
      Transport::Play {} => {
        self.toggle_playback(window, cx);
        return Ok(());
      }
      Transport::NextKey { inspector_section } | Transport::PreviousKey { inspector_section } => {
        if inspector_section.is_none() && self.inspecting_layers() {
          return self.step_scene_key(matches!(action, Transport::NextKey { .. }), cx);
        }
        return self.step_inspector_key(
          inspector_section.unwrap_or(self.studio.section),
          matches!(action, Transport::NextKey { .. }),
          window,
          cx,
        );
      }
      Transport::NextVolumeKey {} | Transport::PreviousVolumeKey {} => {
        return self.step_volume_key(matches!(action, Transport::NextVolumeKey {}), window, cx);
      }
      Transport::Next {} => Playback::NextClip,
      Transport::Previous {} => Playback::PreviousClip,
      Transport::StepForward {} => Playback::StepForward,
      Transport::StepBack {} => Playback::StepBack,
      Transport::Forward {} => Playback::Forward,
      Transport::Reverse {} => Playback::Reverse,
      Transport::Mute { .. }
      | Transport::Pause {}
      | Transport::PreviousEdit {}
      | Transport::NextEdit {}
      | Transport::PreviousPlacement { .. }
      | Transport::NextPlacement { .. }
      | Transport::PreviousRecording {}
      | Transport::NextRecording {} => unreachable!(),
    };
    self.transport(command, window, cx);
    Ok(())
  }

  pub(super) fn agent_cut(
    &mut self,
    action: Cut,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if self.preview.is_none() || self.source_dir.is_none() || self.visible.len() < 2 {
      return Err("Open a sequence with two or more shots.".into());
    }
    if self.comparison.decoding() {
      return Err("Wait for both cut frames.".into());
    }
    match action {
      Cut::Pair {} => {
        self
          .version_cuts()
          .ok_or("Compare two versions with a matching incoming shot.")?;
        if self.tape.pair_pass().is_none() {
          self.play_version_cuts(cx);
        }
      }
      Cut::Previous {} | Cut::Next {} | Cut::Play {} => {
        let command = match action {
          Cut::Previous {} => tape::CutCommand::Previous,
          Cut::Next {} => tape::CutCommand::Next,
          _ => tape::CutCommand::Current,
        };
        if !matches!(command, tape::CutCommand::Current) {
          self.keep_cut()?;
        } else if self.comparison.active() && !self.can_play_comparison() {
          return Err("Wait for a playable cut.".into());
        }
        self.cut_target(command).ok_or("No matching cut.")?;
        self.play_cut(command, window, cx);
      }
      Cut::Compare { incoming_shot } => {
        if self.comparing_versions() {
          return Err("Leave A/B to compare individual frames.".into());
        }
        self.keep_cut()?;
        if let Some(shot) = incoming_shot {
          self.compare_at(
            shot.checked_sub(1).ok_or("Shot numbers start at one.")?,
            window,
            cx,
          )?;
        } else if !self.comparison.active() {
          self.toggle_comparison(window, cx);
        }
      }
      _ if !self.comparison.active() => return Err("Open cut comparison first.".into()),
      Cut::Single {} => {
        self.keep_cut()?;
        self.toggle_comparison(window, cx);
      }
      Cut::Apply {} => self.apply_cut(cx)?,
      Cut::Reset {} => self.reset_comparison(cx),
      Cut::Select { side } => self.choose_pane(side, cx),
      Cut::Step { side, forward } => {
        if !self.comparison.can_step(side, forward) {
          return Err("No adjacent frame on this side.".into());
        }
        self.step_pane(side, forward, cx);
      }
      Cut::Original {} => {
        if !self.can_play_comparison() {
          return Err("Wait for a playable cut.".into());
        }
        self.play_comparison(tape::CutVersion::Original, cx);
      }
    }
    Ok(())
  }
}
