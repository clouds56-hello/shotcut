//! The directory is the stable filename index. Only the visible rows change
//! order. In particular, a loaded player, marks and clip links all keep
//! referring to the same directory entry when its position changes.
use super::*;
use crate::thumbnails::FileInfo;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum Field {
  #[default]
  Name,
  Duration,
  Created,
  Size,
  Clips,
  FilenameTime,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Direction {
  #[default]
  Asc,
  Desc,
}

#[derive(Clone, Copy, Debug, Default, Serialize, PartialEq, Eq)]
pub(in crate::review) struct Sort {
  pub(super) by: Field,
  pub(super) direction: Direction,
}

impl Sort {
  fn needs_headers(self) -> bool {
    matches!(self.by, Field::Duration | Field::Created)
  }

  fn apply(self, rows: &mut [usize], sources: &SourceFiles, thumbnails: &Thumbnails) {
    // The directory index is also the tie-breaker. Missing values go last
    // in both directions. Fetch each video's metadata only once per sort.
    let info = |i: usize| thumbnails.file_info(sources.items[i].path.as_deref()?);
    match self.by {
      Field::Name => match self.direction {
        Direction::Asc => rows.sort_unstable(),
        Direction::Desc => rows.sort_unstable_by_key(|&i| Reverse(i)),
      },
      Field::Size => sort_values(rows, self.direction, |i| sources.items[i].bytes),
      Field::Clips => sort_values(rows, self.direction, |i| Some(sources.items[i].clips.len())),
      Field::Duration => sort_values(rows, self.direction, |i| {
        let m = info(i)?;
        Some(m.end_ms - m.start_ms)
      }),
      Field::Created => sort_values(rows, self.direction, |i| info(i)?.created_ms),
      Field::FilenameTime => sort_values(rows, self.direction, |i| {
        sources.items[i].filename_time.as_deref()
      }),
    }
  }
}

fn sort_values<T: Ord>(rows: &mut [usize], direction: Direction, get: impl Fn(usize) -> Option<T>) {
  match direction {
    Direction::Asc => rows.sort_by_cached_key(|&i| {
      let value = get(i);
      (value.is_none(), value, i)
    }),
    Direction::Desc => rows.sort_by_cached_key(|&i| (Reverse(get(i)), i)),
  }
}

#[derive(Default)]
pub(super) struct Headers {
  task: Option<Task<()>>,
  pub(super) remaining: usize,
}

impl Browser {
  pub(super) fn clear_index(&mut self) {
    // Dropping the owner also cancels publication from an old folder/filter.
    self.headers = Headers::default();
    self.tape.clear();
  }

  pub(in crate::review) fn reading_headers(&self) -> bool {
    self.headers.remaining > 0
  }

  pub(in crate::review) fn sorting_files(&self) -> bool {
    self.sort.needs_headers() && self.reading_headers()
  }

  pub(super) fn order_rows(&mut self, thumbnails: &Thumbnails) {
    self
      .sort
      .apply(&mut self.visible, &self.sources, thumbnails);
    self.row_by_file.clear();
    self.row_by_file.extend(
      self
        .visible
        .iter()
        .copied()
        .enumerate()
        .map(|(row, i)| (i, row)),
    );
  }
}

impl Review {
  pub(super) fn sort_files(&mut self, sort: Sort, cx: &mut Context<Self>) -> Result<(), String> {
    if !self.files.active() {
      return Err("Open Files before changing the recording order.".into());
    }
    self.files.sort_open = false;
    if self.files.sort != sort {
      self.files.sort = sort;
      self
        .files
        .scroll_request
        .set(Some(pool::ScrollRequest::First));
      self.clear_skim(cx);
      if !sort.needs_headers() {
        self.files.order_rows(&self.thumbnails);
        self.files.rows_generation += 1;
      }
      self.rebuild_file_index(cx);
    }
    cx.notify();
    Ok(())
  }

  // File Tape, duration and creation time share the same background pass.
  // The other sorts use only the directory index and clip links.
  pub(super) fn rebuild_file_index(&mut self, cx: &mut Context<Self>) {
    if !self.files.active() {
      return;
    }
    if self.files.file_tape_enabled() || self.files.file_tape_id().is_some() {
      self.tape.reset_clip();
    }
    self.files.clear_index();
    let mut paths = Vec::new();
    if self.files.file_tape_enabled() || self.files.sort.needs_headers() {
      for &i in &self.files.visible {
        if let Some(path) = self.files.path(i)
          && self.thumbnails.file_info(path).is_none()
        {
          paths.push(path.to_owned());
        }
      }
    }
    if paths.is_empty() {
      self.finish_file_index(cx);
      return;
    }
    self.files.headers.remaining = paths.len();
    self.files.headers.task = Some(cx.spawn(async move |view, cx| {
      for chunk in paths.chunks(8) {
        let batch = chunk.to_vec();
        let results = cx
          .background_spawn(async move {
            batch
              .into_iter()
              .filter_map(|path| {
                let asset = media::prepare_file(&path).ok()?;
                Some((path, FileInfo::from(&asset)))
              })
              .collect::<Vec<_>>()
          })
          .await;
        if view
          .update(cx, |v, cx| {
            for (path, info) in results {
              v.thumbnails.remember_file_info(&path, info);
            }
            v.files.headers.remaining -= chunk.len();
            if v.files.headers.remaining == 0 {
              v.finish_file_index(cx);
            }
            cx.notify();
          })
          .is_err()
        {
          break;
        }
      }
    }));
  }

  fn finish_file_index(&mut self, cx: &mut Context<Self>) {
    // Publish one final order, never move a row under the pointer after each
    // batch. Preserve the source view when the selected file changes row.
    if self.files.sort.needs_headers() {
      self.files.order_rows(&self.thumbnails);
      self.files.rows_generation += 1;
    }
    if self.files.file_tape_enabled() {
      self.finish_file_tape(cx);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn missing_metadata_stays_last_and_equal_keys_keep_filename_order() {
    let keys = [None, Some(22), None, Some(3), Some(22)];
    let mut rows = [3, 2, 4, 1, 0];
    sort_values(&mut rows, Direction::Desc, |i| keys[i]);
    assert_eq!(rows, [1, 4, 3, 0, 2]);
    sort_values(&mut rows, Direction::Asc, |i| keys[i]);
    assert_eq!(rows, [3, 1, 4, 0, 2]);
  }
}
