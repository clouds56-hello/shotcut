//! All navigation state lives here, outside the persisted project and the
//! working copy. A placement ID anchors the playhead across live edits.
mod comparison;
mod navigation;
mod parts;
mod ranges;
mod repeat;
mod visibility;
use crate::transport::Subject;
use anyhow::{Context, Result, bail, ensure};
pub use comparison::{Alignment, Gap};
pub(crate) use comparison::{CameraPair, CameraReturn, ShotReturn};
pub use navigation::{Navigation, Viewpoints};
pub use parts::{MotionPoint, PartList, PartRow, part_label, part_name};
pub use ranges::{Occurrences, UseTarget, UseTime};
use review_core::{
  Content, Cut, Effect, Frame, Id, MediaKind, Object, Picture, Project, ResolvedEffect, Time,
};
use review_render::Observer;
use review_store::{History, HistoryInfo, Snapshot, Status, WorkingCopy};
use serde::{Deserialize, Serialize};
use std::{
  collections::BTreeSet,
  sync::{Arc, mpsc},
  thread,
  time::Duration,
};
use uuid::Uuid;
pub use visibility::{LayerScope, Mask as VisibilityMask, SoloFrame, Switches, Visibility};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
  #[default]
  Camera,
  Canvas,
  Scene,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Audition {
  A,
  #[default]
  B,
}

pub use review_core::SourceScope as Scope;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipView {
  #[default]
  Original,
  Gate,
  Framed,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ReferenceSource {
  ShotOriginal {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    guides: bool,
  },
  ShotCameras {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    guides: bool,
  },
  ClipFraming {
    clip: Id,
  },
  Thread {
    id: Uuid,
    base: Uuid,
    point: Box<review_core::ReviewPoint>,
  },
  Delivery {
    id: Uuid,
    sequence: Id,
    base: Uuid,
    created_ms: i64,
  },
  BeforeGrade {
    owner: Id,
    pass: Id,
  },
  Base {
    revision: Uuid,
  },
  Update {
    target: review_store::RebaseTarget,
    combined: bool,
  },
  Revision {
    revision: Uuid,
  },
  Working {
    name: String,
    status: Status,
  },
  Candidate {
    id: Id,
    folder: Option<Id>,
    path: String,
  },
}

impl ReferenceSource {
  /// A monitor variant derived from the working edit has no history
  /// of its own and cannot supply a separate sequence or folder list.
  pub fn is_preview(&self) -> bool {
    matches!(
      self,
      Self::Candidate { .. }
        | Self::BeforeGrade { .. }
        | Self::ClipFraming { .. }
        | Self::ShotCameras { .. }
        | Self::ShotOriginal { .. }
    )
  }
}

pub struct Reference {
  pub source: ReferenceSource,
  pub project: Arc<Project>,
}

impl Reference {
  pub fn revision(&self) -> Option<Uuid> {
    match self.source {
      ReferenceSource::Revision { revision } => Some(revision),
      _ => None,
    }
  }
}

pub struct Overlap<'a> {
  pub outgoing: &'a Cut,
  pub incoming: &'a Cut,
  pub transition: &'a review_core::Transition,
  pub progress: f64,
}

pub struct Model {
  pub project: Arc<Project>,
  pub status: Status,
  pub history: Option<History>,
  pub info: Option<HistoryInfo>,
  pub reference: Option<Reference>,
  pub alignment: Alignment,
  pub alignment_pinned: bool,
  parked: Option<comparison::Bookmark>,
  pub sequence: Option<Id>,
  pub viewport: crate::timeline::Viewport,
  pub cuts: Vec<Cut>,
  pub speed_track: crate::timeline::SpeedTrack,
  pub camera_track: crate::timeline::CameraTrack,
  pub overlay_rows: Vec<Vec<crate::timeline::LayerStrip>>,
  pub scene_lanes: Option<crate::timeline::SceneLanes>,
  pub lane_notice: Option<String>,
  pub at: Time,
  pub source: Option<Id>,
  pub occurrences: Result<Occurrences, String>,
  pub source_shots: Vec<Id>,
  source_at: Time,
  pub cadence: Option<Time>,
  pub mode: Mode,
  pub clip_view: ClipView,
  pub inspect_outgoing: Option<Id>,
  pub observer: Observer,
  pub navigation: Navigation,
  pub table_space: review_core::TableSpace,
  pub guides: bool,
  pub motion_trails: bool,
  pub motion_point: Option<MotionPoint>,
  pub expanded_layer: Option<(Id, Id)>,
  pub frame_layer: bool,
  pub visibility: Visibility,
  pub scope: Scope,
}

