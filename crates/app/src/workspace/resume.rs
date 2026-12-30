//! A replacement build can continue the same inspection. Record checked
//! identities and local view choices only. The next normal close clears
//! these transient choices. Never put an edit graph in a workspace.
use super::Document;
use crate::{
  model::{Alignment, Audition, ClipView, Model, Reference, ReferenceSource, Visibility},
  review::{Panel, Review},
  versions::Proposal,
};
use anyhow::{Context as _, Result, ensure};
use review_core::{Id, Resolution, TableSpace, Time};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Presentation {
  pub panel: Panel,
  #[serde(default)]
  pub expanded_grade: Option<review_core::GradeTarget>,
  #[serde(default)]
  pub grade_page: crate::review::color::GradePage,
  #[serde(default)]
  pub cinema: bool,
  #[serde(default)]
  pub discussion: crate::review::discussion::Reading,
  #[serde(default)]
  pub browsing: crate::library::Browsing,
  pub audition: Audition,
  pub zoom: crate::magnify::Zoom,
  pub proxies: bool,
  pub scopes: bool,
  pub warnings: bool,
  pub sound: Option<Id>,
  pub solo: Option<Id>,
}

/// Used only to recover a lost socket response. No path or private
/// discussion text is part of the message read by the launcher.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Receipt {
  process_id: u32,
  update_instance: Option<Uuid>,
  build: String,
  replacement: String,
  working_id: Uuid,
  project_id: Uuid,
  token: Uuid,
  at: Time,
  sequence: Option<Id>,
  source: Option<Id>,
  mode: crate::model::Mode,
  zoom: f64,
  timeline_start: f64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Resume {
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(super) handoff: Option<Receipt>,
  token: Uuid,
  sequence: Option<Id>,
  sequence_at: Time,
  /// The saved tab belongs to the working edit, so an archived
  /// transition needs its own transient side for the replacement.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  reference_outgoing: Option<Id>,
  #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
  shot_loops: std::collections::BTreeMap<Id, Id>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  look: Option<crate::model::Look>,
  visibility: Visibility,
  clip_view: ClipView,
  table_space: TableSpace,
  alignment: Alignment,
  #[serde(default)]
  alignment_pinned: bool,
  reference: Option<ReferenceSource>,
  prior: Option<ReferenceSource>,
  choices: Vec<Resolution>,
  presentation: Presentation,
}

impl Resume {
  pub(super) fn capture(
    view: &Review,
    viewport: crate::timeline::Viewport,
    replacement: &str,
  ) -> Self {
    let m = &view.model;
    let proposal = view.versions.proposal.as_ref();
    Self {
      handoff: Some(Receipt {
        process_id: std::process::id(),
        update_instance: view.update_instance,
        build: crate::BUILD.to_owned(),
        replacement: replacement.to_owned(),
        working_id: m.status.id,
        project_id: m.status.project,
        token: m.status.token,
        at: m.current(),
        sequence: m.sequence.clone(),
        source: m.source.clone(),
        mode: m.view_mode(),
        zoom: f64::from(viewport.zoom),
        timeline_start: f64::from(viewport.start),
      }),
      token: m.status.token,
      sequence: m.sequence.clone(),
      sequence_at: m.at,
      reference_outgoing: if m.reference_only() {
        m.inspect_outgoing.clone()
      } else {
        None
      },
      shot_loops: m.navigation.shot_loops.clone(),
      look: m.look.clone(),
      visibility: m.visibility.clone(),
      clip_view: m.clip_view,
      table_space: m.table_space,
      alignment: m.alignment,
      alignment_pinned: m.alignment_pinned,
      reference: m.reference.as_ref().map(|r| r.source.clone()),
      prior: proposal
        .and_then(|p| p.prior.as_ref())
        .map(|r| r.source.clone()),
      choices: proposal.map(Proposal::resolutions).unwrap_or_default(),
      presentation: Presentation {
        panel: view.panel,
        expanded_grade: view.expanded_grade.clone(),
        grade_page: view.grade_page,
        cinema: view.cinema,
        discussion: view.comments.resume(),
        browsing: view.library.browsing(),
        audition: view.audition,
        zoom: view.image_zoom,
        proxies: view.proxies.enabled,
        scopes: view.scopes_open,
        warnings: view.show_warnings,
        sound: view.selected_sound().cloned(),
        solo: view.solo_sound().cloned(),
      },
    }
  }

