mod history;
mod inputs;
pub(in crate::review) use history::{Descriptions, KeyChange, Subject, describe_music};
mod view;

use super::*;
use history::{Focus, History, Replay, Shot};
pub(super) use view::{HANDLE_HEIGHT, INSERT, photo_hold};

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
  Insert(usize, usize, u64),
  Remove(usize),
  Undo,
  Redo,
}

impl SourceTape {
  pub(in crate::review) fn preview_layer_changes(&mut self) {
    self.layers.preview_changes = self
      .preview_return
      .as_ref()
      .map(|tab| history::scene_changes(&tab.tape.recipe, &self.recipe))
      .unwrap_or_default();
  }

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

  pub(in crate::review) fn dismiss_exit(&mut self) {
    self.order.confirm_exit = false;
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
  // Store only committed mix changes. A pointer gesture contributes one
  // undo step, and monitor-only changes like showing hits contribute none.
  pub(in crate::review) fn remember_music(
    &mut self,
    parked: Option<&str>,
    before: Option<music::MusicSettings>,
    cx: &mut Context<Self>,
  ) {
    if parked.is_none() && (self.preview.is_none() || self.comparing_versions()) {
      return;
    }
    let after = self.edit_view(parked).music.history_settings();
    if before == after {
      return;
    }
    // A processed monitor plays a pre-mixed WAV. Stop it at the edit point
    // so a new level cannot be displayed while the previous mix keeps playing.
    if parked.is_none() && self.monitor_position().is_some() && self.transport_rate() != 0. {
      self.pause_monitor(cx);
    }
    let (_, tape) = self.edit_tape_mut(parked);
    let shots = tape.shots().collect::<Vec<_>>();
    tape.order.history.initialize(&tape.recipe);
    tape.order.history.music(&shots, before, after);
    tape.dismiss_exit();
    if parked.is_none() {
      self.drafts.clear_copy();
    }
  }

  pub(in crate::review) fn can_trim(&self) -> bool {
    self.can_change_shots()
      && !self.tape.order_exit_pending()
      && !self.comparison.playing()
      && !self.notes.composing()
      && !self.notes.saving()
  }

  pub(in crate::review) fn can_change_shots(&self) -> bool {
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
    parked: Option<&str>,
    from: usize,
    to: Option<usize>,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let count = self.edit_view(parked).tape.keys().len();
    if (parked.is_none() && !self.can_change_shots()) || from >= count {
      return Err("Shot unavailable or the sequence is read-only.".into());
    }
    let action = match to {
      Some(to) if to >= count => return Err("Destination is outside the sequence.".into()),
      Some(to) if to == from => return Ok(()),
      Some(to) => Action::Move(from, to),
      None if count < 2 => return Err("Keep at least one shot in the sequence.".into()),
      None => Action::Remove(from),
    };
    self.revise_target_order(parked, action, cx)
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
}

impl SourceTape {
  fn revise_order(&mut self, clips: &[Clip], action: Action) -> Option<(Vec<Shot>, Focus)> {
    let mut shots: Vec<Shot> = self.shots().collect();
    let history = &mut self.order.history;
    history.initialize(&self.recipe);
    let focus = match action {
      Action::Move(from, to) => history
        .apply(&mut shots, from, to)
        .then_some(Focus::Row(to)),
      Action::Remove(row) => history.remove(&mut shots, row).map(Focus::Row),
      Action::Insert(row, key, ms) => history
        .insert(&mut shots, row, (key, 0..ms))
        .map(Focus::Row),
      Action::Undo => history.undo(&mut shots),
      Action::Redo => history.redo(&mut shots),
    };
    if let Some(focus) = focus {
      if matches!(
        action,
        Action::Move(..) | Action::Remove(..) | Action::Insert(..)
      ) {
        let mut next = self.recipe.clone();
        next.retain(
          &shots
            .iter()
            .map(|(key, _)| self.shot_name(clips, *key).to_owned())
            .collect::<Vec<_>>(),
        );
        self.order.history.store_effects(next);
      }
      return Some((shots, focus));
    }
    None
  }

  fn revise_effects(
    &mut self,
    clips: &[Clip],
    next: crate::effects::Recipe,
    trim: Option<crate::timing::TrimPlan>,
  ) -> Result<Option<Vec<Shot>>, String> {
    let trim = trim.filter(|plan| plan.changes_source());
    if self.recipe == next && trim.is_none() {
      return Ok(None);
    }
    let mut shots: Vec<_> = self.shots().collect();
    let before = trim.map(|plan| {
      let before = shots.clone();
      for (row, (_, range)) in shots.iter_mut().enumerate() {
        plan.adjust(row, range);
      }
      before
    });
    next.timeline_with_media(shots.iter().map(|(key, range)| {
      (
        self.shot_name(clips, *key),
        range.clone(),
        (&clips[self.placements.source(*key)]).into(),
      )
    }))?;
    let history = &mut self.order.history;
    history.initialize(&self.recipe);
    let recorded = match before {
      Some(prior) => history.trim(&prior, &shots),
      None => history.patch(&shots),
    };
    if !recorded {
      return Err("The shot list changed.".into());
    }
    history.store_effects(next);

    Ok(Some(shots))
  }

  fn same_timing(&self, clips: &[Clip], shots: &[Shot]) -> bool {
    let next = self.order.history.effects();
    self.shots().eq(shots.iter().cloned())
      && self.recipe.same_overlaps(next)
      && shots.iter().all(|(key, _)| {
        let name = self.shot_name(clips, *key);
        self.recipe.speed(name) == next.speed(name)
      })
  }

  fn revise_intervals(&mut self, clips: &[Clip], after: &[Shot]) -> Result<bool, String> {
    let before: Vec<_> = self.shots().collect();
    if before == after {
      return Ok(false);
    }
    self
      .recipe
      .timeline_with_media(after.iter().map(|(key, r)| {
        (
          self.shot_name(clips, *key),
          r.clone(),
          (&clips[self.placements.source(*key)]).into(),
        )
      }))?;
    self.order.history.initialize(&self.recipe);
    if !self.order.history.trim(&before, after) {
      return Err("The edited shots no longer match the active timeline.".into());
    }

    Ok(true)
  }

  fn commit_shots(&mut self, clips: &[Clip], shots: Vec<Shot>) {
    self.changed_cut = true;
    self.dismiss_exit();
    let viewport = self.viewport;
    let zoom_memory = self.zoom_memory;
    let marks = self.timeline_marks;
    self.recipe = self.order.history.effects().clone();
    self.layers.refresh(self.recipe.scene.as_deref());
    self.set_map(
      TapeMap::from_timed_shots(clips, &self.placements, shots.into_iter(), &self.recipe)
        .expect("validated history entry"),
    );
    self.viewport = viewport.resized(self.duration());
    self.zoom_memory = zoom_memory;
    self.timeline_marks = marks.on_timeline(self.duration());
  }
}

impl Review {
  fn change_order(&mut self, action: Action, cx: &mut Context<Self>) {
    if self.can_change_shots() {
      let _ = self.revise_target_order(None, action, cx);
    }
  }

  pub(in crate::review) fn parked_history(
    &mut self,
    id: &str,
    redo: bool,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.revise_target_order(Some(id), if redo { Action::Redo } else { Action::Undo }, cx)
  }

  pub(in crate::review) fn insert_photo_shot(
    &mut self,
    parked: Option<&str>,
    source: usize,
    shot_id: String,
    row: usize,
    duration_ms: u64,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let (_, tape) = self.edit_tape_mut(parked);
    let key = tape.placements.push(source, Some(shot_id));
    self.revise_target_order(parked, Action::Insert(row, key, duration_ms), cx)
  }

  fn revise_target_order(
    &mut self,
    parked: Option<&str>,
    action: Action,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let (clips, tape) = self.edit_tape_mut(parked);
    let replay = match action {
      Action::Undo => tape.order.history.replay(false),
      Action::Redo => tape.order.history.replay(true),
      _ => None,
    };
    let (shots, focus) = tape
      .revise_order(clips, action)
      .ok_or("No available edit history in this sequence.")?;
    self.install_target(parked, shots, focus, replay, cx);
    Ok(())
  }

  pub(in crate::review) fn apply_recipe(
    &mut self,
    parked: Option<&str>,
    next: crate::effects::Recipe,
    trim: Option<crate::timing::TrimPlan>,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if parked.is_none() && (!self.can_trim() || self.comparison.active()) {
      return Err("Open an editable sequence and end cut comparison first.".into());
    }
    let (clips, tape) = self.edit_tape_mut(parked);
    if let Some(shots) = tape.revise_effects(clips, next, trim)? {
      self.install_target(parked, shots, Focus::Playhead, None, cx);
    }
    Ok(())
  }

  pub(in crate::review) fn apply_intervals(
    &mut self,
    after: Vec<Shot>,
    cx: &mut Context<Self>,
  ) -> Result<bool, String> {
    self.trim_target(None, after, cx)
  }

  pub(in crate::review) fn trim_target(
    &mut self,
    parked: Option<&str>,
    after: Vec<Shot>,
    cx: &mut Context<Self>,
  ) -> Result<bool, String> {
    let (clips, tape) = self.edit_tape_mut(parked);
    if !tape.revise_intervals(clips, &after)? {
      return Ok(false);
    }
    self.install_target(parked, after, Focus::Playhead, None, cx);
    Ok(true)
  }

  fn install_target(
    &mut self,
    parked: Option<&str>,
    shots: Vec<Shot>,
    focus: Focus,
    replay: Option<Replay>,
    cx: &mut Context<Self>,
  ) {
    if let Some(Replay::Music(settings)) = replay {
      return self.revisit_music(parked, settings, cx);
    }
    let keep_clock = focus == Focus::Inputs
      || self
        .edit_view(parked)
        .tape
        .same_timing(&self.library.clips, &shots);
    if let Some(id) = parked {
      self.install_parked(id, shots, keep_clock);
      if focus == Focus::Inputs {
        self.refresh_library_uses(cx);
      }
    } else {
      self.install_shots(shots, focus, keep_clock, cx);
    }
    if let Some(Replay::Both(settings)) = replay {
      return self.revisit_music(parked, settings, cx);
    }
    if replay.is_some() || keep_clock {
      return;
    }

    // Only a new timing edit chooses between the finished mix and the
    // independent score. Undo and redo recover the exact previous settings.
    let target = self.edit_view(parked);
    let Ok(current) = target.music.settings() else {
      return;
    };
    let next = self.music_after_change(parked, current.clone(), target.tape.shots());
    if next != current {
      let (_, tape) = self.edit_tape_mut(parked);
      tape.order.history.link_music(current, next.clone());
      self.restore_tab_music(parked, next, cx);
    }
  }

  fn install_parked(&mut self, id: &str, shots: Vec<Shot>, keep_clock: bool) {
    let tab = self.tabs.get_mut(id).unwrap();
    let anchor = tab
      .tape
      .map
      .at(tab.bookmark.position)
      .map(|(row, source)| (tab.tape.map.entry(row).unwrap().index, source));
    tab.tape.commit_shots(&self.library.clips, shots);
    if !keep_clock {
      tab.bookmark.position = anchor
        .and_then(|(key, source)| {
          let row = tab.tape.map.row(key)?;
          let range = &tab.tape.map.entry(row)?.source;
          tab
            .tape
            .map
            .position(row, source.clamp(range.start, range.end - 1))
        })
        .unwrap_or_else(|| {
          tab
            .bookmark
            .position
            .min(tab.tape.duration().saturating_sub(1))
        });
    }
  }

  fn install_shots(
    &mut self,
    shots: Vec<Shot>,
    focus: Focus,
    keep_clock: bool,
    cx: &mut Context<Self>,
  ) {
    let (row, pair) = match focus {
      Focus::Row(row) => (row, None),
      Focus::Playhead | Focus::Inputs => (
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
    let clock = (matches!(focus, Focus::Playhead | Focus::Inputs) && pair.is_none() && keep_clock)
      .then(|| self.tape_position());

    self.drafts.clear_copy();
    self.music.pause();
    self.visible = shots.iter().map(|(index, _)| *index).collect();
    self.tape.commit_shots(&self.library.clips, shots);
    if !keep_clock || focus == Focus::Inputs {
      self.refresh_library_uses(cx);
    }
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
    self.tape.hover = None;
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
    self.pause_for_input(cx);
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
