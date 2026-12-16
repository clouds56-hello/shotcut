use super::*;

impl Browser {
  pub(in crate::review) fn adjacent_file(
    &self,
    reverse: bool,
    allow_outside: bool,
  ) -> Option<usize> {
    let tape = self.tape.index.as_ref()?;
    let row = match self.selected.and_then(|i| tape.row(i)) {
      Some(i) => i.checked_add_signed(if reverse { -1 } else { 1 })?,
      None if allow_outside => {
        if reverse {
          tape.entries.len().checked_sub(1)?
        } else {
          0
        }
      }
      None => return None,
    };
    Some(tape.entries.get(row)?.file)
  }
}

impl Review {
  // A prepared player already owns the next recording. Only update the UI
  // selection and per-file state here, without a second load or seek.
  pub(in crate::review) fn select_warm_file(&mut self, file: usize, cx: &mut Context<Self>) {
    self.clear_skim(cx);
    self.select_file(Some(file), SourceView::default());
    if let Some(entry) = self.files.tape.index.as_ref().and_then(|t| t.entry(file)) {
      self.files.view.prepare(entry.source.clone());
      self.files.dimensions = Some(entry.dimensions);
    }
  }

  pub(in crate::review) fn seek_file_tape(
    &mut self,
    time: u64,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let (file, at) = self
      .files
      .file_tape_point(time)
      .ok_or("Choose a time on the active File Tape.")?;
    if self.loading || self.scrub.is_some() {
      return Err("Finish loading or dragging before seeking.".into());
    }
    if self.files.selected == Some(file) && self.snapshot.ready {
      self.seek_file(at, cx)
    } else {
      self.load_file(Some((file, Some(at))), SourceView::default(), cx);
      Ok(())
    }
  }

  // Explicit play at the end restarts the tape. Reaching the end during
  // playback stops there. A filter never moves a paused selection by itself.
  pub(in crate::review) fn start_file_tape(&mut self, rate: f32, cx: &mut Context<Self>) -> bool {
    let Some(index) = &self.files.tape.index else {
      return false;
    };
    let reverse = rate < 0.;
    let current = self.files.selected.and_then(|i| index.entry(i));
    if current.is_some() {
      if self.file_time()
        != if reverse {
          self.snapshot.start_ms
        } else {
          self.snapshot.end_ms
        }
      {
        return false;
      }
      if self.files.adjacent_file(reverse, false).is_some() {
        if let Ok(player) = &mut self.player {
          player.pause();
          self.snapshot = player.snapshot();
        }
        self.follow_tape(Some(rate), cx);
        cx.notify();
        return true;
      }
    }
    let edge = if reverse {
      index.entries.last()
    } else {
      index.entries.first()
    };
    let Some(edge) = edge else { return false };
    let at = if reverse {
      edge.source.end
    } else {
      edge.source.start
    };
    self.load_file(Some((edge.file, Some(at))), SourceView::default(), cx);
    self.finish_native_switch(at, rate, false, cx);
    true
  }

  pub(in crate::review) fn step_file_tape(&mut self, back: bool, cx: &mut Context<Self>) -> bool {
    let Some(file) = self.files.adjacent_file(back, false) else {
      return false;
    };
    let at_edge = if back {
      self.file_time() <= self.snapshot.start_ms
    } else {
      self.file_time() == self.snapshot.end_ms
        || self
          .player
          .as_ref()
          .ok()
          .and_then(Player::frame_bounds)
          .is_some_and(|bounds| bounds.end == self.snapshot.end_ms)
    };
    if !at_edge {
      return false;
    }
    let Some(entry) = self.files.tape.index.as_ref().and_then(|i| i.entry(file)) else {
      return false;
    };
    let at = if back {
      entry.source.end
    } else {
      entry.source.start
    };
    self.load_file(Some((file, Some(at))), SourceView::default(), cx);
    if back {
      self.finish_native_switch(at, 0., true, cx);
    }
    true
  }
}
