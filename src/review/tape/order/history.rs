use std::{collections::HashSet, ops::Range};

pub(super) type Shot = (usize, Range<u64>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Focus {
  Row(usize),
  Playhead,
}

struct Trim {
  row: usize,
  before: Range<u64>,
  after: Range<u64>,
}

enum Edit {
  Effects,
  Move { from: usize, to: usize },
  Remove { shot: Shot, row: usize },
  Trim(Vec<Trim>),
}

#[derive(Default)]
pub(super) struct History {
  edits: Vec<Edit>,
  // Unchanged decisions share storage across order and trim operations.
  effects: Vec<std::sync::Arc<crate::effects::Recipe>>,
  saved_effects: Option<std::sync::Arc<crate::effects::Recipe>>,
  cursor: usize,
  saved: Vec<Shot>,
  // A single expected layout guards against stale callers, including changes
  // to rows outside a trim or a missing neighbor when undoing a removal.
  current: Vec<Shot>,
  dirty: bool,
}

fn valid_intervals(order: &[Shot]) -> bool {
  let mut total = 0u64;
  for (_, range) in order {
    if range.is_empty() {
      return false;
    }
    let Some(next) = total.checked_add(range.end - range.start) else {
      return false;
    };
    total = next;
  }
  !order.is_empty()
}

fn move_shot(order: &mut [Shot], from: usize, to: usize) -> usize {
  if from < to {
    order[from..=to].rotate_left(1);
  } else {
    order[to..=from].rotate_right(1);
  }
  to
}

fn remove_shot(order: &mut Vec<Shot>, row: usize) -> usize {
  order.remove(row);
  row.min(order.len() - 1)
}

impl Edit {
  fn undo(&self, order: &mut Vec<Shot>) -> Focus {
    match self {
      Self::Effects => Focus::Playhead,
      Self::Move { from, to } => Focus::Row(move_shot(order, *to, *from)),
      Self::Remove { shot, row } => {
        order.insert(*row, shot.clone());
        Focus::Row(*row)
      }
      Self::Trim(changes) => {
        for change in changes {
          order[change.row].1 = change.before.clone();
        }
        Focus::Playhead
      }
    }
  }

  fn redo(&self, order: &mut Vec<Shot>) -> Focus {
    match self {
      Self::Effects => Focus::Playhead,
      Self::Move { from, to } => Focus::Row(move_shot(order, *from, *to)),
      Self::Remove { row, .. } => Focus::Row(remove_shot(order, *row)),
      Self::Trim(changes) => {
        for change in changes {
          order[change.row].1 = change.after.clone();
        }
        Focus::Playhead
      }
    }
  }
}

impl History {
  pub fn initialize(&mut self, recipe: &crate::effects::Recipe) {
    if self.effects.is_empty() {
      let baseline = std::sync::Arc::new(recipe.clone());
      self.saved_effects = Some(baseline.clone());
      self.effects.push(baseline);
    }
  }
  pub fn patch(&mut self, shots: &[Shot]) -> bool {
    if !self.begin(shots) {
      return false;
    }
    self.record(Edit::Effects);
    true
  }
  pub fn store_effects(&mut self, recipe: crate::effects::Recipe) {
    if recipe != *self.effects[self.cursor] {
      self.effects[self.cursor] = std::sync::Arc::new(recipe);
    }
  }
  pub fn effects(&self) -> &crate::effects::Recipe {
    &self.effects[self.cursor]
  }

  pub fn apply(&mut self, order: &mut [Shot], from: usize, to: usize) -> bool {
    if from == to || from >= order.len() || to >= order.len() || !self.begin(order) {
      return false;
    }
    move_shot(order, from, to);
    self.record(Edit::Move { from, to });
    true
  }

  pub fn remove(&mut self, order: &mut Vec<Shot>, row: usize) -> Option<usize> {
    let shot = order.get(row)?;
    if order.len() == 1 || !self.begin(order) {
      return None;
    }
    self.record(Edit::Remove {
      shot: shot.clone(),
      row,
    });
    Some(remove_shot(order, row))
  }

  // Compare supplies the complete layouts on either side of a single edit.
  // Validate all rows before touching the saved baseline or the redo branch.
  pub fn trim(&mut self, before: &[Shot], after: &[Shot]) -> bool {
    if before.len() != after.len() || !valid_intervals(after) {
      return false;
    }
    let mut changes = Vec::new();
    for (row, ((index, old), (next, new))) in before.iter().zip(after).enumerate() {
      if index != next {
        return false;
      }
      if old != new {
        changes.push(Trim {
          row,
          before: old.clone(),
          after: new.clone(),
        });
      }
    }
    if changes.is_empty() || !self.begin(before) {
      return false;
    }
    self.record(Edit::Trim(changes));
    true
  }

  pub fn undo(&mut self, order: &mut Vec<Shot>) -> Option<Focus> {
    let index = self.cursor.checked_sub(1)?;
    if *order != self.current {
      return None;
    }
    let edit = &self.edits[index];
    let focus = edit.undo(order);
    edit.undo(&mut self.current);
    self.cursor = index;
    self.dirty = self.current != self.saved;
    Some(focus)
  }

  pub fn redo(&mut self, order: &mut Vec<Shot>) -> Option<Focus> {
    let edit = self.edits.get(self.cursor)?;
    if *order != self.current {
      return None;
    }
    let focus = edit.redo(order);
    edit.redo(&mut self.current);
    self.cursor += 1;
    self.dirty = self.current != self.saved;
    Some(focus)
  }

  pub fn can_undo(&self) -> bool {
    self.cursor > 0
  }

  pub fn can_redo(&self) -> bool {
    self.cursor < self.edits.len()
  }

  pub fn mark_saved(&mut self) {
    self.saved_effects = self.effects.get(self.cursor).cloned();
    self.saved.clone_from(&self.current);
    self.dirty = false;
  }

  pub fn dirty(&self) -> bool {
    self.dirty || self.effects.get(self.cursor) != self.saved_effects.as_ref()
  }

  fn begin(&mut self, order: &[Shot]) -> bool {
    if !self.current.is_empty() {
      return order == self.current;
    }
    let mut seen = HashSet::with_capacity(order.len());
    if !valid_intervals(order) || !order.iter().all(|(index, _)| seen.insert(*index)) {
      return false;
    }
    self.saved.extend_from_slice(order);
    self.current.extend_from_slice(order);
    true
  }

  fn record(&mut self, edit: Edit) {
    self.edits.truncate(self.cursor);
    self.effects.truncate(self.cursor + 1);
    if let Some(prev) = self.effects.last().cloned() {
      self.effects.push(prev)
    }
    edit.redo(&mut self.current);
    self.edits.push(edit);
    self.cursor += 1;
    self.dirty = self.current != self.saved;
  }
}

#[cfg(test)]
mod tests {
  use super::{Focus::*, *};

  fn shots<const N: usize>(indices: [usize; N]) -> Vec<Shot> {
    indices
      .into_iter()
      .map(|index| {
        let start = index as u64 * 100;
        (index, start..start + 90)
      })
      .collect()
  }

  #[test]
  fn moves_preserve_neighbors_and_focus_the_moved_shot() {
    let mut history = History::default();
    let mut order = shots([8, 2, 13, 5]);
    assert!(!history.dirty());
    assert!(history.apply(&mut order, 0, 3));
    assert_eq!(order, shots([2, 13, 5, 8]));
    assert!(history.apply(&mut order, 2, 0));
    assert_eq!(order, shots([5, 2, 13, 8]));
    assert_eq!(history.undo(&mut order), Some(Row(2)));
    assert_eq!(history.undo(&mut order), Some(Row(0)));
    assert_eq!(order, shots([8, 2, 13, 5]));
    assert!(!history.dirty());
    assert_eq!(history.redo(&mut order), Some(Row(3)));
    assert_eq!(history.redo(&mut order), Some(Row(0)));
    assert_eq!(order, shots([5, 2, 13, 8]));
  }

  #[test]
  fn saving_keeps_undo_and_redo_and_manual_restoration_is_clean() {
    let mut history = History::default();
    let mut order = shots([4, 6, 9]);
    assert!(history.apply(&mut order, 0, 2));
    assert!(history.apply(&mut order, 0, 1));
    assert_eq!(history.undo(&mut order), Some(Row(0)));
    history.mark_saved();
    assert!(history.can_undo() && history.can_redo());
    assert!(!history.dirty());
    assert_eq!(history.redo(&mut order), Some(Row(1)));
    assert!(history.dirty());
    assert_eq!(history.undo(&mut order), Some(Row(0)));
    assert!(!history.dirty());
    assert_eq!(history.undo(&mut order), Some(Row(0)));
    assert!(history.dirty());
    assert!(history.apply(&mut order, 1, 0));
    assert!(!history.can_redo());
    assert!(history.dirty());
    assert!(history.apply(&mut order, 2, 1));
    assert_eq!(order, shots([6, 9, 4]));
    assert!(!history.dirty());
  }

  #[test]
  fn invalid_moves_leave_the_order_and_history_untouched() {
    let mut history = History::default();
    let mut order = shots([42, 17, 3]);
    assert!(!history.apply(&mut [], 0, 1));
    assert_eq!(history.undo(&mut order), None);
    assert!(history.apply(&mut order, 0, 1));
    assert_eq!(history.redo(&mut order), None);
    assert_eq!(history.undo(&mut shots([17, 42])), None);
    assert_eq!(history.undo(&mut shots([17, 3, 42])), None);
    assert_eq!(history.undo(&mut order), Some(Row(0)));
    for (from, to) in [(1, 1), (3, 0), (0, usize::MAX)] {
      assert!(!history.apply(&mut order, from, to));
    }
    assert_eq!(order, shots([42, 17, 3]));
    assert!(!history.can_undo() && history.can_redo());
    assert!(!history.dirty());
    assert_eq!(history.redo(&mut order), Some(Row(1)));
  }

  #[test]
  fn removal_focus_follows_the_neighbor_and_restores_the_original_row() {
    let mut history = History::default();
    let mut order = shots([7, 4, 12]);
    assert_eq!(history.remove(&mut order, 1), Some(1));
    assert_eq!(order, shots([7, 12]));
    assert!(history.dirty());
    assert_eq!(history.remove(&mut order, 1), Some(0));
    assert_eq!(history.remove(&mut order, 0), None);
    assert_eq!(order, shots([7]));
    assert_eq!(history.undo(&mut order), Some(Row(1)));
    assert_eq!(order, shots([7, 12]));
    assert_eq!(history.undo(&mut order), Some(Row(1)));
    assert_eq!(order, shots([7, 4, 12]));
    assert!(!history.dirty());
    assert_eq!(history.redo(&mut order), Some(Row(1)));
    assert_eq!(history.redo(&mut order), Some(Row(0)));
    assert_eq!(order, shots([7]));
  }

  #[test]
  fn moving_after_removal_branches_from_the_saved_shorter_order() {
    let mut history = History::default();
    let mut order = shots([6, 2, 9]);
    assert_eq!(history.remove(&mut order, 0), Some(0));
    history.mark_saved();
    assert_eq!(history.undo(&mut order), Some(Row(0)));
    assert!(history.dirty());
    assert_eq!(history.redo(&mut order), Some(Row(0)));
    assert!(!history.dirty());
    assert!(history.apply(&mut order, 1, 0));
    assert_eq!(history.undo(&mut order), Some(Row(1)));
    assert!(!history.dirty());
    assert_eq!(history.remove(&mut order, 0), Some(0));
    assert!(!history.can_redo());
    assert_eq!(order, shots([9]));
    assert_eq!(history.undo(&mut order), Some(Row(0)));
    assert_eq!(order, shots([2, 9]));
    assert!(!history.dirty());
  }

  #[test]
  fn stale_orders_cannot_restore_or_remove_the_wrong_shot() {
    let mut history = History::default();
    let mut order = shots([5, 3, 8]);
    assert_eq!(history.remove(&mut vec![], 0), None);
    assert_eq!(history.remove(&mut order, usize::MAX), None);
    assert_eq!(history.remove(&mut order, 1), Some(1));
    let mut stale = shots([8, 5]);
    assert_eq!(history.undo(&mut stale), None);
    assert_eq!(history.remove(&mut stale, 0), None);
    assert!(!history.apply(&mut stale, 0, 1));
    assert_eq!(stale, shots([8, 5]));
    assert_eq!(history.undo(&mut order), Some(Row(1)));
    let mut stale = shots([8, 3, 5]);
    assert_eq!(history.redo(&mut stale), None);
    assert_eq!(stale, shots([8, 3, 5]));
    assert_eq!(history.redo(&mut order), Some(Row(1)));
    assert_eq!(order, shots([5, 8]));
  }

  #[test]
  fn trimming_two_edges_is_one_step_across_moves_and_removals() {
    let mut history = History::default();
    let before = shots([4, 1, 9]);
    let after = vec![(4, 400..465), (1, 125..190), (9, 900..990)];
    assert!(history.trim(&before, &after));
    assert!(matches!(history.edits.as_slice(), [Edit::Trim(changes)] if changes.len() == 2));
    let mut order = after.clone();
    assert!(history.apply(&mut order, 0, 2));
    assert_eq!(history.remove(&mut order, 2), Some(1));
    assert_eq!(order, [(1, 125..190), (9, 900..990)]);
    assert_eq!(history.undo(&mut order), Some(Row(2)));
    assert_eq!(order[2], (4, 400..465));
    assert_eq!(history.undo(&mut order), Some(Row(0)));
    assert_eq!(order, after);
    assert_eq!(history.undo(&mut order), Some(Playhead));
    assert_eq!(order, before);
    assert!(!history.can_undo() && !history.dirty());
    assert_eq!(history.redo(&mut order), Some(Playhead));
    assert_eq!(order, after);
    assert_eq!(history.redo(&mut order), Some(Row(2)));
    assert_eq!(history.redo(&mut order), Some(Row(1)));
    assert_eq!(order, [(1, 125..190), (9, 900..990)]);
  }

  #[test]
  fn exact_saved_bounds_are_clean_even_after_a_different_series_of_trims() {
    let mut history = History::default();
    let before = shots([2, 1]);
    let saved = vec![(2, 200..270), (1, 120..190)];
    assert!(history.trim(&before, &saved));
    assert!(history.dirty());
    history.mark_saved();
    let mut order = saved.clone();
    assert_eq!(history.undo(&mut order), Some(Playhead));
    assert!(history.dirty());
    assert_eq!(history.redo(&mut order), Some(Playhead));
    assert!(!history.dirty());
    assert_eq!(history.undo(&mut order), Some(Playhead));
    let mut partial = saved.clone();
    partial[1].1 = 119..189;
    assert!(history.trim(&order, &partial));
    assert!(!history.can_redo());
    assert!(history.dirty());
    assert!(history.trim(&partial, &saved));
    assert!(!history.dirty());
  }

  #[test]
  fn invalid_and_unchanged_trims_preserve_the_baseline_and_redo() {
    let mut history = History::default();
    let mut order = shots([1, 2]);
    let after = vec![(1, 100..175), (2, 210..290)];
    assert!(!history.trim(&[], &[]));
    assert!(!history.trim(&[(3, 1..1)], &[(3, 0..2)]));
    assert!(!history.trim(&[(3, 0..1), (3, 2..3)], &[(3, 0..2), (3, 2..3)]));
    assert!(!history.can_undo() && !history.dirty());
    assert!(history.trim(&order, &after));
    order.clone_from(&after);
    assert_eq!(history.undo(&mut order), Some(Playhead));
    for invalid in [
      order.clone(),
      shots([1]),
      shots([2, 1]),
      shots([1, 3]),
      vec![(1, 100..175), (2, 220..220)],
      vec![
        (1, 100..175),
        (
          2,
          Range {
            start: 221,
            end: 220,
          },
        ),
      ],
      vec![(1, 100..175), (2, 0..u64::MAX)],
    ] {
      assert!(!history.trim(&order, &invalid));
    }
    assert!(!history.can_undo() && !history.dirty());
    assert_eq!(history.redo(&mut order), Some(Playhead));
    assert_eq!(order, after);
  }

  #[test]
  fn stale_bounds_in_one_row_block_the_whole_edit_even_on_an_untouched_row() {
    let mut history = History::default();
    let before = shots([4, 1, 9]);
    let mut order = vec![(4, 400..465), (1, 125..190), (9, 900..990)];
    assert!(history.trim(&before, &order));
    for row in [1, 2] {
      let mut stale = order.clone();
      stale[row].1.end -= 1;
      let unchanged = stale.clone();
      assert_eq!(history.undo(&mut stale), None);
      assert_eq!(history.remove(&mut stale, 0), None);
      assert!(!history.apply(&mut stale, 0, 1));
      assert!(!history.trim(&stale, &before));
      assert_eq!(stale, unchanged);
    }
    assert!(history.dirty());
    assert_eq!(history.undo(&mut order), Some(Playhead));
    assert_eq!(order, before);
    let mut stale = order.clone();
    stale[2].1.start += 1;
    let unchanged = stale.clone();
    assert_eq!(history.redo(&mut stale), None);
    assert_eq!(stale, unchanged);
    assert!(!history.dirty());
    assert_eq!(history.redo(&mut order), Some(Playhead));
  }
}
