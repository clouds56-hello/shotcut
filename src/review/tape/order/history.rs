#[derive(Clone, Copy)]
enum Edit {
  Move { from: usize, to: usize },
  Remove { item: usize, row: usize },
}

#[derive(Default)]
pub(super) struct History {
  edits: Vec<Edit>,
  cursor: usize,
  saved: Vec<usize>,
  current: Vec<usize>,
  dirty: bool,
}

fn move_shot(order: &mut [usize], from: usize, to: usize) -> usize {
  if from < to {
    order[from..=to].rotate_left(1);
  } else {
    order[to..=from].rotate_right(1);
  }
  to
}

fn remove_shot(order: &mut Vec<usize>, row: usize) -> usize {
  order.remove(row);
  row.min(order.len() - 1)
}

impl History {
  pub fn apply(&mut self, order: &mut [usize], from: usize, to: usize) -> bool {
    if from == to || from >= order.len() || to >= order.len() || !self.begin(order) {
      return false;
    }
    move_shot(order, from, to);
    self.record(order, Edit::Move { from, to });
    true
  }

  pub fn remove(&mut self, order: &mut Vec<usize>, row: usize) -> Option<usize> {
    let &item = order.get(row)?;
    if order.len() == 1 || !self.begin(order) {
      return None;
    }
    let focus = remove_shot(order, row);
    self.record(order, Edit::Remove { item, row });
    Some(focus)
  }

  pub fn undo(&mut self, order: &mut Vec<usize>) -> Option<usize> {
    let index = self.cursor.checked_sub(1)?;
    if *order != self.current {
      return None;
    }
    let focus = match self.edits[index] {
      Edit::Move { from, to } => move_shot(order, to, from),
      Edit::Remove { item, row } => {
        order.insert(row, item);
        row
      }
    };
    self.cursor = index;
    self.update(order);
    Some(focus)
  }

  pub fn redo(&mut self, order: &mut Vec<usize>) -> Option<usize> {
    let step = *self.edits.get(self.cursor)?;
    if *order != self.current {
      return None;
    }
    let focus = match step {
      Edit::Move { from, to } => move_shot(order, from, to),
      Edit::Remove { row, .. } => remove_shot(order, row),
    };
    self.cursor += 1;
    self.update(order);
    Some(focus)
  }

  pub fn can_undo(&self) -> bool {
    self.cursor > 0
  }

  pub fn can_redo(&self) -> bool {
    self.cursor < self.edits.len()
  }

  pub fn mark_saved(&mut self) {
    self.saved.clone_from(&self.current);
    self.dirty = false;
  }

  pub fn dirty(&self) -> bool {
    self.dirty
  }

  fn begin(&mut self, order: &[usize]) -> bool {
    if self.edits.is_empty() {
      self.saved.extend_from_slice(order);
      return true;
    }
    order == self.current
  }

  fn record(&mut self, order: &[usize], edit: Edit) {
    self.edits.truncate(self.cursor);
    self.edits.push(edit);
    self.cursor += 1;
    self.update(order);
  }

