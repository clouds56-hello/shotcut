//! A temporary pair shares both the working graph and the clock. Only the
//! reference render skips the chosen pass. No detached revision is needed.
use super::*;
use crate::model::{Alignment, Mode, Reference, ReferenceSource};
use crate::versions::{Loaded, Write};
use review_core::{Edit, GradeTarget, Id};

mod drag;
pub(crate) use drag::GradeDrag;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradePage {
  #[default]
  Tone,
  Filters,
  Table,
}

/// Bind a native operation to the working picture it describes. The
/// working token alone cannot guard a seek or a change of dissolve side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColorFrame {
  token: uuid::Uuid,
  source: Option<Id>,
  placement: Option<Id>,
  at: Time,
  expanded: Option<GradeTarget>,
  pub shot: Option<Id>,
  pub sequence: Option<Id>,
}

impl Review {
  pub fn color_frame(&self) -> ColorFrame {
    let m = &self.model;
    let cut = m.inspected_cut().filter(|_| m.source.is_none());
    ColorFrame {
      token: m.status.token,
      source: m.source.clone(),
      placement: cut.map(|c| c.placement.clone()),
      at: m.current(),
      expanded: self.expanded_grade.clone(),
      shot: cut.map(|c| c.shot.clone()).or_else(|| {
        m.project
          .filmed_input(m.source.as_ref()?)
          .map(|film| film.id.clone())
      }),
      sequence: m.sequence.clone().filter(|_| m.source.is_none()),
    }
  }

  pub fn color_wait(&self) -> Option<&'static str> {
    if self.versions.busy() || self.files.editing() || self.opening {
      Some("Waiting for the working file…")
    } else if self.versions.proposal.is_some()
      || (self.model.reference.is_some() && self.model.grade_comparison().is_none())
    {
      Some("Finish the comparison before editing color")
    } else if self.transport.playing() || self.drag.is_some() && self.grade_drag().is_none() {
      Some("Pause to adjust color")
    } else if self.grade_drag().is_none()
      && (self.preview.current_slot() != Some(self.model.current())
        || self.preview.shown_time(&self.model, false).is_none())
    {
      Some("Waiting for the current picture")
    } else {
      None
    }
  }

  pub fn edit_color(
    &mut self,
    expected: &ColorFrame,
    edits: Vec<Edit>,
    expand: Option<(GradeTarget, GradePage)>,
    cx: &mut Context<Self>,
  ) {
    if let Err(error) = self.submit_color(expected, edits, expand) {
      self.versions.error = Some(error.to_string());
    }
    cx.notify();
  }

  fn submit_color(
    &mut self,
    expected: &ColorFrame,
    edits: Vec<Edit>,
    expand: Option<(GradeTarget, GradePage)>,
  ) -> Result<()> {
    ensure!(
      self.coloring() && self.model.can_inspect_color() && &self.color_frame() == expected,
      "The picture changed. Check the current grade."
    );
    if let Some(reason) = self.color_wait() {
      anyhow::bail!("{reason}");
    }
    let token = expected.token;
    let work = self.work.clone();
    self.versions.start(Some(Write::Color), move || {
      let snapshot = work.apply(token, review_store::Actor::Human, &edits)?;
      Ok(Loaded::Written(Box::new(snapshot), Write::Color))
    })?;
    self.adding_grade = None;
    if let Some((target, page)) = expand {
      self.reveal_grade_settings();
      self.expanded_grade = Some(target);
      self.grade_page = page;
    }
    Ok(())
  }
}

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
    self.adding_grade = None;
    self.grade_page = GradePage::Tone;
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
