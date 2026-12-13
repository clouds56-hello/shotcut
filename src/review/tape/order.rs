mod history;
mod view;

use super::*;
use history::{Focus, History, Shot};
pub(super) use view::{HANDLE_HEIGHT, INSERT};

#[derive(Default)]
pub(super) struct Order {
  history: History,
  // A programmatically assembled sequence has no saved baseline yet.
  unsaved_sequence: bool,
  drag: Option<ShotDrag>,
  confirm_exit: bool,
}

struct ShotDrag {
  from: usize,
  origin: Pixels,
  viewport: Viewport,
  fraction: f64,
  pan: f64,
  moved: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Destination {
  row: usize,
  edge: u64,
}

impl Destination {
  // The pointer chooses an insertion gap in the original timeline. Removing
  // the dragged shot shifts every later gap one slot to the left.
  fn at(from: usize, over: usize, time: u64, start: u64, end: u64) -> Self {
    let after = time - start >= end - time;
    let gap = over + usize::from(after);
    Self {
      row: gap - usize::from(gap > from),
      edge: if after { end } else { start },
    }
  }
}

enum Action {
  Move(usize, usize),
  Remove(usize),
  Undo,
  Redo,
}

impl SourceTape {
  pub(in crate::review) fn changes(&self) -> impl Iterator<Item = (bool, Vec<String>)> + '_ {
    self.order.history.changes()
  }

  pub(in crate::review) fn moving_shot(&self) -> bool {
    self.order.drag.is_some()
  }

  pub(in crate::review) fn order_changed(&self) -> bool {
    self.order.unsaved_sequence || self.order.history.dirty()
  }

  pub(in crate::review) fn order_exit_pending(&self) -> bool {
    self.order.confirm_exit
  }

  pub(in crate::review) fn order_saved(&mut self) {
    self.order.unsaved_sequence = false;
    self.order.history.mark_saved();
    self.order.confirm_exit = false;
  }

  pub(in crate::review) fn mark_new_sequence(&mut self) {
    self.order.unsaved_sequence = true;
  }

  fn destination(&self) -> Option<Destination> {
    let drag = self.order.drag.as_ref().filter(|drag| drag.moved)?;
    let time = self.viewport.time(drag.fraction);
    let (row, _) = self.map.at(time)?;
    let entry = self.map.entry(row)?;
    let target = Destination::at(drag.from, row, time, entry.start_ms, entry.end_ms);
    (target.row != drag.from).then_some(target)
  }

  pub(super) fn cancel_move(&mut self) -> bool {
    if let Some(drag) = self.order.drag.take() {
      self.viewport = drag.viewport;
      return true;
    }
    false
  }
}

impl Review {
  pub(in crate::review) fn can_trim(&self) -> bool {
    self.can_change_shots()
      && !self.tape.order_exit_pending()
      && !self.comparison.playing()
      && !self.notes.composing()
      && !self.notes.saving()
  }

  fn can_change_shots(&self) -> bool {
    self.preview.is_some()
      && !self.comparing_versions()
      && !self.visible.is_empty()
      && !self.loading
      && !self.drafts.busy()
      && (self.tape.sequence_id.is_none() || !self.music.loading())
      && !self.comparison.adjusted()
      && (!self.comparison.active() || self.comparison.proposed().is_some())
      && self.scrub.is_none()
      && !self.tape.dragging()
  }

  fn can_reorder(&self) -> bool {
    self.visible.len() > 1 && self.can_change_shots()
  }

  pub(in crate::review) fn active_shot(&self) -> Option<usize> {
    self
      .comparison
      .selected_row()
      .or_else(|| self.current_row())
  }

  pub(in crate::review) fn change_shot(
    &mut self,
    from: usize,
    to: Option<usize>,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if !self.can_change_shots() || from >= self.visible.len() {
      return Err("Shot unavailable or the sequence is read-only.".into());
    }
    match to {
      Some(to) if to >= self.visible.len() => {
        return Err("Destination is outside the sequence.".into());
      }
      Some(to) => self.change_order(Action::Move(from, to), cx),
      None if self.visible.len() < 2 => {
        return Err("Keep at least one shot in the sequence.".into());
      }
      None => self.change_order(Action::Remove(from), cx),
    }
    Ok(())
  }

  pub(in crate::review) fn can_revisit_order(&self, redo: bool) -> bool {
    let history = &self.tape.order.history;
    self.can_change_shots()
      && if redo {
        history.can_redo()
      } else {
        history.can_undo()
      }
  }

  pub(in crate::review) fn remove_shot(&mut self, cx: &mut Context<Self>) {
    if let Some(row) = self.active_shot() {
      self.change_order(Action::Remove(row), cx);
    }
  }

