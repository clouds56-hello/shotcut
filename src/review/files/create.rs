//! Source ranges become library clips only on explicit save. Publish one
//! immutable JSON first, then extend the live index without reloading tabs.
use super::*;
use crate::library::ImageQuality;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewClip {
  pub source_file: Option<String>,
  pub start_ms: Option<u64>,
  pub end_ms: Option<u64>,
  pub clip_id: Option<String>,
  pub source_collection: Option<String>,
  pub description: String,
  pub image_quality: ImageQuality,
  #[serde(default)]
  pub time_points: Vec<TimePoint>,
  pub editorial_note: Option<String>,
}

#[derive(Serialize)]
pub(super) struct Creation {
  pub source_file: String,
  pub clip_id: String,
  pub pending: bool,
  pub error: Option<String>,
}

impl Browser {
  pub(in crate::review) fn saving(&self) -> bool {
    self.creation.as_ref().is_some_and(|job| job.pending)
  }
}

fn shared_collection<'a>(mut clips: impl Iterator<Item = &'a Clip>) -> Option<&'a str> {
  let collection = &clips.next()?.source_collection;
  clips
    .all(|c| c.source_collection == *collection)
    .then_some(collection)
}

impl NewClip {
  fn resolve(self, view: &Review) -> Result<(usize, Clip), String> {
    let files = &view.files;
    let index = match self.source_file {
      Some(ref name) => files.find(name).ok_or("Unknown source file.")?,
      None if self.start_ms.is_some() || self.end_ms.is_some() => {
        return Err("Specify source_file with explicit times.".into());
      }
      None => files
        .selected
        .ok_or("Choose a marked recording or specify a file and range.")?,
    };
    let file = &files.sources.items[index];
    let path = file.path.as_deref().ok_or("Source file offline.")?;
    let range = match (self.start_ms, self.end_ms) {
      (Some(start), Some(end)) => start..end,
      (None, None) => files
        .marked_range(file)
        .cloned()
        .ok_or("Mark a range before creating a clip.")?,
      _ => return Err("Specify both start_ms and end_ms.".into()),
    };
    let clips = &view.library.clips;
    let id = self.clip_id.unwrap_or_else(|| {
      let digest = control::fingerprint(&(&file.name, range.start, range.end));
      format!("clip_{}", &digest[..16])
    });
    if clips.iter().any(|c| c.segment_id == id) {
      return Err(format!("Clip {id} already exists."));
    }
    let source_collection = self.source_collection.unwrap_or_else(|| {
      shared_collection(file.clips.iter().map(|&i| &clips[i]))
        .or_else(|| shared_collection(clips.iter()))
        .unwrap_or("source")
        .to_owned()
    });
    let clip = Clip {
      metadata_path: Default::default(),
      linked_source: None,
      image_sha256: None,
      schema_version: 1,
      source_collection,
      segment_id: id,
      source_file: file.name.clone(),
      start_ms: range.start,
      end_ms: range.end,
      description: self.description.trim().to_owned(),
      image_quality: Some(self.image_quality),
      time_points: self.time_points,
      editorial_note: self.editorial_note,
      used_in: Vec::new(),
      framing: None,
      recommended_camera_path: None,
    };
    clip.check_new()?;
    if let Some(info) = view.thumbnails.file_info(path)
      && (clip.start_ms < info.start_ms || clip.end_ms > info.end_ms)
    {
      return Err("Keep the new clip inside the source video track.".into());
    }
    Ok((index, clip))
  }
}

fn publish(file: &SourceFile, clip: Clip, root: &std::path::Path) -> Result<Clip, String> {
  let path = file.path.as_deref().ok_or("Source file offline.")?;
  let changed = "The recording changed. Refresh Files before creating a clip.";
  if !file.is_current() {
    return Err(changed.into());
  }
  let asset = crate::thumbnails::Pictures::open(path, None)
    .ok_or("Could not read the source video track.")?
    .info;
  if clip.start_ms < asset.start_ms || clip.end_ms > asset.end_ms {
    return Err("Keep the new clip inside the source video track.".into());
  }
  if !file.is_current() {
    return Err(changed.into());
  }
  clip.write_new(root)
}