  /// A stale comparison can be dropped independently of a private
  /// unsent message. The working identity was already checked by open.
  pub(super) fn restore_text(self, doc: &mut Document) {
    if self.presentation.discussion.unsent() {
      let panel = if self.presentation.panel == Panel::Comments {
        Panel::Comments
      } else {
        Panel::Picture
      };
      doc.resumed = Some((
        Presentation {
          panel,
          expanded_grade: None,
          grade_page: Default::default(),
          cinema: false,
          discussion: self.presentation.discussion,
          browsing: self.presentation.browsing,
          audition: Audition::B,
          zoom: Default::default(),
          proxies: self.presentation.proxies,
          scopes: false,
          warnings: false,
          sound: None,
          solo: None,
        },
        None,
      ));
    }
  }

  pub(super) fn restore(self, doc: &mut Document) -> Result<()> {
    if doc.model.status.token != self.token {
      self.restore_text(doc);
      return Ok(());
    }
    let mut zoom = crate::magnify::Zoom::default();
    zoom.select(
      self.presentation.zoom.scale,
      Some(self.presentation.zoom.center),
    )?;
    let mut proposal = None;
    let reference = match self.reference {
      None => None,
      Some(ReferenceSource::Update { target, combined }) => {
        let history = doc
          .model
          .history
          .as_ref()
          .context("Missing project history")?;
        let plan = doc.work.plan_rebase(history, &target, &self.choices)?;
        let prior = self.prior.map(|s| open_reference(doc, s)).transpose()?;
        let mut pending = Proposal::new(plan, prior);
        ensure!(
          !combined || pending.combined.is_some(),
          "Changed merge preview"
        );
        pending.show_combined = combined;
        let reference = pending.reference();
        proposal = Some(pending);
        Some(reference)
      }
      Some(source) => Some(open_reference(doc, source)?),
    };
    let m = &mut doc.model;
    m.reference = reference;
    if let Some(sequence) = self.sequence
      && m.sequence.as_ref() != Some(&sequence)
    {
      m.position_reference(sequence, self.sequence_at)?;
    }
    m.alignment = self.alignment;
    m.alignment_pinned = self.alignment_pinned;
    m.at = self.sequence_at;
    m.constrain_comparison()?;
    if let Some(outgoing) = self.reference_outgoing {
      ensure!(
        m.reference_only()
          && m
            .timeline_overlap()
            .is_some_and(|p| p.outgoing.placement == outgoing),
        "Changed reference transition"
      );
      // A library source can be in front of this parked join. Its
      // own time and inspector must not be disturbed by the restore.
      m.inspect_outgoing = Some(outgoing);
    }
    m.navigation.shot_loops = self.shot_loops;
    m.reconcile_shot_loop();
    // This inspection belongs only to the checked handoff. A normal
    // workspace open uses the saved taking lens. Live changes have
    // their own compatibility check in Model::refresh.
    m.look = self.look.and_then(|look| look.bind(m)).filter(|look| {
      look.camera.panorama().is_some()
        && look.held_auto_zoom.is_none_or(|config| config.valid())
        && look
          .camera
          .checked_panorama(&look.shot, look.camera.projection)
          .is_ok()
    });
    ensure!(
      !m.panorama_pair() || m.look.is_some(),
      "Missing panorama inspection"
    );
    m.visibility = self.visibility;
    m.visibility.reconcile(&m.project);
    m.clip_view = self.clip_view;
    m.table_space = self.table_space;
    doc.resumed = Some((
      Presentation {
        zoom,
        ..self.presentation
      },
      proposal,
    ));
    Ok(())
  }