fn unindexed_step() -> Time {
  Time::new(1, 30).unwrap()
}

fn last_frame_before(end: Time, step: Time) -> Time {
  let start = end
    .index_of(step)
    .and_then(|n| step.times(n))
    .unwrap_or_default();
  if start == end {
    start.minus(step).unwrap_or_default()
  } else {
    start
  }
}

impl Model {
  pub fn open(state: Snapshot, history: Option<History>, sequence: Option<Id>) -> Result<Self> {
    let info = history.as_ref().map(History::info).transpose()?;
    ensure!(
      info
        .as_ref()
        .is_none_or(|h| h.project == state.status.project
          && h.revisions.iter().any(|r| r.id == state.status.base)),
      "the working file and history must refer to the same project revision"
    );
    let project = Arc::new(state.project);
    if let Some(id) = &sequence {
      project.sequence(id)?;
    }
    let sequence = sequence.or_else(|| first_sequence(&project));
    let cuts = sequence
      .as_ref()
      .map(|id| project.cuts(id))
      .transpose()?
      .unwrap_or_default();
    let overlay_rows = crate::timeline::overlay_rows(&project, sequence.as_ref(), &cuts)?;
    Ok(Self {
      speed_track: crate::timeline::SpeedTrack::build(&project, &cuts),
      camera_track: crate::timeline::CameraTrack::build(&project, &cuts)?,
      project,
      overlay_rows,
      scene_lanes: None,
      lane_notice: None,
      status: state.status,
      history,
      info,
      reference: None,
      alignment: Alignment::default(),
      alignment_pinned: false,
      parked: None,
      sequence,
      viewport: Default::default(),
      cuts,
      at: Time::ZERO,
      source: None,
      occurrences: Ok(Occurrences::default()),
      source_shots: Vec::new(),
      source_at: Time::ZERO,
      cadence: None,
      mode: Mode::Camera,
      clip_view: ClipView::Original,
      inspect_outgoing: None,
      observer: Observer::default(),
      navigation: Navigation::default(),
      table_space: Default::default(),
      guides: true,
      motion_trails: false,
      motion_point: None,
      expanded_layer: None,
      frame_layer: false,
      visibility: Visibility::default(),
      scope: Scope::Assets,
    })
  }

  pub fn subject(&self) -> Option<Subject> {
    self
      .source
      .clone()
      .map(Subject::Source)
      .or_else(|| self.sequence.clone().map(Subject::Sequence))
  }

  pub fn is_table(&self, id: &Id) -> bool {
    matches!(
      self.project.get(id).map(|entry| &entry.object),
      Ok(Object::Media(review_core::Media {
        media: MediaKind::Lut3d { .. },
        ..
      }))
    )
  }

  pub fn plot_source(&self) -> Option<&Id> {
    self
      .source
      .as_ref()
      .filter(|id| !is_picture(&self.project, id))
  }

  pub fn suggestion(&self) -> Option<&review_core::CameraSuggestion> {
    self
      .project
      .clip(self.source.as_ref()?)
      .ok()?
      .suggested_camera
      .as_ref()
  }

  pub fn framing_pair(&self) -> bool {
    self.camera_pair() == Some(CameraPair::Clip)
  }

  /// The clip's original is the relevant comparison while inspecting its
  /// suggested camera. The revision picker remains available in History.
  pub fn offer_original(&self) -> bool {
    self.view_mode() == Mode::Camera
      && self.reference.is_none()
      && self.clip_view != ClipView::Original
      && self.suggestion().is_some()
  }

