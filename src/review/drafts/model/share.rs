use super::{Edit, MusicSettings};
use serde::Serialize;

// The local edit contains private file locations and viewer state. Only
// these explicitly selected fields can leave it via the clipboard.
#[derive(Serialize)]
struct Timeline<'a> {
  schema_version: u32,
  base_version: Option<u64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  sequence_id: Option<&'a str>,
  #[serde(skip_serializing_if = "crate::effects::Recipe::is_empty")]
  effects: &'a crate::effects::Recipe,
  total_duration_ms: u64,
  shots: Vec<Interval<'a>>,
  music: Option<MusicCue<'a>>,
}

#[derive(Serialize)]
struct Interval<'a> {
  #[serde(skip_serializing_if = "Option::is_none")]
  shot_id: Option<&'a str>,
  segment_id: &'a str,
  source_file: &'a str,
  start_ms: u64,
  end_ms: u64,
  timeline_start_ms: u64,
  timeline_end_ms: u64,
}

#[derive(Serialize)]
struct MusicCue<'a> {
  file_name: &'a str,
  start_ms: i64,
  #[serde(skip_serializing_if = "crate::soundtrack::AudioClip::is_default")]
  clip: crate::soundtrack::AudioClip,
  #[serde(skip_serializing_if = "crate::soundtrack::VolumeCurve::is_empty")]
  volume_keys: &'a crate::soundtrack::VolumeCurve,
  level_percent: u8,
  enabled: bool,
  solo: bool,
}

impl<'a> TryFrom<&'a MusicSettings> for MusicCue<'a> {
  type Error = &'static str;

  fn try_from(settings: &'a MusicSettings) -> Result<Self, Self::Error> {
    let file_name = settings
      .path
      .file_name()
      .and_then(|file| file.to_str())
      .ok_or("Could not read the music filename.")?;
    Ok(Self {
      file_name,
      start_ms: settings.start_ms,
      clip: settings.clip,
      volume_keys: &settings.volume_keys,
      level_percent: settings.level,
      enabled: settings.enabled,
      solo: settings.solo,
    })
  }
}

impl Edit {
  pub(in crate::review::drafts) fn clipboard_json(&self) -> Result<String, String> {
    let timeline = self.timing()?;
    let total_duration_ms = timeline.duration_ms();
    let shots = self
      .shots
      .iter()
      .enumerate()
      .map(|(row, shot)| {
        let timeline_start_ms = timeline.start_ms(row);
        Interval {
          segment_id: &shot.segment_id,
          shot_id: shot.shot_id.as_deref(),
          source_file: &shot.source_file,
          start_ms: shot.start_ms,
          end_ms: shot.end_ms,
          timeline_start_ms,
          timeline_end_ms: timeline.end_ms(row),
        }
      })
      .collect();
    let music = self.music.as_ref().map(MusicCue::try_from).transpose()?;
    serde_json::to_string_pretty(&Timeline {
      schema_version: 1,
      base_version: self.parent_version,
      sequence_id: self.sequence_id.as_deref(),
      effects: &self.effects,
      total_duration_ms,
      shots,
      music,
    })
    .map_err(|_| "Could not prepare the edit for copying.".into())
  }
}