  pub(super) fn matches(&self, restored: &Document, m: &Model) -> bool {
    let r = &restored.model;
    r.status.id == m.status.id
      && r.status.token == self.token
      && r.sequence == self.sequence
      && r.at == self.sequence_at
      && r.reference_only() == m.reference_only()
      && (!m.reference_only() || r.inspect_outgoing == m.inspect_outgoing)
      && r.navigation.same_tabs(&m.navigation)
      && r.current() == m.current()
      && r.source == m.source
      && r.mode == m.mode
      && r.view_mode() == m.view_mode()
      && r.pose().yaw == m.pose().yaw
      && r.pose().pitch == m.pose().pitch
      && r.pose().zoom == m.pose().zoom
      && r.guides == m.guides
      && r.motion_trails == m.motion_trails
      && r.motion_point == m.motion_point
      && r.alignment == m.alignment
      && r.alignment_pinned == m.alignment_pinned
      && r.reference.as_ref().map(|a| &a.source) == self.reference.as_ref()
      && r.clip_view == self.clip_view
      && r.look == m.look
      && r.visibility == self.visibility
      && r
        .scene_lanes
        .as_ref()
        .map(|l| (&l.tracks.scene, &l.tracks.branch))
        == m
          .scene_lanes
          .as_ref()
          .map(|l| (&l.tracks.scene, &l.tracks.branch))
      && restored
        .resumed
        .as_ref()
        .is_some_and(|(settings, _)| settings == &self.presentation)
  }
}

fn open_reference(doc: &Document, source: ReferenceSource) -> Result<Reference> {
  let m = &doc.model;
  let history = || m.history.as_ref().context("Missing project history");
  let project = match &source {
    ReferenceSource::Revision { revision } => {
      let (id, project) = history()?.snapshot(*revision)?;
      ensure!(id == m.status.project, "Changed project history");
      project.into()
    }
    ReferenceSource::Base { revision } => {
      let (status, project) = doc.work.recorded_base(m.status.token)?;
      ensure!(status.base == *revision, "Changed recorded base");
      project.into()
    }
    ReferenceSource::Thread { id, base, point } => {
      let saved = history()?.thread_source(*id)?;
      let subject = history()?.thread(*id, None, 1)?.head.subject;
      ensure!(
        saved.project_id == m.status.project && saved.base == *base && subject.point == **point,
        "Changed discussion"
      );
      saved.project.into()
    }
    ReferenceSource::Delivery {
      id,
      sequence,
      base,
      created_ms,
    } => {
      let snapshot = history()?.delivery(*id)?;
      let d = snapshot.delivery;
      ensure!(
        d.project == m.status.project
          && &d.base == base
          && &d.sequence == sequence
          && &d.created_ms == created_ms,
        "Changed export"
      );
      snapshot.project.into()
    }
    ReferenceSource::Working { name, status } => {
      let active = doc
        .session
        .working
        .as_deref()
        .context("Missing working file")?;
      ensure!(
        status.project == m.status.project,
        "Changed project identity"
      );
      return crate::alternatives::open_snapshot(active, name.clone(), status.clone());
    }
    ReferenceSource::PanoramaPreview {} => m.project.clone(),
    ReferenceSource::ShotOriginal { .. } => {
      ensure!(m.can_compare_shot_original(), "Missing shot original");
      m.project.clone()
    }
    ReferenceSource::ShotCameras { .. } => {
      ensure!(m.can_compare_shot_cameras(), "Missing shot framing");
      m.project.clone()
    }
    ReferenceSource::ClipFraming { clip } => {
      ensure!(
        m.source.as_ref() == Some(clip) && m.suggestion().is_some(),
        "Missing clip framing"
      );
      m.project.clone()
    }
    ReferenceSource::BeforeGrade { owner, pass } => {
      ensure!(
        m.project.get(owner)?.object.grade(pass).is_some()
          && m
            .source
            .as_ref()
            .is_none_or(|input| Model::source_uses_grade_owner(&m.project, input, owner)),
        "Missing grade"
      );
      m.project.clone()
    }
    ReferenceSource::Candidate { id, folder, path } => {
      return Model::candidate_reference(&m.project, id.clone(), folder.clone(), path.clone());
    }
    ReferenceSource::Update { .. } => anyhow::bail!("Cannot nest pending updates"),
  };
  Ok(Reference { source, project })
}