  pub(in crate::review) fn nudge_shot(&mut self, forward: bool, cx: &mut Context<Self>) {
    let Some(from) = self.active_shot() else {
      return;
    };
    if let Some(to) = from.checked_add_signed(if forward { 1 } else { -1 }) {
      self.change_order(Action::Move(from, to), cx);
    }
  }

  pub(in crate::review) fn undo_order(&mut self, cx: &mut Context<Self>) {
    self.change_order(Action::Undo, cx);
  }

  pub(in crate::review) fn redo_order(&mut self, cx: &mut Context<Self>) {
    self.change_order(Action::Redo, cx);
  }

  fn change_order(&mut self, action: Action, cx: &mut Context<Self>) {
    if !self.can_change_shots() {
      return;
    }
    let mut shots: Vec<Shot> = self.tape_shots().collect();
    let history = &mut self.tape.order.history;
    history.initialize(&self.tape.recipe);
    let focus = match action {
      Action::Move(from, to) => history
        .apply(&mut shots, from, to)
        .then_some(Focus::Row(to)),
      Action::Remove(row) => history.remove(&mut shots, row).map(Focus::Row),
      Action::Undo => history.undo(&mut shots),
      Action::Redo => history.redo(&mut shots),
    };
    if let Some(focus) = focus {
      if matches!(action, Action::Move(..) | Action::Remove(..)) {
        let mut next = self.tape.recipe.clone();
        next.retain(
          &shots
            .iter()
            .map(|(key, _)| self.shot_id(*key).to_owned())
            .collect::<Vec<_>>(),
        );
        self.tape.order.history.store_effects(next);
      }
      self.install_shots(shots, focus, cx);
    }
  }

  pub(in crate::review) fn apply_recipe(
    &mut self,
    next: crate::effects::Recipe,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if !self.can_trim() || self.comparison.active() {
      return Err("Open an editable sequence and end cut comparison first.".into());
    }
    if self.tape.recipe == next {
      return Ok(());
    }
    let shots: Vec<_> = self.tape_shots().collect();
    next.timeline(
      shots
        .iter()
        .map(|(key, range)| (self.shot_id(*key), range.clone())),
    )?;
    let history = &mut self.tape.order.history;
    history.initialize(&self.tape.recipe);
    if !history.patch(&shots) {
      return Err("The shot list changed.".into());
    }
    history.store_effects(next);
    self.install_shots(shots, Focus::Playhead, cx);
    Ok(())
  }

  pub(in crate::review) fn apply_intervals(
    &mut self,
    after: Vec<Shot>,
    cx: &mut Context<Self>,
  ) -> Result<bool, String> {
    let before: Vec<_> = self.tape_shots().collect();
    if before == after {
      return Ok(false);
    }
    self
      .tape
      .recipe
      .timeline(after.iter().map(|(key, r)| (self.shot_id(*key), r.clone())))?;
    self.tape.order.history.initialize(&self.tape.recipe);
    if !self.tape.order.history.trim(&before, &after) {
      return Err("The edited shots no longer match the active timeline.".into());
    }
    self.install_shots(after, Focus::Playhead, cx);
    Ok(true)
  }

  fn install_shots(&mut self, shots: Vec<Shot>, focus: Focus, cx: &mut Context<Self>) {
    let (row, pair) = match focus {
      Focus::Row(row) => (row, None),
      Focus::Playhead => (
        self.current_row().unwrap_or(0),
        self.comparison.current_join(),
      ),
    };
    let (index, range) = &shots[row];
    let time = if self.selected == Some(*index) && !self.comparison.active() {
      self
        .review_position(self.clip_at(*index))
        .clamp(range.start, range.end - 1)
    } else {
      range.start
    };
    // A source instant can occupy a long hold. Keep the precise output
    // position when changing only the visual treatment of an edit.
    let keep_clock = focus == Focus::Playhead
      && pair.is_none()
      && self.tape_shots().eq(shots.iter().cloned())
      && self.tape.recipe.transitions == self.tape.order.history.effects().transitions
      && shots.iter().all(|(key, _)| {
        let id = self.shot_id(*key);
        self.tape.recipe.speed(id) == self.tape.order.history.effects().speed(id)
      });
    let clock = keep_clock.then(|| self.tape_position());
    self.tape.order.confirm_exit = false;
    self.drafts.clear_copy();
    self.music.pause();
    let viewport = self.tape.viewport;
    self.visible = shots.iter().map(|(index, _)| *index).collect();
    self.tape.recipe = self.tape.order.history.effects().clone();
    self.tape.set_map(
      TapeMap::from_timed_shots(
        &self.library.clips,
        &self.tape.placements,
        shots.into_iter(),
        &self.tape.recipe,
      )
      .expect("validated history entry"),
    );
    self.tape.viewport = viewport.resized(self.tape_duration());
    self.project_soundtrack_changed(cx);
    // Invalidate the old player's pending seeks and the old neighbor decoder.
    self.selected = None;
    if let Some((incoming, side)) = pair {
      self.resume_join(incoming, cx);
      self.choose_pane(side, cx);
    } else if let Some(t) = clock {
      self.seek_tape(t, 0., cx)
    } else {
      self.seek_row(row, time, 0., cx);
    }
    self.follow_tape_view();
    self.sync_music(cx);
  }