impl Review {
  pub(super) fn create_clip(
    &mut self,
    input: NewClip,
    from_form: bool,
    cx: &mut Context<Self>,
  ) -> Result<Value, String> {
    if self.loading || self.load_error.is_some() || self.files.saving() {
      return Err("Wait for the clip library to be ready.".into());
    }
    let (index, clip) = input.resolve(self)?;
    let file = self.files.sources.items[index].clone();
    let root = self.clips_dir.clone();
    let receipt = json!({"clip_id":clip.segment_id,"source_file":clip.source_file,"start_ms":clip.start_ms,"end_ms":clip.end_ms});
    self.files.creation = Some(Creation {
      source_file: clip.source_file.clone(),
      clip_id: clip.segment_id.clone(),
      pending: true,
      error: None,
    });
    let write = cx.background_spawn(async move { publish(&file, clip, &root) });
    cx.spawn(async move |view, cx| {
      let result = write.await;
      let _ = view.update(cx, |v, cx| {
        if let Some(job) = v.files.creation.as_mut() {
          job.pending = false;
          if from_form {
            if result.is_ok() {
              v.files.forms.remove(&job.source_file);
            } else if let Some(form) = v.files.forms.get_mut(&job.source_file) {
              form.pending = false;
              form.error = result.as_ref().err().cloned();
            }
          }
          match result {
            Ok(clip) => v.insert_clip(Some(index), clip, cx),
            Err(message) => job.error = Some(message),
          }
          cx.notify();
        }
      });
    })
    .detach();
    cx.notify();
    Ok(receipt)
  }

  // Existing clips and parked shots keep their keys for this entire session.
  pub(in crate::review) fn insert_clip(
    &mut self,
    file: Option<usize>,
    clip: Clip,
    cx: &mut Context<Self>,
  ) {
    let index = self.library.clips.len();
    self.flags.include_clip(&clip);
    self.search_index.push(search_text(&clip));
    self.library.clips.push(clip);
    if let Some(file) = file {
      self.index_recording_clip(file, index, cx);
    }
    self.include_library_clip(index, cx);
  }

  fn index_recording_clip(&mut self, file: usize, index: usize, cx: &mut Context<Self>) {
    let clips = &self.library.clips;
    self.files.sources.link_clip(file, clips, index);
    if let Some(review) = self.files.review.as_mut()
      && review.contains(&clips[index])
    {
      review.clip_count += 1;
    }
    if self.files.sort.by == order::Field::Clips
      || matches!(self.files.scope, Scope::Clipped | Scope::Unclipped)
        && self.files.sources.items[file].clips.len() == 1
    {
      self.filter_files(cx);
    } else if self.files.row_by_file.contains_key(&file) {
      self.files.visible_clip_count += 1;
    }
    if self.files.selected == Some(file) {
      self.files.focus.set(None);
      self.files.reset_marker_search();
    }
  }

  fn include_library_clip(&mut self, index: usize, cx: &mut Context<Self>) {
    let clips = &self.library.clips;
    let query = self.search.read(cx).query().trim().to_lowercase();
    let terms: Vec<_> = query.split_whitespace().collect();
    if !self.matches_library_filters(index, &clips[index], &terms) {
      return;
    }
    self.flag_counts.include(&self.flags, index);
    if !self.flag_filter.matches(&self.flags, index) {
      return;
    }
    if let Some(saved) = self
      .preview
      .as_mut()
      .or_else(|| self.files.saved_review_mut())
    {
      saved.include_clip(clips, index);
    } else {
      self.visible.push(index);
      self.tape.extend_library(clips, &self.visible);
      if self.selected.is_none() {
        self.select(index, cx);
      }
    }
  }
}
