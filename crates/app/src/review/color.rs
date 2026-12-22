//! A temporary pair shares both the working graph and the clock. Only the
//! reference render skips the chosen pass. No detached revision is needed.
use super::*;
use crate::model::{Alignment, Mode, Reference, ReferenceSource};
use review_core::Id;

impl Review {
  pub(super) fn compare_grade(&mut self, owner: Id, pass: Id) -> Result<()> {
    let m = &self.model;
    ensure!(
      m.can_inspect_color(),
      "Select a shot, filmed clip or sequence to compare a grade"
    );
    ensure!(
      m.reference.is_none() || m.grade_comparison().is_some(),
      "Finish the current comparison before isolating a grade"
    );
    ensure!(
      m.project.get(&owner)?.object.grade(&pass).is_some(),
      "Unknown grade '{pass}' on '{owner}'"
    );
    self.check_source_grade(&owner)?;
    ensure!(!self.versions.busy(), "Wait for History to finish");
    self.alternatives.cancel();
    self.versions.reset_pair();
    let m = &mut self.model;
    m.visibility.bypassed.remove(&(owner.clone(), pass.clone()));
    m.set_view_mode(Mode::Camera)?;
    m.alignment = Alignment::Placement;
    m.reference = Some(Reference {
      source: ReferenceSource::BeforeGrade { owner, pass },
      project: m.project.clone(),
    });
    self.comparison_changed();
    Ok(())
  }

  pub(super) fn close_grade_pair(&mut self) {
    if self.model.grade_comparison().is_some() {
      self.model.reference = None;
      self.versions.reset_pair();
      self.comparison_changed();
    }
  }

  pub(super) fn preview_grade(&mut self, owner: Id, pass: Id, enabled: bool) -> Result<()> {
    ensure!(
      self
        .model
        .project
        .get(&owner)?
        .object
        .grade(&pass)
        .is_some(),
      "Unknown grade '{pass}' on '{owner}'"
    );
    if self.model.grade_comparison() == Some((&owner, &pass)) {
      self.close_grade_pair();
    }
    let key = (owner, pass);
    if enabled {
      self.model.visibility.bypassed.remove(&key);
    } else {
      self.model.visibility.bypassed.insert(key);
    }
    Ok(())
  }
}

impl Review {
  pub(super) fn sync_scopes(&mut self) -> bool {
    let enabled = self.scopes_open && self.coloring();
    let warnings = self.show_warnings && self.coloring();
    let changed = self.preview.scopes != enabled || self.preview.warnings != warnings;
    self.preview.warnings = warnings;
    self.preview.scopes = enabled;
    changed
  }

  pub(super) fn scope_status(&self, reference: bool) -> Option<Value> {
    if !self.preview.scopes || self.preview.shown_time(&self.model, reference).is_none() {
      return None;
    }
    let frame = self.preview.image(reference)?.as_ref().ok()?;
    Some(match frame.color.as_ref()? {
      Ok(result) => json!({
        "size":result.size,"samples":result.samples,"transparent":result.transparent,
        "below":result.below,"above":result.above,
      }),
      Err(message) => json!({"error":message}),
    })
  }

  pub fn coloring(&self) -> bool {
    self.show_inspector && self.active_panel() == Panel::Color
  }

  pub fn shown_grades(&self) -> &[review_core::GradeUse] {
    self
      .preview
      .image(false)
      .and_then(|frame| frame.as_ref().ok())
      .map_or(&[], |frame| frame.grades())
  }

  pub(super) fn check_source_grade(&self, owner: &Id) -> Result<()> {
    if let Some(source) = &self.model.source {
      ensure!(
        crate::model::Model::source_uses_grade_owner(&self.model.project, source, owner),
        "Grade does not belong to this input"
      );
    }
    Ok(())
  }

  pub(super) fn validate_grade(&self, focus: &control::GradeTarget) -> Result<()> {
    ensure!(
      self
        .model
        .project
        .get(&focus.owner)?
        .object
        .grade(&focus.pass)
        .is_some(),
      "Unknown grade '{}' on '{}'",
      focus.pass,
      focus.owner
    );
    Ok(())
  }

  pub(super) fn open_color(&mut self, focus: Option<control::GradeTarget>) -> Result<()> {
    self.model.set_view_mode(Mode::Camera)?;
    self.panel = Panel::Color;
    self.show_inspector = true;
    if let Some(control::GradeTarget { owner, pass }) = &focus {
      self.reveal_grade(owner, pass);
    }
    self.expanded_grade = focus;
    Ok(())
  }

  pub fn grade_label(&self, owner: &Id, pass: &Id, reference: bool) -> String {
    let live = self
      .shown_grades()
      .iter()
      .find(|g| &g.owner == owner && &g.pass == pass);
    if reference {
      return format!("Without {pass} · {}", self.model.label(owner));
    }
    match live {
      Some(g) if g.neutral => format!("{pass} · Neutral"),
      Some(_) => format!("With {pass} · Live"),
      None if self.preview.image(false).is_some_and(Result::is_ok) => {
        format!("{pass} · Outside shot")
      }
      None => format!("{pass} · Waiting for picture"),
    }
  }
}
