use super::{Position, picks::Picks};
use crate::{
  decisions::{self, Decision},
  library::Clip,
};
use std::{
  collections::{BTreeMap, HashSet},
  path::{Path, PathBuf},
  sync::mpsc::{self, Receiver, Sender},
  thread::{self, JoinHandle},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Change {
  pub index: usize,
  pub before: Option<Decision>,
  pub after: Option<Decision>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
  Undo,
  Redo,
}

struct Write {
  change: Change,
  clip: Clip,
}

// A single writer keeps rapid edits in order. It owns no UI resources and
// drains all accepted edits before the library is refreshed or closed.
struct Writer {
  sender: Sender<Option<Write>>,
  replies: Receiver<(usize, Result<(), String>)>,
  thread: Option<JoinHandle<()>>,
}

impl Writer {
  fn new(directory: PathBuf) -> Self {
    let (sender, jobs) = mpsc::channel::<Option<Write>>();
    let (results, replies) = mpsc::channel();
    let thread = thread::spawn(move || {
      let mut blocked = HashSet::new();
      while let Ok(Some(Write { change, clip })) = jobs.recv() {
        let index = change.index;
        // A queued change may have been based on an edit that failed.
        let result = if blocked.contains(&index) {
          Err("An earlier change to this clip failed.".to_string())
        } else {
          decisions::save(&directory, &clip, change.before, change.after).map_err(|error| {
            blocked.insert(index);
            error.to_string()
          })
        };
        let _ = results.send((index, result));
      }
    });
    Self {
      sender,
      replies,
      thread: Some(thread),
    }
  }

  fn finish(&mut self) {
    if let Some(thread) = self.thread.take() {
      let _ = self.sender.send(None);
      let _ = thread.join();
    }
  }
}

impl Drop for Writer {
  fn drop(&mut self) {
    self.finish();
  }
}

#[derive(Default)]
pub(crate) struct Store {
  values: Vec<Option<Decision>>,
  pub(super) picks: Picks,
  errors: BTreeMap<usize, String>,
  directory: PathBuf,
  writer: Option<Writer>,
  pending: usize,
  undo: Vec<(Change, Position)>,
  redo: Vec<(Change, Position)>,
}

impl Store {
  pub(crate) fn load(directory: &Path, clips: &[Clip]) -> Self {
    let mut store = Self {
      directory: directory.to_owned(),
      ..Self::default()
    };
    for clip in clips {
      store.include_clip(clip);
    }
    store
  }

  pub(crate) fn include_clip(&mut self, clip: &Clip) {
    let index = self.values.len();
    let value = decisions::load(&self.directory, clip).unwrap_or_else(|error| {
      self.errors.insert(index, error.to_string());
      None
    });
    if value == Some(Decision::Pick) {
      self.picks.insert(index, clip);
    }
    self.values.push(value);
  }

  pub(crate) fn get(&self, index: usize) -> Option<Decision> {
    self.values.get(index).copied().flatten()
  }

  pub(crate) fn blocked(&self, index: usize) -> bool {
    self.errors.contains_key(&index)
  }

  pub(crate) fn error(&self) -> Option<(usize, &str)> {
    let (&index, error) = self.errors.first_key_value()?;
    Some((index, error))
  }

  pub(crate) fn saving(&self) -> bool {
    self.pending > 0
  }

  pub(super) fn apply(&mut self, clip: &Clip, change: Change, position: Position) -> bool {
    if !self.write(clip, change) {
      return false;
    }
    self.undo.push((change, position));
    self.redo.clear();
    true
  }

  pub(super) fn next(&self, step: Step) -> Option<Change> {
    match step {
      Step::Undo => self.undo.last().map(|(change, _)| Change {
        index: change.index,
        before: change.after,
        after: change.before,
      }),
      Step::Redo => self.redo.last().map(|(change, _)| *change),
    }
  }

  pub(super) fn revisit(&mut self, clips: &[Clip], step: Step) -> Option<(Change, Position)> {
    let change = self.next(step)?;
    if !self.write(clips.get(change.index)?, change) {
      return None;
    }
    let (from, to) = match step {
      Step::Undo => (&mut self.undo, &mut self.redo),
      Step::Redo => (&mut self.redo, &mut self.undo),
    };
    let entry = from.pop()?;
    to.push(entry);
    Some((change, entry.1))
  }

  fn write(&mut self, clip: &Clip, change: Change) -> bool {
    if self.blocked(change.index) || self.get(change.index) != change.before {
      return false;
    }
    let writer = self
      .writer
      .get_or_insert_with(|| Writer::new(self.directory.clone()));
    if writer
      .sender
      .send(Some(Write {
        change,
        clip: clip.clone(),
      }))
      .is_err()
    {
      self
        .errors
        .insert(change.index, "The flag writer stopped.".into());
      return false;
    }
    self.pending += 1;
    self.values[change.index] = change.after;
    if change.after == Some(Decision::Pick) {
      self.picks.insert(change.index, clip);
    } else {
      self.picks.remove(change.index);
    }
    true
  }

  pub(crate) fn finish(&mut self) {
    if let Some(writer) = &mut self.writer {
      writer.finish();
      self.poll();
      self.writer = None;
    }
  }

  // Report which optimistic updates must be removed from the UI.
  pub(crate) fn poll(&mut self) -> Vec<usize> {
    let mut failed = Vec::new();
    let Some(writer) = &self.writer else {
      return failed;
    };
    while let Ok((index, result)) = writer.replies.try_recv() {
      self.pending -= 1;
      if let Err(error) = result {
        self.errors.entry(index).or_insert(error);
        self.values[index] = None;
        self.picks.remove(index);
        self.undo.retain(|(change, _)| change.index != index);
        self.redo.retain(|(change, _)| change.index != index);
        failed.push(index);
      }
    }
    failed
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::decisions::Decision::*;
  use serde_json::json;
  use tempfile::tempdir;

  fn sample(id: &str) -> Clip {
    serde_json::from_value(json!({
      "schema_version": 1, "segment_id": id,
      "source_file": "clip.mp4", "source_collection": "example",
      "start_ms": 300, "end_ms": 4800, "description": "Pan",
      "image_quality": {"score": 3, "reason": "Soft"}
    }))
    .unwrap()
  }

  #[test]
  fn pick_list_follows_source_order_and_only_shares_source_intervals() {
    let directory = tempdir().unwrap();
    let mut clips = [sample("a"), sample("b"), sample("c"), sample("d")];
    clips[2].start_ms = 5100;
    clips[2].end_ms = 6350;
    let mut store = Store::load(directory.path(), &clips);
    assert!(store.picks.json().is_none());
    for (index, after) in [(2, Pick), (1, Reject), (0, Pick), (3, Maybe)] {
      let change = Change {
        index,
        before: None,
        after: Some(after),
      };
      assert!(store.apply(&clips[index], change, Position::default()));
    }
    store.finish();
    let output = |store: &Store| {
      serde_json::from_str::<serde_json::Value>(&store.picks.json().unwrap()).unwrap()
    };
    let expected = json!({
      "schema_version": 1,
      "total_duration_ms": 5750,
      "picks": [
        {"segment_id":"a", "source_file":"clip.mp4", "start_ms":300, "end_ms":4800},
        {"segment_id":"c", "source_file":"clip.mp4", "start_ms":5100, "end_ms":6350}
      ]
    });
    assert_eq!(output(&store), expected);
    assert_eq!(output(&Store::load(directory.path(), &clips)), expected);
    store.revisit(&clips, Step::Undo).unwrap();
    store.revisit(&clips, Step::Undo).unwrap();
    assert_eq!(output(&store)["total_duration_ms"], 1250);
    store.revisit(&clips, Step::Redo).unwrap();
    assert_eq!(output(&store), expected);
  }

  #[test]
  fn closing_drains_pending_changes_in_order() {
    let directory = tempdir().unwrap();
    let clips = [sample("a"), sample("b")];
    let mut store = Store::load(directory.path(), &clips);
    for (index, after) in [
      (0, Some(Maybe)),
      (0, Some(Reject)),
      (1, Some(Pick)),
      (0, None),
    ] {
      let change = Change {
        index,
        before: store.get(index),
        after,
      };
      assert!(store.apply(&clips[index], change, Position::default()));
    }
    drop(store);
    let saved = Store::load(directory.path(), &clips);
    assert_eq!(saved.values, [None, Some(Pick)]);
    assert!(saved.errors.is_empty());
  }

  #[test]
  fn a_conflict_blocks_later_edits_to_that_clip_only() {
    let directory = tempdir().unwrap();
    let clips = [sample("a"), sample("b")];
    let mut store = Store::load(directory.path(), &clips);
    decisions::save(directory.path(), &clips[0], None, Some(Pick)).unwrap();
    for (index, after) in [(0, Some(Reject)), (0, Some(Pick)), (1, Some(Maybe))] {
      let change = Change {
        index,
        before: store.get(index),
        after,
      };
      assert!(store.apply(&clips[index], change, Position::default()));
    }
    store.finish();
    assert!(store.blocked(0));
    assert!(store.picks.json().is_none());
    assert_eq!(store.undo.len(), 1);
    assert_eq!(store.next(Step::Undo).unwrap().index, 1);
    assert_eq!(store.get(0), None);
    assert_eq!(store.get(1), Some(Maybe));
    let mut counts = crate::review::flags::Counts::default();
    for index in 0..clips.len() {
      counts.include(&store, index);
    }
    for filter in crate::review::flags::Filter::ALL {
      let matched = (0..clips.len())
        .filter(|&i| filter.matches(&store, i))
        .count();
      assert_eq!(counts.count(filter), matched);
    }
    assert!(!store.saving());
    let saved = Store::load(directory.path(), &clips);
    assert_eq!(saved.values, [Some(Pick), Some(Maybe)]);
  }

  #[test]
  fn undo_redo_and_branching_write_the_final_flag_for_each_clip() {
    let directory = tempdir().unwrap();
    let clips = [sample("first"), sample("second")];
    let mut store = Store::load(directory.path(), &clips);
    for (index, after) in [(0, Some(Pick)), (1, Some(Reject)), (0, None)] {
      let change = Change {
        index,
        before: store.get(index),
        after,
      };
      assert!(store.apply(&clips[index], change, Position::default()));
    }
    assert_eq!(store.revisit(&clips, Step::Undo).unwrap().0.index, 0);
    assert_eq!(store.revisit(&clips, Step::Undo).unwrap().0.index, 1);
    assert_eq!(store.values, [Some(Pick), None]);
    assert_eq!(store.revisit(&clips, Step::Redo).unwrap().0.index, 1);
    assert_eq!(store.values, [Some(Pick), Some(Reject)]);
    assert!(store.apply(
      &clips[1],
      Change {
        index: 1,
        before: Some(Reject),
        after: Some(Maybe)
      },
      Position::default()
    ));
    assert!(store.next(Step::Redo).is_none());
    store.finish();
    assert!(store.errors.is_empty(), "{:?}", store.errors);
    let reloaded = Store::load(directory.path(), &clips);
    assert_eq!(reloaded.values, [Some(Pick), Some(Maybe)]);
    assert!(reloaded.errors.is_empty());
    assert!(reloaded.next(Step::Undo).is_none());
  }
}