  pub fn archived_sequence(&self) -> Option<&Id> {
    match &self.reference.as_ref()?.source {
      ReferenceSource::Delivery { sequence, .. } => Some(sequence),
      ReferenceSource::Thread { point, .. } => Some(&point.sequence),
      _ => None,
    }
  }

  pub fn audio_pair(&self) -> bool {
    if self.time_compare()
      && let (Some(subject), Some(a)) = (self.subject(), &self.reference)
    {
      return subject.sound(&self.project) || subject.sound(&a.project);
    }
    self.plot_source().is_some_and(|id| {
      is_audio(&self.project, id)
        && self
          .reference
          .as_ref()
          .is_some_and(|r| is_audio(&r.project, id))
    })
  }

  pub fn plot_error(&self) -> Option<&'static str> {
    let id = self.plot_source()?;
    let earlier = &self.reference.as_ref()?.project;
    match earlier.get(id) {
      Err(_) => None,
      Ok(e)
        if matches!(e.object, Object::Animation(_))
          && matches!(
            self.project.get(id).map(|e| &e.object),
            Ok(Object::Animation(_))
          ) =>
      {
        None
      }
      Ok(_) if self.audio_pair() => None,
      Ok(_) => Some("The reference has a different source type."),
    }
  }

  pub fn current(&self) -> Time {
    if self.source.is_some() {
      self.source_at
    } else {
      self.at
    }
  }
  pub fn duration(&self) -> Time {
    self
      .source
      .as_ref()
      .map(|id| self.project.duration(id).ok().flatten().unwrap_or_default())
      .unwrap_or_else(|| self.total())
  }
  pub fn step(&self) -> Time {
    if self.source.is_none()
      && let Some(id) = &self.sequence
      && let Ok(seq) = self.sequence_project().sequence(id)
    {
      return seq.frame_duration;
    }
    self
      .cadence
      .filter(|_| self.source.is_some())
      .unwrap_or_else(unindexed_step)
  }
  pub fn frame_start(&self, t: Time) -> Time {
    let step = self.step();
    t.index_of(step).and_then(|n| step.times(n)).unwrap_or(t)
  }
  pub fn last_frame(&self) -> Time {
    last_frame_before(self.duration(), self.step())
  }
  pub fn seek(&mut self, t: Time) {
    let at = if t >= self.duration() {
      self.last_frame()
    } else {
      t
    };
    if self.source.is_some() {
      self.source_at = at
    } else {
      self.at = at;
      self.retain_transition_side();
      self.follow_shot_loop();
    }
  }
  pub fn step_by(&mut self, forward: bool) {
    let here = self.current();
    let lower = self.frame_start(here);
    let at = if forward {
      lower.plus(self.step()).unwrap_or(here)
    } else if lower == here {
      lower.minus(self.step()).unwrap_or_default()
    } else {
      lower
    };
    self.seek(at);
  }
  pub fn cut(&self) -> Option<&Cut> {
    self.project.cut_at(self.sequence.as_ref()?, self.at).ok()
  }
  pub fn overlap(&self) -> Option<Overlap<'_>> {
    self.overlap_in(&self.cuts)
  }

  /// An archived film has its own placements. Keep reference selection
  /// separate from live-only operations such as editing a layer.
  pub fn timeline_overlap(&self) -> Option<Overlap<'_>> {
    self.overlap_in(self.picture_cuts())
  }

  fn overlap_in<'a>(&self, cuts: &'a [Cut]) -> Option<Overlap<'a>> {
    let current = cuts
      .partition_point(|c| c.span.start <= self.at)
      .checked_sub(1)?;
    let incoming = cuts.get(current)?;
    let (transition, progress) = incoming.transition_at(self.at)?;
    let outgoing = cuts.get(current.checked_sub(1)?)?;
    Some(Overlap {
      outgoing,
      incoming,
      transition,
      progress,
    })
  }

  /// The live inspector never receives an object from the other edit.
  pub fn inspected_cut(&self) -> Option<&Cut> {
    if self.reference_only() {
      None
    } else {
      self.timeline_cut()
    }
  }

  /// The picture lanes stay on the sequence while a source is open.
  /// A removed sequence being reviewed uses the reference's own cuts.
  pub fn timeline_cut(&self) -> Option<&Cut> {
    if let Some(pair) = self.timeline_overlap()
      && self.inspect_outgoing.as_ref() == Some(&pair.outgoing.placement)
    {
      return Some(pair.outgoing);
    }
    self
      .sequence_project()
      .cut_at(self.sequence.as_ref()?, self.at)
      .ok()
  }

  pub fn timeline_label(&self, id: &Id) -> String {
    self
      .sequence_project()
      .get(id)
      .map_or_else(|_| id.to_string(), |e| e.name.clone())
  }

  fn retain_transition_side(&mut self) {
    if let Some(id) = &self.inspect_outgoing
      && self
        .timeline_overlap()
        .is_none_or(|pair| &pair.outgoing.placement != id)
    {
      self.inspect_outgoing = None;
    }
  }

  pub fn inspect_side(&mut self, placement: Id) -> Result<()> {
    ensure!(
      self.source.is_none(),
      "return to the sequence to inspect a transition"
    );
    let pair = self
      .timeline_overlap()
      .context("no transition at the playhead")?;
    ensure!(
      placement == pair.incoming.placement || placement == pair.outgoing.placement,
      "expected one of the two active placements"
    );
    self.inspect_outgoing = (placement == pair.outgoing.placement).then_some(placement);
    self.reconcile_shot_loop();
    Ok(())
  }

  pub fn select_shot(&mut self, placement: &Id) -> Result<()> {
    let sequence = self.sequence.as_ref().context("no sequence selected")?;
    self.at = self
      .sequence_project()
      .placement(sequence, placement)?
      .span
      .start;
    self.inspect_outgoing = None;
    self.reconcile_shot_loop();
    self.select_source(None)
  }
  fn map_occurrences(&mut self) {
    self.source_shots = self
      .source
      .as_ref()
      .and_then(|id| self.project.dependents(id).ok())
      .into_iter()
      .flatten()
      .filter(|id| self.project.shot(id).is_ok())
      .collect();
    self.occurrences = match &self.source {
      Some(id) => self
        .project
        .input_occurrences(id)
        .map(|items| Occurrences::new(items, self.sequence.as_ref()))
        .map_err(|e| e.to_string()),
      None => Ok(Occurrences::default()),
    };
  }
  pub fn label(&self, id: &Id) -> String {
    self
      .project
      .get(id)
      .map_or_else(|_| id.to_string(), |e| e.name.clone())
  }

  pub fn refresh(&mut self, state: Snapshot) -> Result<Refresh> {
    let old = self.project.clone();
    let at = self.current();
    let duration = self.duration();
    let total = self.live_total();
    let subject = self.subject();
    let old_sequence = self.sequence.clone();
    ensure!(
      self.status.id == state.status.id && self.status.project == state.status.project,
      "the open working file was replaced"
    );
    let shared = self.shared_timeline();
    let anchor = self.anchor();
    // A live edit may remove the film while its earlier cut is playing.
    // Keep A and its time. Park the next available live sequence for exit.
    let immutable = !self.preview_pair();
    let inspecting_reference = (self.reference_only()
      || (shared && immutable && self.source.is_none()))
      && self.reference_cuts().is_some()
      && self
        .sequence
        .as_ref()
        .is_some_and(|id| state.project.sequence(id).is_err());
    let selection = self
      .sequence
      .clone()
      .filter(|id| inspecting_reference || state.project.sequence(id).is_ok())
      .or_else(|| first_sequence(&state.project));
    let live_sequence = selection.as_ref().filter(|_| !inspecting_reference);
    let cuts = live_sequence
      .map(|id| state.project.cuts(id))
      .transpose()?
      .unwrap_or_default();
    // A location preview must differ from the live cut only by its locator.
    // Keep it through unrelated edits, but retire it if the source changed.
    let mut candidate_closed = false;
    if let Some(ReferenceSource::Candidate { id, folder, path }) =
      self.reference.as_ref().map(|r| &r.source)
    {
      if old.get(id).ok().map(|e| &e.object) == state.project.get(id).ok().map(|e| &e.object) {
        self.reference = Some(Self::candidate_reference(
          &state.project,
          id.clone(),
          folder.clone(),
          path.to_owned(),
        )?);
      } else {
        self.reference = None;
        candidate_closed = true;
      }
    }
    self.project = Arc::new(state.project);
    // Metadata cannot reframe a shot, reset its waveform or restart the
    // sound clock. A live proposal only invalidates its own inspection.
    let proposal_changed = self.clip_view != ClipView::Original
      && self.source.as_ref().is_some_and(|id| {
        old.clip(id).ok().and_then(|c| c.suggested_camera.as_ref()) != self.suggestion()
      });
    let has_path = self.suggestion().is_some();
    if !has_path {
      self.clip_view = ClipView::Original;
    }
    if let Some(Reference {
      source: ReferenceSource::ClipFraming { clip },
      project,
    }) = &mut self.reference
    {
      if has_path && Some(&*clip) == self.source.as_ref() {
        *project = self.project.clone();
      } else {
        self.reference = None;
        candidate_closed = true;
      }
    }
    if let Some(Reference {
      source: ReferenceSource::BeforeGrade { owner, pass },
      project,
    }) = &mut self.reference
    {
      let still_here = self.source.as_ref().map_or_else(
        || old_sequence == selection,
        |input| Self::source_uses_grade_owner(&self.project, input, owner),
      );
      if still_here
        && self
          .project
          .get(owner)
          .is_ok_and(|e| e.object.grade(pass).is_some())
      {
        *project = self.project.clone();
      } else {
        self.reference = None;
        candidate_closed = true;
      }
    }
    self.status = state.status;
    self.cuts = cuts;
    self.sequence = selection;
    if !inspecting_reference {
      self.parked = None;
    } else if self.parked.is_none() {
      self.parked = Some(comparison::Bookmark {
        sequence: first_sequence(&self.project),
        anchor: None,
        at: Time::ZERO,
      });
    }
    self.rebuild_tracks()?;
    if self.sequence != old_sequence {
      self.resume_tab();
    } else if shared && self.shared_timeline() {
      if self.at >= self.total() {
        self.restore_anchor(None, self.at);
      }
    } else {
      self.restore_anchor(anchor, self.at);
    }
    self.reconcile_navigation()?;
    let cameras_changed = self.refresh_shot_pair(&old);
    self.retain_transition_side();
    self.map_occurrences();
    if self.source.is_some() && self.current() >= self.duration() {
      self.source_at = self.last_frame();
    }
    self.visibility.reconcile(&self.project);
    let affected = self
      .project
      .affected_by(old.diff(&self.project).into_iter().filter_map(|c| {
        let same = match (
          c.before.as_ref().map(|e| &e.object),
          c.after.as_ref().map(|e| &e.object),
        ) {
          // Only clip identity and span contribute to the edit.
          (Some(Object::Clip(a)), Some(Object::Clip(b))) => {
            a.source == b.source && a.span == b.span
          }
          (a, b) => a == b,
        };
        (!same).then_some(c.id)
      }));
    let old_cut = old_sequence.as_ref().and_then(|id| old.sequence(id).ok());
    let new_cut = self
      .sequence
      .as_ref()
      .and_then(|id| self.project.sequence(id).ok());
    let moved = old_sequence != self.sequence;
    let sound_changed = moved
      || total != self.live_total()
      || old_cut.map(|s| &s.audio) != new_cut.map(|s| &s.audio)
      || new_cut.is_some_and(|s| s.audio.iter().any(|track| affected.contains(&track.source)));
    let visuals_changed = moved
      || old_cut.is_some() != new_cut.is_some()
      || old_cut.zip(new_cut).is_some_and(|(a, b)| {
        screen_changed(a, b, &affected)
          || a.shots != b.shots
          || b.shots.iter().any(|p| affected.contains(&p.shot))
      });
    let source_changed = self.source.as_ref().is_some_and(|id| affected.contains(id));
    if source_changed {
      self.cadence = None;
    }
    let switched = subject != self.subject();
    let remapped = switched || at != self.current() || duration != self.duration();
    let audio = if let Some(id) = &self.source {
      source_changed
        && (old.source_sound(id).ok().flatten().is_some()
          || self.project.source_sound(id).ok().flatten().is_some())
    } else {
      sound_changed
    };
    Ok(Refresh {
      picture: candidate_closed
        || cameras_changed
        || proposal_changed
        || remapped
        || if self.source.is_some() {
          source_changed
        } else {
          visuals_changed
        },
      clock: remapped || audio,
      remapped,
      waveform: sound_changed,
      source_wave: candidate_closed || switched || (self.source.is_some() && audio),
      affected,
    })
  }

  /// The inspected frame is the user's anchor even when the sequence clock
  /// has already entered the next placement. Reopen and live edits agree.
  pub fn anchor(&self) -> Option<(Id, Time)> {
    let cut = self.inspected_cut()?;
    Some((
      cut.placement.clone(),
      self.at.sample_since(cut.span.start).ok()?,
    ))
  }

  pub fn restore_anchor(&mut self, anchor: Option<(Id, Time)>, fallback: Time) {
    self.inspect_outgoing = None;
    if let Some((id, local)) = anchor
      && let Some(cut) = self
        .sequence
        .as_ref()
        .and_then(|s| self.project.placement(s, &id).ok())
    {
      let end = cut.span.end().expect("validated placement");
      self.at = cut
        .span
        .start
        .sample_plus(local)
        .ok()
        .filter(|t| *t < end)
        .unwrap_or_else(|| last_frame_before(end, self.sequence_step()).max(cut.span.start));
      if self
        .overlap()
        .is_some_and(|pair| pair.outgoing.placement == id)
      {
        self.inspect_outgoing = Some(id);
      }
    } else {
      let end = self.total();
      self.at = if fallback < end {
        fallback
      } else {
        last_frame_before(end, self.sequence_step())
      };
    }
  }

  fn sequence_step(&self) -> Time {
    self
      .sequence
      .as_ref()
      .and_then(|id| self.sequence_project().sequence(id).ok())
      .map_or(Time::ZERO, |seq| seq.frame_duration)
  }

  pub fn comparison_choice(&self) -> Option<Uuid> {
    let info = self.info.as_ref()?;
    let base = self.status.base;
    if self.status.dirty {
      return Some(base);
    }
    info.revisions.iter().find(|r| r.id == base)?.parent
  }

  /// A filmed clip and its shot both have a taking camera and a post stack.
  /// A bare scene, a grade table or raw footage has no such pass to compare.
  pub fn can_inspect_color(&self) -> bool {
    !self.reference_only()
      && self.viewpoints() == Viewpoints::Film
      && (self.source.is_some() || self.sequence.is_some())
  }

  /// Check only on requests or graph updates. A layer may be inactive at
  /// the current instant yet still carry this grade later in the same input.
  pub fn source_uses_grade_owner(project: &Project, input: &Id, owner: &Id) -> bool {
    Viewpoints::of(project, input) == Viewpoints::Film
      && (input == owner
        || project
          .dependents(owner)
          .is_ok_and(|ids| ids.contains(input)))
  }

  pub fn grade_comparison(&self) -> Option<(&Id, &Id)> {
    match &self.reference.as_ref()?.source {
      ReferenceSource::BeforeGrade { owner, pass } => Some((owner, pass)),
      _ => None,
    }
  }

  pub fn candidate(&self) -> Option<(&Id, &str)> {
    match &self.reference.as_ref()?.source {
      ReferenceSource::Candidate { id, path, .. } => Some((id, path)),
      _ => None,
    }
  }

  /// Evaluate a possible path only on A. Using the complete graph lets a
  /// person follow a placement link to see the repair in context.
  pub fn preview_match(&mut self, id: Id, folder: Option<Id>, path: String) -> Result<()> {
    ensure!(
      self.source.as_ref() == Some(&id),
      "Inspect this original first"
    );
    self.reference = Some(Self::candidate_reference(&self.project, id, folder, path)?);
    Ok(())
  }

  pub(crate) fn candidate_reference(
    project: &Project,
    id: Id,
    folder: Option<Id>,
    path: String,
  ) -> Result<Reference> {
    let Object::Media(mut media) = project.get(&id)?.object.clone() else {
      bail!("Choose a media file")
    };
    media.path.clone_from(&path);
    media.folder.clone_from(&folder);
    let project = project.edit(&[review_core::Edit::Replace {
      id: id.clone(),
      object: Object::Media(media),
    }])?;
    Ok(Reference {
      source: ReferenceSource::Candidate { id, folder, path },
      project: Arc::new(project),
    })
  }
  pub fn revision_number(&self, at: Uuid) -> Option<usize> {
    Some(
      self
        .info
        .as_ref()?
        .revisions
        .iter()
        .position(|r| r.id == at)?
        + 1,
    )
  }

  pub fn revision_name(&self, at: Uuid) -> String {
    if let Some(h) = &self.info
      && let Some((name, _)) = h.checkpoints.iter().find(|(_, id)| **id == at)
    {
      return name.to_string();
    }
    self.revision_number(at).map_or_else(
      || at.to_string()[..8].to_owned(),
      |n| format!("Revision {n}"),
    )
  }
  pub fn selected_part(&self) -> Option<&(Id, Id)> {
    self
      .expanded_layer
      .as_ref()
      .filter(|(scene, _)| self.inspected_scene() == Some(scene))
  }

  /// Describe the input of the shot being inspected. The incoming placement
  /// can already own the timeline while the outgoing shot is selected.
  pub fn timeline_timing(&self) -> Option<review_core::InputTiming> {
    let cut = self.timeline_cut()?;
    let at = self.at.sample_since(cut.span.start).ok()?;
    self
      .sequence_project()
      .input_timing(&cut.shot, None, at)
      .ok()
      .flatten()
  }

  pub fn inspected_timing(&self) -> Option<review_core::InputTiming> {
    let Some(id) = &self.source else {
      return self.timeline_timing();
    };
    let film = self.project.filmed_input(id)?;
    let at = film.shot_at(self.source_at).ok()?;
    self.project.input_timing(film.id, None, at).ok().flatten()
  }

  pub fn inspected_scene(&self) -> Option<&Id> {
    let subject = if let Some(id) = &self.source {
      id
    } else {
      &self.inspected_cut()?.shot
    };
    self.input_scene(subject)
  }

  pub fn input_scene<'a>(&'a self, id: &'a Id) -> Option<&'a Id> {
    let subject = self.project.filmed_input(id).map_or(id, |film| film.id);
    match &self.project.get(subject).ok()?.object {
      Object::Scene2D(_) | Object::Scene3D(_) => Some(subject),
      Object::Shot(s) if self.project.get(&s.source).ok()?.object.stage().is_some() => {
        Some(&s.source)
      }
      _ => None,
    }
  }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerMode {
  Hidden,
  Shown,
  Solo,
  ClearSolo,
}