  pub(super) fn begin_shot_move(
    &mut self,
    row: usize,
    x: Pixels,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if !self.can_reorder() || row >= self.visible.len() {
      return;
    }
    self.focus_player(window, cx);
    self.tape.hover_ms = None;
    self.tape.order.drag = Some(ShotDrag {
      from: row,
      origin: x,
      viewport: self.tape.viewport,
      fraction: 0.,
      pan: 0.,
      moved: false,
    });
    self.pause_for_order(cx);
  }

  fn pause_for_order(&mut self, cx: &mut Context<Self>) {
    if self.comparison.active() {
      self.stop_trial(cx);
      cx.notify();
      return;
    }
    self.pause_monitor(cx);
    self.tape.stop_autoplay();
    self.music.pause();
    if let Ok(player) = &mut self.player {
      player.pause();
    }
    self.refresh_player(cx);
    cx.notify();
  }

  pub(super) fn drag_shot(
    &mut self,
    bounds: Bounds<Pixels>,
    x: Pixels,
    finish: bool,
    cx: &mut Context<Self>,
  ) {
    let Some(drag) = &mut self.tape.order.drag else {
      return;
    };
    let width = bounds.size.width.max(px(1.));
    drag.moved |= (x - drag.origin).abs() >= px(4.);
    drag.fraction = f64::from(((x - bounds.left()) / width).clamp(0., 1.));
    drag.pan = if !drag.moved || x < bounds.left() || x > bounds.right() {
      0.
    } else if x < bounds.left() + px(22.) {
      -0.012
    } else if x > bounds.right() - px(22.) {
      0.012
    } else {
      0.
    };
    if finish {
      let from = drag.from;
      let moved = drag.moved;
      let target = self.tape.destination();
      if let Some(target) = target {
        self.tape.order.drag = None;
        self.change_order(Action::Move(from, target.row), cx);
      } else {
        self.tape.cancel_move();
        if !moved && let Some(entry) = self.tape.map.entry(from) {
          self.seek_row(from, entry.source.start, 0., cx);
        }
      }
    }
    cx.notify();
  }

  pub(in crate::review) fn pan_during_move(&mut self, cx: &mut Context<Self>) {
    if let Some(drag) = &self.tape.order.drag
      && drag.pan != 0.
    {
      let previous = self.tape.viewport;
      self.tape.viewport.pan(drag.pan);
      if previous != self.tape.viewport {
        cx.notify();
      }
    }
  }

  fn can_keep_editing(&self) -> bool {
    self.preview.is_some()
      && self.tape.order_exit_pending()
      && !self.agent_pending()
      && !self.notes.composing()
      && !self.comparison.playing()
      && self.scrub.is_none()
      && !self.tape.dragging()
  }

  pub(in crate::review) fn keep_editing(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
    if !self.tape.order_exit_pending() {
      return Err("No exit confirmation is open.".into());
    }
    if !self.can_keep_editing() {
      return Err("Wait for the current operation to finish before continuing to edit.".into());
    }
    self.tape.order.confirm_exit = false;
    cx.notify();
    Ok(())
  }

  pub(in crate::review) fn intercept_preview_exit(&mut self, cx: &mut Context<Self>) -> bool {
    if self.tape.cancel_move() {
      cx.notify();
      return true;
    }
    if self.tape.order_exit_pending() {
      let _ = self.keep_editing(cx);
      return true;
    }
    if self.comparison.decoding() || (self.tape.sequence_id.is_some() && self.music.loading()) {
      return true;
    }
    if !self.sequence_changed() && !self.comparison.adjusted() {
      return false;
    }
    self.tape.order.confirm_exit = true;
    self.pause_for_order(cx);
    true
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn insert_before_or_after_the_target_without_off_by_one_moves() {
    let at = |from, over, time| Destination::at(from, over, time, 200, 400);
    assert_eq!(at(3, 0, 200), Destination { row: 0, edge: 200 });
    assert_eq!(at(3, 0, 299).row, 0);
    assert_eq!(at(3, 0, 300), Destination { row: 1, edge: 400 });
    assert_eq!(at(1, 3, 299).row, 2);
    assert_eq!(at(1, 3, 400), Destination { row: 3, edge: 400 });
    for (row, time) in [(0, 400), (1, 200), (1, 400), (2, 200)] {
      assert_eq!(at(1, row, time).row, 1);
    }
  }
}
