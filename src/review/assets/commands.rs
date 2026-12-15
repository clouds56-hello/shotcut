use super::*;
use serde::Deserialize;

pub(in crate::review) const ACTIONS: &[&str] = &[
  "list",
  "state",
  "refresh",
  "import",
  "open",
  "close",
  "prepare",
  "play",
  "pause",
  "seek",
  "insert_image",
  "set_music",
];

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Request {
  List {
    offset: Option<usize>,
    limit: Option<usize>,
  },
  State {},
  Refresh {},
  Import {
    paths: Vec<PathBuf>,
  },
  Open {},
  Close {},
  Prepare {
    asset_id: String,
  },
  Play {},
  Pause {},
  Seek {
    position_ms: u64,
  },
  InsertImage {
    asset_id: String,
    duration_ms: u64,
    shot_id: Option<String>,
    after_shot_id: Option<String>,
    before_shot_id: Option<String>,
  },
  SetMusic {
    asset_id: String,
    start_ms: Option<i64>,
    level: Option<u8>,
  },
}

impl Review {
  pub(in crate::review) fn agent_assets(
    &mut self,
    parked: Option<&str>,
    mut command: Value,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<Value, String> {
    let fields = command.as_object_mut().ok_or("Expected a media command.")?;
    fields.remove("op");
    if fields.values().any(Value::is_null) {
      return Err("Omit unused media fields.".into());
    }
    let request =
      serde_json::from_value(command).map_err(|_| "Invalid assets action or fields.")?;
    self.asset_request(parked, request, window, cx)
  }

  fn prepared_input(&self, parked: Option<&str>, id: &str) -> Result<&Prepared, String> {
    if parked.is_none() && (!self.can_trim() || self.comparison.active() || self.files.active()) {
      return Err("Open an editable sequence and finish the current review action.".into());
    }
    let target = self.edit_view(parked);
    if self.drafts.busy()
      || target.music.loading()
      || target.tape.duration() == 0
      || self.source_dir.is_none()
    {
      return Err("Wait for an editable timeline and its media.".into());
    }
    let ready = self
      .assets
      .prepared
      .as_ref()
      .filter(|_| self.assets.selected().is_some_and(|a| a.asset_id == id))
      .ok_or("Prepare this asset and wait for it to be ready.")?;
    if !ready.input.current() {
      return Err("The prepared file changed. Refresh Images & Audio.".into());
    }
    Ok(ready)
  }

  pub(super) fn asset_request(
    &mut self,
    parked: Option<&str>,
    request: Request,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<Value, String> {
    if self.assets.pending
      && !matches!(
        request,
        Request::List { .. } | Request::State {} | Request::Open {} | Request::Close {}
      )
    {
      return Err("Wait for the media operation to finish.".into());
    }
    match request {
      Request::State {} => return Ok(self.assets.state()),
      Request::List { offset, limit } => {
        let offset = offset.unwrap_or(0);
        let limit = limit.unwrap_or(100);
        let total = self.assets.items.len();
        if offset > total || !(1..=500).contains(&limit) {
          return Err("Use a valid offset and a limit between 1 and 500.".into());
        }
        return Ok(
          json!({"offset":offset,"total":total,"assets":&self.assets.items[offset..(offset+limit).min(total)]}),
        );
      }
      Request::Refresh {} => self.refresh_assets(cx),
      Request::Import { paths } => {
        if paths.is_empty() || paths.len() > 100 || paths.iter().any(|path| !path.is_absolute()) {
          return Err("Select 1 to 100 local media files by absolute path.".into());
        }
        self.scan_inputs(paths, cx);
      }
      Request::Open {} => self.show_assets(true, window, cx)?,
      Request::Close {} => self.show_assets(false, window, cx)?,
      Request::Prepare { asset_id } => self.prepare_input(&asset_id, cx)?,
      Request::Play {} => self.audition_asset(true, cx)?,
      Request::Pause {} => self.audition_asset(false, cx)?,
      Request::Seek { position_ms } => {
        let audio = self.assets.audio().ok_or("Prepare an audio file first.")?;
        if position_ms >= audio.duration_ms {
          return Err("Seek within the audio file.".into());
        }
        self.assets.audition.seek(position_ms);
      }
      Request::InsertImage {
        asset_id,
        duration_ms,
        shot_id,
        after_shot_id,
        before_shot_id,
      } => {
        let prepared = self.prepared_input(parked, &asset_id)?;
        let Preview::Image(clip, _) = &prepared.preview else {
          return Err("Select an image.".into());
        };
        if !(1..=inputs::HOLD_MS).contains(&duration_ms) {
          return Err("Use a photo duration from 1 to 60000 ms.".into());
        }
        let target = self.edit_view(parked);
        let row = match (after_shot_id.as_deref(), before_shot_id.as_deref()) {
          (None, None) => target.tape.keys().len(),
          (Some(after), None) => target.locate(None, Some(after))? + 1,
          (None, Some(before)) => target.locate(None, Some(before))?,
          _ => return Err("Choose a single insertion point.".into()),
        };
        let used = |id: &str| target.tape.keys().any(|key| target.shot_id(key) == id);
        let clip_id = clip.segment_id.clone();
        let shot_id = shot_id.unwrap_or_else(|| {
          (1..)
            .map(|n| format!("{clip_id}-{n}"))
            .find(|s| !used(s))
            .unwrap()
        });
        if shot_id.trim().is_empty() || shot_id.chars().any(char::is_control) || used(&shot_id) {
          return Err("Choose a unique, nonempty shot ID.".into());
        }
        let index = if let Some(index) = self
          .library
          .clips
          .iter()
          .position(|c| c.segment_id == clip_id)
        {
          let old = &self.library.clips[index];
          if old.image_sha256 != clip.image_sha256 || old.source_file != clip.source_file {
            return Err("A different clip already uses this image ID.".into());
          }
          index
        } else {
          let index = self.library.clips.len();
          let clip = clip.as_ref().clone().write_new(&self.clips_dir)?;
          self.insert_clip(None, clip, cx);
          index
        };
        self.insert_photo_shot(parked, index, shot_id.clone(), row, duration_ms, cx)?;
        cx.notify();
        return Ok(
          json!({"shot_id":shot_id,"clip_id":clip_id,"shot":row+1,"duration_ms":duration_ms}),
        );
      }
      Request::SetMusic {
        asset_id,
        start_ms,
        level,
      } => {
        let prepared = self.prepared_input(parked, &asset_id)?;
        let Preview::Audio(analysis) = &prepared.preview else {
          return Err("Select a sound file.".into());
        };
        let path = prepared.input.path.clone();
        let music = music::Music::from_asset(
          analysis.clone(),
          path.clone(),
          start_ms.unwrap_or(0),
          level.unwrap_or(25),
          self.edit_view(parked).tape.duration(),
          self.offscreen,
        )?;
        if !self.agent_tracks.contains(&path) {
          self.agent_tracks.push(path);
        }
        self.assets.stop();
        if parked.is_none() {
          self.tape.stop_autoplay();
          self.pause_monitor(cx);
          if let Ok(p) = &mut self.player {
            p.pause();
          }
          self.refresh_player(cx);
          self.drafts.clear_copy();
        }
        *self.tab_music_mut(parked) = music;
        self.edit_tape_mut(parked).1.enabled = true;
        if parked.is_none() {
          self.sync_music(cx);
        }
        cx.notify();
        return Ok(
          json!({"asset_id":asset_id,"start_ms":start_ms.unwrap_or(0),"level":level.unwrap_or(25)}),
        );
      }
    }
    cx.notify();
    Ok(self.assets.state())
  }
}
