//! Directory entries and clip metadata have independent lifetimes. A movie
//! may have no clips, and clips may still refer to an offline movie.
mod filename_time;

use super::{Clip, Path, PathBuf, fs};
use std::collections::BTreeMap;

/// A pointer into the original JSON order. A recording can have several
/// annotations at one instant, even within the same clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileMarker {
  pub source_ms: u64,
  pub clip: usize,
  pub point: usize,
}

#[derive(Clone)]
pub(crate) struct SourceFile {
  pub name: String,
  pub filename_time: Option<String>,
  pub path: Option<PathBuf>,
  pub bytes: Option<u64>,
  modified: Option<std::time::SystemTime>,
  pub clips: Vec<usize>,
  pub markers: Vec<FileMarker>,
  pub marker_ranges: Vec<std::ops::Range<u64>>,
}

impl SourceFile {
  pub(crate) fn marker_index(&self, target: FileMarker) -> Option<usize> {
    let start = self
      .markers
      .partition_point(|m| m.source_ms < target.source_ms);
    (start..self.markers.len())
      .take_while(|&i| self.markers[i].source_ms == target.source_ms)
      .find(|&i| self.markers[i] == target)
  }

  fn index_markers(&mut self, clips: &[Clip]) {
    self.markers = self
      .clips
      .iter()
      .flat_map(|&clip| {
        clips[clip]
          .time_points
          .iter()
          .enumerate()
          .map(move |(point, entry)| FileMarker {
            source_ms: entry.time_ms,
            clip,
            point,
          })
      })
      .collect();
    // A stable sort breaks ties by the inspector's clip and point order.
    self.markers.sort_by_key(|m| m.source_ms);
    // The ruler draws the union. Keep a range visible even when its
    // bookmark is offscreen, without scanning earlier points on each tick.
    self.marker_ranges.clear();
    for m in &self.markers {
      let Some(end) = clips[m.clip].time_points[m.point].end_ms else {
        continue;
      };
      if let Some(last) = self.marker_ranges.last_mut()
        && last.end >= m.source_ms
      {
        last.end = last.end.max(end);
      } else {
        self.marker_ranges.push(m.source_ms..end);
      }
    }
  }

  pub fn is_current(&self) -> bool {
    self
      .path
      .as_deref()
      .and_then(|p| p.metadata().ok())
      .is_some_and(|m| {
        m.is_file() && self.bytes == Some(m.len()) && self.modified == m.modified().ok()
      })
  }

  pub fn unchanged(&self, other: &Self) -> bool {
    self.path.is_some()
      && self.path == other.path
      && self.bytes == other.bytes
      && self.modified == other.modified
  }
}

#[derive(Default)]
pub(crate) struct SourceFiles {
  pub items: Vec<SourceFile>,
  pub error: Option<String>,
  pub unclipped_count: usize,
}

fn movie(name: &str) -> bool {
  let Some((_, extension)) = name.rsplit_once('.') else {
    return false;
  };
  !name.starts_with('.')
    && matches!(
      extension.to_ascii_lowercase().as_str(),
      "mov" | "mp4" | "m4v" | "mxf" | "avi" | "mts" | "m2ts" | "mkv" | "webm" | "3gp"
    )
}

impl Clip {
  // Relinking can rename a movie without changing the original clip JSON.
  pub(crate) fn recording_name(&self) -> &str {
    if self.image_sha256.is_some() {
      return &self.source_file;
    }
    self
      .linked_source
      .as_deref()
      .and_then(Path::file_name)
      .and_then(|s| s.to_str())
      .unwrap_or(&self.source_file)
  }
}

impl SourceFiles {
  pub fn scan(root: Option<&Path>, clips: &[Clip]) -> Self {
    let mut links = BTreeMap::new();
    for (i, clip) in clips.iter().enumerate() {
      if clip.image_sha256.is_some() {
        continue;
      }
      let name = clip.recording_name();
      let file = links.entry(name.to_owned()).or_insert_with(|| SourceFile {
        name: name.into(),
        filename_time: filename_time::read(name),
        path: clip
          .linked_source
          .clone()
          .or_else(|| root.and_then(|dir| clip.media_path(dir).ok())),
        bytes: None,
        modified: None,
        clips: Vec::new(),
        markers: Vec::new(),
        marker_ranges: Vec::new(),
      });
      file.clips.push(i);
    }
    for file in links.values_mut() {
      file
        .clips
        .sort_by_key(|&i| (clips[i].start_ms, clips[i].end_ms, &clips[i].segment_id));
      file.index_markers(clips);
    }
    Self::read_folder(root, links)
  }

