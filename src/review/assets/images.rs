//! Register stills independently of viewer selection and sequence placement.
use super::*;

pub(super) struct PinnedImage {
  source: Asset,
  pinned: Asset,
  clip: Clip,
}

#[derive(serde::Serialize)]
pub(super) struct RegisteredImage {
  asset_id: String,
  clip_id: String,
  created: bool,
  max_hold_ms: u64,
}

impl Review {
  pub(super) fn register_image(&mut self, id: &str, cx: &mut Context<Self>) -> Result<(), String> {
    let source = self.assets.items[self.assets.lookup(id)?].clone();
    if source.kind != Kind::Image {
      return Err("Select an image.".into());
    }
    self.assets.registered_image = None;
    self.assets.registering = Some(source.asset_id.clone());
    self.asset_work(
      move |root| {
        let pinned = source.pin(root).map_err(|e| e.to_string())?;
        let clip = pinned.image_clip(root).map_err(|e| e.to_string())?;
        Ok(ResultData::Image(Box::new(PinnedImage {
          source,
          pinned,
          clip,
        })))
      },
      cx,
    );
    Ok(())
  }

  pub(super) fn publish_image(
    &mut self,
    image: PinnedImage,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let PinnedImage {
      source,
      pinned,
      clip,
    } = image;
    if !source.current() || !pinned.current() {
      return Err("Media changed. Refresh Images & Audio.".into());
    }
    let (index, created) = self.ensure_image_clip(clip, cx)?;
    self.assets.registered_image = Some(RegisteredImage {
      asset_id: source.asset_id,
      clip_id: self.library.clips[index].segment_id.clone(),
      created,
      max_hold_ms: inputs::HOLD_MS,
    });
    Ok(())
  }

  pub(super) fn reveal_image(&mut self, id: &str, cx: &mut Context<Self>) -> Result<(), String> {
    let index = self
      .library
      .clips
      .iter()
      .position(|clip| clip.segment_id == id && clip.image_sha256.is_some())
      .ok_or("Choose an image already in Clips.")?;
    if self.preview.is_some() {
      self.require_sequence_seek()?;
      self.reveal_pool_clip(index, studio::Destination::Clips, cx)
    } else {
      self.open_library_clip(index, self.library.clips[index].start_ms, cx)
    }
  }

  fn image_index(&self, clip: &Clip) -> Result<Option<usize>, String> {
    let index = self
      .library
      .clips
      .iter()
      .position(|c| c.segment_id == clip.segment_id);
    if let Some(index) = index {
      let old = &self.library.clips[index];
      if old.image_sha256 != clip.image_sha256 || old.source_file != clip.source_file {
        return Err("A different clip already uses this image ID.".into());
      }
    }
    Ok(index)
  }

  pub(super) fn selected_image_clip(&self) -> Option<String> {
    let Preview::Image(clip, _) = &self.assets.prepared.as_ref()?.preview else {
      return None;
    };
    self
      .image_index(clip)
      .ok()
      .flatten()
      .map(|_| clip.segment_id.clone())
  }

  pub(super) fn ensure_image_clip(
    &mut self,
    clip: Clip,
    cx: &mut Context<Self>,
  ) -> Result<(usize, bool), String> {
    if let Some(index) = self.image_index(&clip)? {
      return Ok((index, false));
    }
    let index = self.library.clips.len();
    let clip = clip.write_new(&self.clips_dir)?;
    self.insert_clip(None, clip, cx);
    self.assets.selected_clip_id = self.selected_image_clip();
    Ok((index, true))
  }
}
