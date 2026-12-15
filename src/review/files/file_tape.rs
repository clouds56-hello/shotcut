//! One clock for whole recordings in Files. Never create a Clip or reuse
//! the saved clips' timeline to represent a camera file.
mod navigation;
mod playback;
mod view;

use super::*;
use crate::{
  review::{tape::Zoom, viewport::Viewport},
  thumbnails::FileInfo,
};
use serde_json::{Value, json};

#[derive(Default)]
pub(super) struct FileTape {
  enabled: bool,
  index: Option<Index>,
}

impl FileTape {
  pub(super) fn clear(&mut self) {
    self.index = None;
  }
}

struct Index {
  row_by_file: HashMap<usize, usize>,
  id: String,
  entries: Vec<Entry>,
  duration: u64,
  overview_aspect: f32,
}

struct Entry {
  file: usize,
  span: Range<u64>,
  source: Range<u64>,
  dimensions: [u32; 2],
}

impl Entry {
  fn aspect(&self) -> f32 {
    match self.dimensions {
      [0, _] | [_, 0] => 16. / 9.,
      [width, height] => width as f32 / height as f32,
    }
  }

  fn position(&self, source_ms: u64) -> u64 {
    self.span.start + (source_ms.clamp(self.source.start, self.source.end) - self.source.start)
  }
}

impl Index {
  fn new<'a>(files: impl Iterator<Item = (usize, &'a str, FileInfo)>) -> Self {
    let mut duration = 0u64;
    let mut identity = Vec::new();
    let mut entries = Vec::new();
    for (file, name, info) in files {
      let source = info.start_ms..info.end_ms;
      if source.is_empty() {
        continue;
      }
      let Some(end) = duration.checked_add(source.end - source.start) else {
        break;
      };
      identity.push((name, source.clone()));
      entries.push(Entry {
        file,
        span: duration..end,
        source,
        dimensions: info.dimensions,
      });
      duration = end;
    }
    // Very dense tapes have one continuous strip instead of per-file
    // bands. Match its sampling density to the full program, so panning
    // across a change of aspect ratio does not shift all the samples.
    let density = entries
      .iter()
      .map(|entry| (entry.span.end - entry.span.start) as f64 / f64::from(entry.aspect()))
      .sum::<f64>();
    let overview_aspect = if density > 0. {
      (duration as f64 / density) as f32
    } else {
      16. / 9.
    };
    Self {
      overview_aspect,
      id: control::fingerprint(&identity),
      row_by_file: entries
        .iter()
        .enumerate()
        .map(|(row, e)| (e.file, row))
        .collect(),
      entries,
      duration,
    }
  }

  // Tape rows omit unplayable items and can follow any pool sort.
  fn row(&self, file: usize) -> Option<usize> {
    self.row_by_file.get(&file).copied()
  }

  fn visible(&self, view: Viewport) -> Range<usize> {
    let start = self.entries.partition_point(|e| e.span.end <= view.start());
    let end = self.entries.partition_point(|e| e.span.start < view.end());
    start..end
  }

  fn entry(&self, file: usize) -> Option<&Entry> {
    self.entries.get(self.row(file)?)
  }

  fn at(&self, tape_ms: u64) -> Option<(usize, u64)> {
    if tape_ms > self.duration {
      return None;
    }
    let row = self
      .entries
      .partition_point(|e| e.span.start <= tape_ms)
      .checked_sub(1)?;
    let e = &self.entries[row];
    Some((e.file, e.source.start + (tape_ms - e.span.start)))
  }
}

impl Browser {
  pub(super) fn tape_preference(&self) -> bool {
    self.tape.enabled
  }

  pub(super) fn restore_tape_preference(&mut self, enabled: bool) {
    self.tape.enabled = enabled;
  }

  pub(in crate::review) fn file_tape_enabled(&self) -> bool {
    self.active() && self.tape.enabled
  }

  pub(super) fn needs_file_index(&self) -> bool {
    self.file_tape_enabled() && self.tape.index.is_none() && self.headers.remaining == 0
  }

  pub(in crate::review) fn file_tape_id(&self) -> Option<&str> {
    Some(&self.tape.index.as_ref()?.id)
  }

  pub(in crate::review) fn file_tape_boundaries(&self) -> impl ExactSizeIterator<Item = u64> {
    let entries = self
      .tape
      .index
      .as_ref()
      .map_or(&[][..], |t| t.entries.as_slice());
    entries.iter().skip(1).map(|entry| entry.span.start)
  }

  pub(in crate::review) fn selected_file_span(&self) -> Option<Range<u64>> {
    self.file_tape_range(self.selected?)
  }

  pub(in crate::review) fn playback_row(&self) -> (Option<usize>, usize) {
    match &self.tape.index {
      Some(index) => (
        self.selected.and_then(|i| index.row(i)),
        index.entries.len(),
      ),
      None => (self.row(), self.visible_count()),
    }
  }

  pub(super) fn file_tape_range(&self, file: usize) -> Option<Range<u64>> {
    Some(self.tape.index.as_ref()?.entry(file)?.span.clone())
  }

