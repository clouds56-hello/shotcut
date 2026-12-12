#[derive(Clone, Copy)]
struct Move {
  item: usize,
  from: usize,
  to: usize,
}

#[derive(Default)]
pub(super) struct History {
  moves: Vec<Move>,
  cursor: usize,
  saved: Vec<usize>,
  dirty: bool,
}

impl History {
  pub fn apply(&mut self, order: &mut [usize], from: usize, to: usize) -> bool {
    let Some(&item) = order.get(from) else {
      return false;
    };
    let step = Move { item, from, to };
    if !self.execute(order, step) {
      return false;
    }
    self.moves.truncate(self.cursor);
    self.moves.push(step);
    self.cursor += 1;
    true
  }

  pub fn undo(&mut self, order: &mut [usize]) -> Option<usize> {
    let index = self.cursor.checked_sub(1)?;
    let mut step = self.moves[index];
    std::mem::swap(&mut step.from, &mut step.to);
    if !self.execute(order, step) {
      return None;
    }
    self.cursor = index;
    Some(step.to)
  }

  pub fn redo(&mut self, order: &mut [usize]) -> Option<usize> {
    let step = *self.moves.get(self.cursor)?;
    if !self.execute(order, step) {
      return None;
    }
    self.cursor += 1;
    Some(step.to)
  }

  pub fn can_undo(&self) -> bool {
    self.cursor > 0
  }

  pub fn can_redo(&self) -> bool {
    self.cursor < self.moves.len()
  }

  pub fn mark_saved(&mut self) {
    self.dirty = false;
  }

  pub fn dirty(&self) -> bool {
    self.dirty
  }

  fn execute(&mut self, order: &mut [usize], step: Move) -> bool {
    let Move { item, from, to } = step;
    if from == to
      || to >= order.len()
      || order.get(from) != Some(&item)
      || (!self.saved.is_empty() && order.len() != self.saved.len())
    {
      return false;
    }
    // Capture the original or newly saved order just before it first changes.
    // A manual move can return to that order at a different history cursor.
    if !self.dirty {
      self.saved.clear();
      self.saved.extend_from_slice(order);
    }
    if from < to {
      order[from..=to].rotate_left(1);
    } else {
      order[to..=from].rotate_right(1);
    }
    self.dirty = order != self.saved.as_slice();
    true
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn moves_preserve_neighbors_and_focus_the_moved_shot() {
    let mut history = History::default();
    let mut order = [8, 2, 13, 5];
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
    let mut order = [4, 6, 9];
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
    let mut order = [42, 17, 3];
    assert!(!history.apply(&mut [], 0, 1));
    assert_eq!(history.undo(&mut order), None);
    assert!(history.apply(&mut order, 0, 1));
    assert_eq!(history.redo(&mut order), None);
    assert_eq!(history.undo(&mut order[..2]), None);
    assert_eq!(history.undo(&mut [17, 3, 42]), None);
    assert_eq!(history.undo(&mut order), Some(0));
    for (from, to) in [(1, 1), (3, 0), (0, usize::MAX)] {
      assert!(!history.apply(&mut order, from, to));
    }
    assert_eq!(order, [42, 17, 3]);
    assert!(!history.can_undo() && history.can_redo());
    assert!(!history.dirty());
    assert_eq!(history.redo(&mut order), Some(1));
  }
}