fn first_sequence(p: &Project) -> Option<Id> {
  p.entries()
    .find(|(_, e)| matches!(&e.object, Object::Sequence(_)))
    .map(|(k, _)| k.clone())
}

pub fn is_picture(p: &Project, id: &Id) -> bool {
  match p.get(id).map(|e| &e.object) {
    Ok(Object::Media(m)) => !matches!(m.media, MediaKind::Audio { .. }),
    Ok(Object::Clip(c)) => is_picture(p, &c.source),
    Ok(
      Object::Scene2D(_)
      | Object::Scene3D(_)
      | Object::Geometry(_)
      | Object::Shot(_)
      | Object::Title(_),
    ) => true,
    _ => false,
  }
}

pub fn is_audio(p: &Project, id: &Id) -> bool {
  !is_picture(p, id) && p.source_sound(id).ok().flatten().is_some()
}

/// Changes that can reach every frame, regardless of active placement.
pub(super) fn screen_changed(
  a: &review_core::Sequence,
  b: &review_core::Sequence,
  affected: &BTreeSet<Id>,
) -> bool {
  a.size != b.size
    || a.frame_duration != b.frame_duration
    || a.post != b.post
    || b.post.iter().filter_map(Effect::grade).any(|(_, g)| {
      g.active_table()
        .is_some_and(|l| affected.contains(&l.source))
    })
    || b.post.iter().filter_map(Effect::overlay).any(|l| {
      affected.contains(&l.source)
        || matches!(&l.motion,Some(review_core::Motion::Asset{id}) if affected.contains(id))
    })
}

