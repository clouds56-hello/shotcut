//! Repeat a placement on the sequence clock. A tab remembers its choice,
//! but resolves both ends against the current edit on every use.
use super::*;

impl Model {
  pub fn repeat_candidate(&self) -> Option<&Cut> {
    if self.source.is_some() {
      return None;
    }
    self.timeline_cut()
  }

  pub fn set_shot_loop(&mut self, enabled: bool) -> Result<()> {
    if enabled {
      let cut = self
        .repeat_candidate()
        .context("Select a shot on the sequence first")?;
      self.navigation.shot_loops.insert(
        self.sequence.clone().context("No sequence selected")?,
        cut.placement.clone(),
      );
    } else if let Some(id) = &self.sequence {
      self.navigation.shot_loops.remove(id);
    }
    Ok(())
  }

  fn repeat_id(&self) -> Option<&Id> {
    self.navigation.shot_loops.get(self.sequence.as_ref()?)
  }

  pub fn shot_loop(&self) -> Option<&Cut> {
    let placement = self.repeat_id()?;
    self
      .repeat_candidate()
      .filter(|cut| &cut.placement == placement)
  }

  /// A source has its own transport. The cut stays parked behind it.
  /// An explicit visit to a different cut must not arm a future repeat.
  pub fn reconcile_shot_loop(&mut self) {
    if let Some(id) = &self.sequence
      && self.repeat_id().is_some()
      && self
        .timeline_cut()
        .is_none_or(|cut| self.repeat_id() != Some(&cut.placement))
    {
      self.navigation.shot_loops.remove(id);
    }
  }

  /// Keep an outgoing placement selected through its fade. The picture
  /// in Camera still includes both sides of the dissolve.
  pub(super) fn follow_shot_loop(&mut self) {
    if let Some(id) = self.repeat_id()
      && self
        .timeline_overlap()
        .is_some_and(|pair| &pair.outgoing.placement == id)
    {
      self.inspect_outgoing = Some(id.clone());
    }
    self.reconcile_shot_loop();
  }

  /// Prefetched pictures can already be in the dissolve before the
  /// playhead gets there. The resolver uses the ID only at that join.
  pub fn outgoing_choice(&self) -> Option<&Id> {
    self
      .shot_loop()
      .map(|cut| &cut.placement)
      .or(self.inspect_outgoing.as_ref())
  }

  pub fn playback_end(&self) -> Time {
    self
      .shot_loop()
      .and_then(|cut| cut.span.end().ok())
      .unwrap_or_else(|| self.duration())
  }

  pub fn playback_start(&self) -> Time {
    self.shot_loop().map_or(Time::ZERO, |cut| cut.span.start)
  }

  pub fn at_last_picture(&self) -> bool {
    self.current() >= last_frame_before(self.playback_end(), self.step())
  }

  pub fn fit_shot(&self) -> Result<crate::timeline::Viewport> {
    let cut = self
      .repeat_candidate()
      .context("Select a shot on the sequence first")?;
    crate::timeline::Viewport::fit_range(cut.span, self.total())
  }
}