  pub(super) fn file_tape_point(&self, tape_ms: u64) -> Option<(usize, u64)> {
    self.tape.index.as_ref()?.at(tape_ms)
  }
}

impl Review {
  pub(in crate::review) fn set_file_tape(&mut self, enabled: bool, cx: &mut Context<Self>) {
    if self.files.tape.enabled == enabled || !self.files.active() {
      return;
    }
    self.clear_skim(cx);
    self.files.tape.enabled = enabled;
    self.rebuild_file_index(cx);
    cx.notify();
  }

  pub(super) fn finish_file_tape(&mut self, cx: &mut Context<Self>) {
    let files = &self.files;
    let index = Index::new(files.visible.iter().filter_map(|&i| {
      let file = &files.sources.items[i];
      let info = self.thumbnails.file_info(file.path.as_deref()?)?;
      Some((i, file.name.as_str(), info))
    }));
    let viewport = Viewport::fit(index.duration);
    self.files.tape.index = Some(index);
    self.reset_file_tape_viewport(viewport, cx);
  }

  pub(in crate::review) fn file_tape_position(&self) -> Option<u64> {
    let entry = self
      .files
      .tape
      .index
      .as_ref()?
      .entry(self.files.selected?)?;
    self
      .snapshot
      .ready
      .then(|| entry.position(self.file_time()))
  }

  pub(in crate::review) fn skim_file_tape(
    &mut self,
    tape_ms: u64,
    agent: bool,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if !agent && self.skim.pinned() {
      return Ok(());
    }
    let index = self
      .files
      .tape
      .index
      .as_ref()
      .ok_or("Enable File Tape and wait for the recordings.")?;
    let (file, at) = index
      .at(tape_ms)
      .filter(|_| tape_ms < index.duration)
      .ok_or("Choose a preview time before the end of the File Tape.")?;
    self.start_tape_skim(skim::Item::FileTape(file), at, agent, cx)
  }

  pub(super) fn file_tape_edge(&mut self, last: bool, cx: &mut Context<Self>) {
    if let Some(index) = &self.files.tape.index {
      let time = if last { index.duration } else { 0 };
      let _ = self.seek_file_tape(time, cx);
    }
  }

  fn file_tape_preview(&self) -> Option<u64> {
    let (file, at) = self.skim.file_target()?;
    let entry = self.files.tape.index.as_ref()?.entry(file)?;
    Some(entry.position(at))
  }

  pub(super) fn file_tape_state(&self) -> Value {
    if !self.files.file_tape_enabled() {
      return Value::Null;
    }
    let Some(index) = &self.files.tape.index else {
      return json!({"status":"reading","remaining":self.files.headers.remaining});
    };
    let view = self.projected_viewport();
    let section = |file| index.row(file).map(|row| row + 1);
    json!({
      "status":if index.entries.is_empty() { "empty" } else { "ready" },
      "id":index.id, "file_count":index.entries.len(),
      "skipped_count":self.files.visible.len() - index.entries.len(),
      "duration_ms":index.duration, "section":self.files.selected.and_then(section),
      "skim_section":self.skim.file_target().and_then(|(file, _)| section(file)),
      "viewport":view.start()..view.end(), "visible_files":index.visible(view).len(),
      "zoom_return": self.tape_zoom_return().map(Viewport::zoom_return),
      "tape_ms":self.file_tape_position(), "skim_ms":self.file_tape_preview(),
    })
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn info(start_ms: u64, end_ms: u64) -> FileInfo {
    FileInfo {
      start_ms,
      end_ms,
      dimensions: [160, 90],
      created_ms: None,
    }
  }

  #[test]
  fn visible_recordings_exclude_both_neighbors_at_exact_cuts() {
    let index = Index::new(
      [
        (0, "a", info(0, 2000)),
        (2, "b", info(14, 3014)),
        (4, "c", info(0, 1900)),
      ]
      .into_iter(),
    );
    let mut view = Viewport::fit(index.duration);
    assert_eq!(index.visible(view), 0..3);
    view.window_from(2000, 3000);
    assert_eq!(index.visible(view), 1..2);
    view.window_from(1999, 3002);
    assert_eq!(index.visible(view), 0..3);
  }

  #[test]
  fn recording_boundaries_use_the_incoming_track_start_and_preserve_the_last_edge() {
    let index = Index::new(
      [
        (1, "a.mp4", info(17, 503)),
        (3, "empty.mp4", info(0, 0)),
        (5, "b.mp4", info(900, 1900)),
      ]
      .into_iter(),
    );
    assert_eq!(index.duration, 1486);
    assert_eq!(index.row(3), None);
    assert_eq!(index.at(0), Some((1, 17)));
    assert_eq!(index.at(485), Some((1, 502)));
    assert_eq!(index.at(486), Some((5, 900)));
    assert_eq!(index.at(1486), Some((5, 1900)));
    assert_eq!(index.at(1487), None);
    for t in 0..=index.duration {
      let (file, source_ms) = index.at(t).unwrap();
      assert_eq!(index.entry(file).unwrap().position(source_ms), t);
    }
    assert!(Index::new(std::iter::empty()).at(0).is_none());
  }
}
