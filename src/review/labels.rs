//! Human-readable source names for the viewer. Keep document IDs and
//! original filenames stable for matching, notes and edit references.
use super::*;

// Related inputs often share the long first part of a name. Keep the role
// at the end of a grouped title, or both ends of an unstructured name.
pub(super) fn input_caption(title: String) -> Div {
  div()
    .min_w(px(0.))
    .truncate()
    .when_else(
      title.contains('·'),
      |d| d.text_ellipsis_start(),
      |d| d.text_ellipsis_middle(),
    )
    .child(title)
}

impl Clip {
  pub(super) fn input_title(&self) -> &str {
    if self.image_sha256.is_some() {
      return self.recording_name();
    }
    self
      .description
      .lines()
      .map(str::trim)
      .find(|s| !s.is_empty())
      .unwrap_or(&self.segment_id)
  }

  pub(super) fn recording_tip(&self) -> String {
    let current = self.recording_name();
    if current == self.source_file {
      current.to_owned()
    } else {
      format!("{current}\nOriginal file  {}", self.source_file)
    }
  }

  pub(super) fn input_tip(&self) -> String {
    let mut tip = format!("{}\nClip  {}", self.recording_tip(), self.segment_id);
    let description = self.description.trim();
    if !description.is_empty() && description != self.source_file && description != self.segment_id
    {
      tip.push('\n');
      tip.push_str(description);
    }
    tip
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn clip() -> Clip {
    serde_json::from_value(serde_json::json!({
      "schema_version":1,"source_collection":"camera","source_file":"take.mp4",
      "segment_id":"take-3","start_ms":10,"end_ms":20,
      "description":"  \n  Harbor at dawn  \nWide shot",
      "image_quality":{"score":3,"reason":"Clear"}
    }))
    .unwrap()
  }

  #[test]
  fn input_titles_keep_the_authored_name_and_trace_both_recording_names() {
    let mut c = clip();
    let original = c.source_file.clone();
    c.linked_source = Some(std::path::PathBuf::from("footage/harbor.mov"));
    assert_eq!(c.input_title(), "Harbor at dawn");
    assert_eq!(c.recording_tip(), "harbor.mov\nOriginal file  take.mp4");
    assert!(c.input_tip().contains("take-3"));
    assert!(c.input_tip().contains("Wide shot"));
    assert_eq!(c.source_file, original);
    c.description.clear();
    assert_eq!(c.input_title(), "take-3");
  }

  #[test]
  fn identical_photo_names_keep_their_clip_ids_and_hide_the_local_playback_copy() {
    let mut photo = clip();
    photo.source_file = "café.png".into();
    photo.linked_source = Some("cache/hold.mp4".into());
    let labels = ["a", "b"].map(|id| {
      photo.segment_id = format!("still-{id}");
      photo.image_sha256 = Some(id.repeat(64));
      assert_eq!(photo.input_title(), "café.png");
      let tip = photo.input_tip();
      assert!(!tip.contains("hold.mp4"));
      assert!(tip.contains(&photo.segment_id));
      tip
    });
    assert_ne!(labels[0], labels[1]);
  }
}
