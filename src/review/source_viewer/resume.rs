//! A source window is independent of the timeline tab. Resolve it by media
//! identity after the library scan. A numeric row from a previous run is unsafe.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, Deserialize)]
pub(in crate::review) struct SavedSource {
  clip_id: Option<String>,
  source_file: String,
  bounds: Range<u64>,
  source_ms: u64,
  in_ms: Option<u64>,
  out_ms: Option<u64>,
  pub(super) muted: bool,
  pub(super) hidden: bool,
  #[serde(default)]
  pub(super) focus: Pane,
}

impl SavedSource {
  pub(super) fn marks(self, media: &media::PreparedMedia) -> marks::Marks {
    if self.bounds != (media.start_ms..media.end_ms)
      || self.in_ms.is_some_and(|t| !self.bounds.contains(&t))
      || self
        .out_ms
        .is_some_and(|t| t <= self.in_ms.unwrap_or(self.bounds.start) || t > self.bounds.end)
    {
      return Default::default();
    }
    marks::Marks {
      start: self.in_ms,
      end: self.out_ms,
    }
  }

  fn item(&self, review: &Review) -> Option<PoolItem> {
    match &self.clip_id {
      Some(id) => review
        .library
        .clips
        .iter()
        .position(|clip| clip.segment_id == *id && clip.recording_name() == self.source_file)
        .map(PoolItem::Clip),
      None => review.files.find(&self.source_file).map(PoolItem::File),
    }
  }
}

impl Review {
  pub(in crate::review) fn saved_source_viewer(&self) -> Option<SavedSource> {
    let source = self.source_viewer.as_ref()?;
    let frame = &source.snapshot;
    (frame.ready && frame.error.is_none()).then(|| SavedSource {
      clip_id: source
        .clip
        .map(|index| self.library.clips[index].segment_id.clone()),
      source_file: source.file.clone(),
      bounds: frame.start_ms..frame.end_ms,
      source_ms: source.bookmark_ms(),
      in_ms: source.marks.start,
      out_ms: source.marks.end,
      muted: source.muted,
      hidden: source.hidden,
      focus: source.focus,
    })
  }

  pub(in crate::review) fn restore_source_viewer(
    &mut self,
    saved: SavedSource,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    // A missing source must never prevent the timeline itself from opening.
    if let Some(item) = saved.item(self) {
      let _ =
        self.prepare_source_viewer(item, Some(saved.source_ms), Some(saved), Some(window), cx);
    }
  }
}