  // Restoring a removed shot has no item at the target row to check. Keep
  // one expected order for the whole history to reject stale callers.
  fn update(&mut self, order: &[usize]) {
    self.current.clear();
    self.current.extend_from_slice(order);
    self.dirty = order != self.saved;
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn moves_preserve_neighbors_and_focus_the_moved_shot() {
    let mut history = History::default();
    let mut order = vec![8, 2, 13, 5];
    assert!(!history.dirty());
    assert!(history.apply(&mut order, 0, 3));
    assert_eq!(order, [2, 13, 5, 8]);
    assert!(history.apply(&mut order, 2, 0));
    assert_eq!(order, [5, 2, 13, 8]);
    assert_eq!(history.undo(&mut order), Some(2));
    assert_eq!(history.undo(&mut order), Some(0));
    assert_eq!(order, [8, 2, 13, 5]);
    assert!(!history.dirty());
    assert_eq!(history.redo(&mut order), Some(3));
    assert_eq!(history.redo(&mut order), Some(0));
    assert_eq!(order, [5, 2, 13, 8]);
  }

  #[test]
  fn saving_keeps_undo_and_redo_and_manual_restoration_is_clean() {
    let mut history = History::default();
    let mut order = vec![4, 6, 9];
    assert!(history.apply(&mut order, 0, 2));
    assert!(history.apply(&mut order, 0, 1));
    assert_eq!(history.undo(&mut order), Some(0));
    history.mark_saved();
    assert!(history.can_undo() && history.can_redo());
    assert!(!history.dirty());
    assert_eq!(history.redo(&mut order), Some(1));
    assert!(history.dirty());
    assert_eq!(history.undo(&mut order), Some(0));
    assert!(!history.dirty());
    assert_eq!(history.undo(&mut order), Some(0));
    assert!(history.dirty());
    assert!(history.apply(&mut order, 1, 0));
    assert!(!history.can_redo());
    assert!(history.dirty());
    assert!(history.apply(&mut order, 2, 1));
    assert_eq!(order, [6, 9, 4]);
    assert!(!history.dirty());
  }

  #[test]
  fn invalid_moves_leave_the_order_and_history_untouched() {
    let mut history = History::default();
    let mut order = vec![42, 17, 3];
    assert!(!history.apply(&mut [], 0, 1));
    assert_eq!(history.undo(&mut order), None);
    assert!(history.apply(&mut order, 0, 1));
    assert_eq!(history.redo(&mut order), None);
    assert_eq!(history.undo(&mut vec![17, 42]), None);
    assert_eq!(history.undo(&mut vec![17, 3, 42]), None);
    assert_eq!(history.undo(&mut order), Some(0));
    for (from, to) in [(1, 1), (3, 0), (0, usize::MAX)] {
      assert!(!history.apply(&mut order, from, to));
    }
    assert_eq!(order, [42, 17, 3]);
    assert!(!history.can_undo() && history.can_redo());
    assert!(!history.dirty());
    assert_eq!(history.redo(&mut order), Some(1));
  }

  #[test]
  fn removal_focus_follows_the_neighbor_and_restores_the_original_row() {
    let mut history = History::default();
    let mut order = vec![7, 4, 12];
    assert_eq!(history.remove(&mut order, 1), Some(1));
    assert_eq!(order, [7, 12]);
    assert!(history.dirty());
    assert_eq!(history.remove(&mut order, 1), Some(0));
    assert_eq!(history.remove(&mut order, 0), None);
    assert_eq!(order, [7]);
    assert_eq!(history.undo(&mut order), Some(1));
    assert_eq!(order, [7, 12]);
    assert_eq!(history.undo(&mut order), Some(1));
    assert_eq!(order, [7, 4, 12]);
    assert!(!history.dirty());
    assert_eq!(history.redo(&mut order), Some(1));
    assert_eq!(history.redo(&mut order), Some(0));
    assert_eq!(order, [7]);
  }

  #[test]
  fn moving_after_removal_branches_from_the_saved_shorter_order() {
    let mut history = History::default();
    let mut order = vec![6, 2, 9];
    assert_eq!(history.remove(&mut order, 0), Some(0));
    history.mark_saved();
    assert_eq!(history.undo(&mut order), Some(0));
    assert!(history.dirty());
    assert_eq!(history.redo(&mut order), Some(0));
    assert!(!history.dirty());
    assert!(history.apply(&mut order, 1, 0));
    assert_eq!(history.undo(&mut order), Some(1));
    assert!(!history.dirty());
    assert_eq!(history.remove(&mut order, 0), Some(0));
    assert!(!history.can_redo());
    assert_eq!(order, [9]);
    assert_eq!(history.undo(&mut order), Some(0));
    assert_eq!(order, [2, 9]);
    assert!(!history.dirty());
  }

  #[test]
  fn stale_orders_cannot_restore_or_remove_the_wrong_shot() {
    let mut history = History::default();
    let mut order = vec![5, 3, 8];
    assert_eq!(history.remove(&mut vec![], 0), None);
    assert_eq!(history.remove(&mut order, usize::MAX), None);
    assert_eq!(history.remove(&mut order, 1), Some(1));
    let mut stale = vec![8, 5];
    assert_eq!(history.undo(&mut stale), None);
    assert_eq!(history.remove(&mut stale, 0), None);
    assert!(!history.apply(&mut stale, 0, 1));
    assert_eq!(stale, [8, 5]);
    assert_eq!(history.undo(&mut order), Some(1));
    stale.insert(1, 3);
    assert_eq!(history.redo(&mut stale), None);
    assert_eq!(stale, [8, 3, 5]);
    assert_eq!(history.redo(&mut order), Some(1));
    assert_eq!(order, [5, 8]);
  }
}