pub struct Refresh {
  pub affected: BTreeSet<Id>,
  pub picture: bool,
  pub clock: bool,
  pub remapped: bool,
  pub waveform: bool,
  pub source_wave: bool,
}

pub enum Arrival {
  Locations(Result<review_agent::Folders>),
  Working(Result<Snapshot>),
  History(Option<HistoryInfo>),
}
pub struct Watcher {
  pub arrivals: mpsc::Receiver<Arrival>,
  _stop: mpsc::Sender<()>,
}
pub fn watch(
  work: WorkingCopy,
  history: Option<History>,
  mut token: Uuid,
  store: review_agent::FolderStore,
  mut locations: Uuid,
) -> Result<Watcher> {
  let (stop, quit) = mpsc::channel();
  let (tx, rx) = mpsc::sync_channel(1);
  thread::Builder::new()
    .name("working file changes".into())
    .spawn(move || {
      let mut previous_error = false;
      let mut last_info = None;
      let mut last_check = std::time::Instant::now();
      let mut folder_check = last_check;
      let mut folder_failed = false;
      let mut stale = history.is_some();
      let mut stamp = None;
      let mut last_read = last_check;
      while let Err(mpsc::RecvTimeoutError::Timeout) = quit.recv_timeout(Duration::from_millis(120))
      {
        let status = work.status();
        if previous_error || !status.as_ref().is_ok_and(|s| s.token == token) {
          let update = status.and_then(|_| work.state());
          if let Ok(state) = &update {
            token = state.status.token;
            stale = true;
          }
          let failed = update.is_err();
          if (!failed || !previous_error)
            && tx
              .send(Arrival::Working(update.map_err(Into::into)))
              .is_err()
          {
            break;
          }
          previous_error = failed;
        }
        if folder_check.elapsed() >= Duration::from_millis(480) {
          folder_check = std::time::Instant::now();
          let update = store.load();
          let changed = match &update {
            Ok(new) => new.generation != locations || folder_failed,
            Err(_) => !folder_failed,
          };
          if changed {
            folder_failed = update.is_err();
            if let Ok(new) = &update {
              locations = new.generation;
            }
            if tx.send(Arrival::Locations(update)).is_err() {
              break;
            }
          }
        }
        // Checkpoints and publications from other copies can change the
        // history without touching our working token. Keep them independent.
        if let Some(h) = &history
          && (stale || last_check.elapsed() >= Duration::from_millis(600))
        {
          last_check = std::time::Instant::now();
          let modified = h.modified().ok();
          if !stale && modified == stamp && last_read.elapsed() < Duration::from_secs(15) {
            continue;
          }
          last_read = last_check;
          stale = false;
          let info = h.info().ok();
          stamp = if info.is_some() { modified } else { None };
          if last_info.as_ref() != Some(&info) {
            last_info = Some(info.clone());
            if tx.send(Arrival::History(info)).is_err() {
              break;
            }
          }
        }
      }
    })?;
  Ok(Watcher {
    arrivals: rx,
    _stop: stop,
  })
}