  /// Pass only the per-file links to the worker. Descriptions, camera
  /// samples and grading metadata stay with the clip library.
  pub fn rescan(&self, root: Option<PathBuf>) -> impl FnOnce() -> Self + Send + 'static {
    let links = self
      .items
      .iter()
      .filter(|f| !f.clips.is_empty())
      .map(|f| (f.name.clone(), f.clone()))
      .collect();
    move || Self::read_folder(root.as_deref(), links)
  }

  // Use directory metadata only. A camera card may hold hours of video.
  fn read_folder(root: Option<&Path>, mut by_name: BTreeMap<String, SourceFile>) -> Self {
    let mut error = None;
    if let Some(root) = root {
      match fs::read_dir(root) {
        Err(e) => error = Some(format!("Could not read the media folder ({})", e.kind())),
        Ok(entries) => {
          for entry in entries {
            let Ok(entry) = entry else {
              error = Some("Some folder entries could not be read.".into());
              continue;
            };
            let Ok(name) = entry.file_name().into_string() else {
              continue;
            };
            if !movie(&name) || !entry.file_type().is_ok_and(|t| t.is_file()) {
              continue;
            }
            let file = by_name.entry(name.clone()).or_insert_with(|| SourceFile {
              filename_time: filename_time::read(&name),
              name,
              path: None,
              bytes: None,
              modified: None,
              clips: Vec::new(),
              markers: Vec::new(),
              marker_ranges: Vec::new(),
            });
            file.path.get_or_insert_with(|| entry.path());
          }
        }
      }
    }
    let mut items = Vec::with_capacity(by_name.len());
    let mut unclipped_count = 0;
    for mut file in by_name.into_values() {
      let metadata = file
        .path
        .as_deref()
        .and_then(|p| p.metadata().ok())
        .filter(|m| m.is_file());
      file.bytes = metadata.as_ref().map(|m| m.len());
      file.modified = metadata.and_then(|m| m.modified().ok());
      if file.bytes.is_none() {
        file.path = None;
      }
      if file.clips.is_empty() {
        unclipped_count += 1
      }
      items.push(file);
    }
    Self {
      items,
      error,
      unclipped_count,
    }
  }

  pub fn find(&self, name: &str) -> Option<usize> {
    self
      .items
      .binary_search_by(|file| file.name.as_str().cmp(name))
      .ok()
  }

  pub fn link_clip(&mut self, file: usize, clips: &[Clip], index: usize) {
    let list = &mut self.items[file].clips;
    if list.is_empty() {
      self.unclipped_count -= 1;
    }
    let key = |i: usize| (clips[i].start_ms, clips[i].end_ms, &clips[i].segment_id);
    let position = list.partition_point(|&i| key(i) < key(index));
    list.insert(position, index);
    if !clips[index].time_points.is_empty() {
      self.items[file].index_markers(clips);
    }
  }

  pub fn containing(&self, clip: usize) -> Option<usize> {
    self.items.iter().position(|f| f.clips.contains(&clip))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn clip(id: &str, name: &str, start: u64) -> Clip {
    serde_json::from_value(serde_json::json!({
      "schema_version":1,"source_collection":"camera","source_file":name,
      "segment_id":id,"start_ms":start,"end_ms":start+200,"description":"Frame",
      "image_quality":{"score":3,"reason":"Clear"}
    }))
    .unwrap()
  }

  #[test]
  fn file_marker_ranges_are_merged_without_losing_individual_points() {
    let mut a = clip("a", "video.mov", 100);
    let mut b = clip("b", "video.mov", 180);
    let point = |time_ms, end_ms| crate::library::TimePoint {
      time_ms,
      end_ms,
      description: "Action".into(),
    };
    a.time_points = vec![
      point(190, None),
      point(150, Some(200)),
      point(270, Some(295)),
    ];
    b.time_points = vec![
      point(190, Some(230)),
      point(230, Some(260)),
      point(191, Some(195)),
    ];
    let clips = [a, b];
    let mut files = SourceFiles::scan(None, &clips[..1]);
    assert_eq!(files.items[0].marker_ranges, [150..200, 270..295]);
    files.link_clip(0, &clips, 1);
    let file = &files.items[0];
    assert_eq!(file.marker_ranges, [150..260, 270..295]);
    assert_eq!(
      file
        .markers
        .iter()
        .map(|m| (m.clip, m.point))
        .collect::<Vec<_>>(),
      [(0, 1), (0, 0), (1, 0), (1, 2), (1, 1), (0, 2)]
    );
    let reload = files.rescan(None)();
    assert_eq!(reload.items[0].markers, file.markers);
    assert_eq!(reload.items[0].marker_ranges, file.marker_ranges);
  }

  #[test]
  fn file_membership_follows_real_movies_and_keeps_unclipped_and_offline_rows() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    for name in [
      "one.MP4",
      "two.mov",
      "one.LRF",
      ".hidden.mp4",
      "audio.wav",
      "thumb.jpg",
    ] {
      fs::write(root.join(name), [0u8; 7]).unwrap();
    }
    fs::create_dir(root.join("folder.mp4")).unwrap();
    let mut earlier = clip("early", "old-name.mp4", 100);
    earlier.linked_source = Some(root.join("one.MP4"));
    let clips = [
      clip("late", "one.MP4", 500),
      earlier,
      clip("missing", "offline.mov", 20),
    ];
    let files = SourceFiles::scan(Some(root), &clips);
    assert!(files.error.is_none());
    assert_eq!(files.items.len(), 3);
    let one = &files.items[files.containing(0).unwrap()];
    assert_eq!(one.name, "one.MP4");
    assert_eq!(one.clips, [1, 0]);
    assert_eq!(one.bytes, Some(7));
    assert!(files.items[files.containing(2).unwrap()].path.is_none());
    assert!(
      files
        .items
        .iter()
        .any(|f| f.name == "two.mov" && f.clips.is_empty())
    );
    assert_eq!(SourceFiles::scan(Some(root), &[]).items.len(), 2);
    assert!(
      SourceFiles::scan(None, &clips)
        .items
        .iter()
        .any(|f| f.name == "offline.mov")
    );
  }
}
