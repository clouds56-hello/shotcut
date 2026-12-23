//! Keep the placement being inspected alongside the actual picture.
//! A pending seek can already have cleared the outgoing side and can
//! even be in another transition between two uses of the same shot.
use super::*;
use review_core::Cut;

impl Displayed {
  pub(super) fn slot(&self) -> model::FrameSlot<'_> {
    model::FrameSlot {
      at: self.at,
      outgoing: self.outgoing.as_ref(),
    }
  }

  pub(super) fn select_placement(&mut self, m: &Model) {
    // Only a complete blend may adopt a newer choice without rendering
    // again. An isolated side or placement-aligned pair owns its choice.
    if !m.inspection_changes_picture() {
      self.outgoing = m.outgoing_choice().cloned();
    }
  }
}

impl Preview {
  /// Selecting a different side of a blend can leave both surfaces
  /// untouched. Do not move an earlier picture to a newly requested side.
  pub(crate) fn inspect_placement(&mut self, m: &Model) {
    if let Some(frame) = &mut self.latest
      && frame.at == m.current()
    {
      frame.select_placement(m);
    }
  }

  pub(crate) fn inspected_cut<'a>(&self, m: &'a Model) -> Option<&'a Cut> {
    if m.source.is_some() {
      return None;
    }
    m.timeline_cut_at(self.front_slot(m))
  }

  pub(crate) fn front_slot<'a>(&'a self, m: &'a Model) -> model::FrameSlot<'a> {
    self
      .latest
      .as_ref()
      .map_or_else(|| m.frame_slot(m.current()), Displayed::slot)
  }

  pub(crate) fn inspected_part<'a>(&self, m: &'a Model) -> Option<&'a (Id, Id)> {
    if m.reference_only() {
      return None;
    }
    let item = m.expanded_layer.as_ref()?;
    let input = m
      .source
      .as_ref()
      .or_else(|| self.inspected_cut(m).map(|c| &c.shot))?;
    (m.input_scene(input) == Some(&item.0)).then_some(item)
  }

  pub(crate) fn picture_clock<'a>(&'a self, m: &'a Model) -> model::PictureClock<'a> {
    model::PictureClock {
      model: m,
      project: self.shown_project(m),
      at: self.monitor_slot(m),
      cut: self.inspected_cut(m),
    }
  }

  pub(crate) fn inspection_status(&self, m: &Model) -> Option<serde_json::Value> {
    let clock = self.picture_clock(m);
    let (shot, local) = if let Some(id) = &m.source {
      let film = clock.project.filmed_input(id)?;
      (film.id, film.shot_at(clock.at).ok()?)
    } else {
      let cut = clock.cut?;
      (&cut.shot, cut.span.local(clock.at).ok()??)
    };
    Some(serde_json::json!({
      "shot":shot, "at":clock.at, "local":local, "placement":clock.cut.map(|c| &c.placement),
      "held":clock.at!=m.current(), "reference":m.reference_only()
    }))
  }

  /// A safe live refresh only keeps a picture when its input routes
  /// still match. Numeric readings must come from the retained snapshot.
  pub(crate) fn shown_project<'a>(&'a self, m: &'a Model) -> &'a Arc<Project> {
    self.held.as_ref().map_or(&m.project, |old| &old.project)
  }
}
