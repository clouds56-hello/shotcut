//! Resolve both monitors from one clock. The worker uses the same lookup for
//! prefetched frames as the UI uses for the playhead, gaps and shot badges.
use super::*;

/// The three live camera comparisons share the working edit. History,
/// linked folders and snapshots do not participate in an input return.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CameraPair {
  Clip,
  Suggestion,
  Original,
}

/// A return link holds only the kind of comparison and its view options.
/// Recheck the owning clip, shot or sequence in the current project.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CameraReturn {
  owner: Id,
  pair: CameraPair,
  guides: bool,
}

impl CameraReturn {
  pub fn capture(m: &Model) -> Option<Self> {
    let pair = m.camera_pair()?;
    let owner = m.source.as_ref().or(m.sequence.as_ref())?.clone();
    Some(Self {
      owner,
      pair,
      guides: m.visible_guides(),
    })
  }

  /// A comparison that survives entering the child is still under the
  /// reviewer's control. Closing it there must also close it on return.
  pub fn suspended(&self, m: &Model) -> bool {
    self.pair == CameraPair::Clip || m.shot_pair_expired()
  }

  pub fn restore(&self, m: &Model) -> Option<ReferenceSource> {
    if m.reference.is_some()
      || m.source.as_ref().or(m.sequence.as_ref()) != Some(&self.owner)
      || m.view_mode() != Mode::Camera
    {
      return None;
    }
    let guides = self.guides;
    match self.pair {
      CameraPair::Original if m.can_compare_shot_original() => {
        Some(ReferenceSource::ShotOriginal { guides })
      }
      CameraPair::Suggestion if m.can_compare_shot_cameras() => {
        Some(ReferenceSource::ShotCameras { guides })
      }
      CameraPair::Clip if m.suggestion().is_some() && m.clip_view != ClipView::Original => {
        Some(ReferenceSource::ClipFraming {
          clip: self.owner.clone(),
        })
      }
      _ => None,
    }
  }
}

impl Model {
  pub fn camera_pair(&self) -> Option<CameraPair> {
    match &self.reference.as_ref()?.source {
      ReferenceSource::ShotOriginal { .. } => Some(CameraPair::Original),
      ReferenceSource::ShotCameras { .. } => Some(CameraPair::Suggestion),
      ReferenceSource::ClipFraming { .. } => Some(CameraPair::Clip),
      _ => None,
    }
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Alignment {
  #[default]
  Placement,
  Timeline,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Gap {
  NoSource,
  NoOriginal,
  NoSequence,
  NoPlacement,
  ShortPlacement,
  End,
}

/// One step back from a replaced input. The destination is either a
/// filmed source or a specific use in a sequence, never a name match.
#[derive(Serialize)]
pub(crate) struct ShotReturn<'a> {
  pub id: &'a Id,
  pub at: Time,
  pub placement: Option<&'a Id>,
  pub shot: &'a Id,
  pub a_source: &'a Id,
  pub b_source: &'a Id,
  pub a_shot_at: Time,
  pub b_shot_at: Time,
}

impl Gap {
  /// An absent object and a shorter input are valid differences between
  /// revisions. File errors on an existing sample still go to the reader.
  pub(crate) fn source(project: &Project, id: &Id, at: Time) -> Option<Self> {
    if project.get(id).is_err() {
      return Some(Self::NoSource);
    }
    let end = project.duration(id).ok().flatten()?;
    (at >= end).then_some(Self::End)
  }
}

pub struct Position<'a> {
  pub cut: &'a Cut,
  pub at: Time,
  pub local: Time,
}

impl Alignment {
  /// Camera shows the completed frame, including both sides of a transition.
  /// Inspecting the outgoing shot controls which placement we align to.
  /// Spatial views also inspect that shot in isolation.
  pub fn locate<'a>(
    self,
    project: &'a Project,
    live: &Project,
    id: &Id,
    at: Time,
    outgoing: Option<&Id>,
  ) -> Result<Position<'a>, Gap> {
    let selected = match self {
      Self::Placement => live,
      Self::Timeline => project,
    };
    if project.sequence(id).is_err() {
      return Err(Gap::NoSequence);
    }
    let current = selected.cut_at(id, at).map_err(|_| Gap::End)?;
    let focus = if let Some((join, _)) = current.transition_at(at)
      && outgoing == Some(&join.from)
    {
      selected
        .placement(id, &join.from)
        .map_err(|_| Gap::NoPlacement)?
    } else {
      current
    };
    let local = at.sample_since(focus.span.start).map_err(|_| Gap::End)?;
    let cut = project
      .placement(id, &focus.placement)
      .map_err(|_| Gap::NoPlacement)?;
    if local >= cut.span.duration {
      return Err(Gap::ShortPlacement);
    }
    let at = cut.span.start.sample_plus(local).map_err(|_| Gap::End)?;
    Ok(Position { cut, at, local })
  }
}

fn length(cuts: &[Cut]) -> Time {
  cuts
    .last()
    .and_then(|c| c.span.end().ok())
    .unwrap_or_default()
}

/// A reference-only film temporarily takes the monitor, without replacing
/// the working sequence bookmark used for reopening the workspace.
pub struct Bookmark {
  pub sequence: Option<Id>,
  pub anchor: Option<(Id, Time)>,
  pub at: Time,
}

impl Model {
  pub fn bookmark(&self) -> Bookmark {
    if let Some(earlier) = &self.parked {
      Bookmark {
        sequence: earlier.sequence.clone(),
        anchor: earlier.anchor.clone(),
        at: earlier.at,
      }
    } else {
      Bookmark {
        sequence: self.sequence.clone(),
        anchor: self.anchor(),
        at: self.at,
      }
    }
  }
  pub fn preview_pair(&self) -> bool {
    self
      .reference
      .as_ref()
      .is_some_and(|pair| pair.source.is_preview())
  }

  /// The filmed composite is identical when inspecting either side,
  /// except for a pane aligned to a particular placement or recording.
  pub fn inspection_changes_picture(&self) -> bool {
    self.view_mode() != Mode::Camera
      || self.camera_point()
      || self.shot_original_pair()
      || (self.alignment == Alignment::Placement
        && self
          .reference
          .as_ref()
          .is_some_and(|r| !r.source.is_preview()))
  }

  pub fn panorama_pair(&self) -> bool {
    matches!(
      self.reference.as_ref().map(|r| &r.source),
      Some(ReferenceSource::PanoramaPreview {})
    )
  }

  /// The reference shows the authored frame from the current edit.
  /// Dropping the inspection leaves no separate angle to compare.
  pub(super) fn refresh_panorama_pair(&mut self) -> bool {
    let Some(Reference {
      source: ReferenceSource::PanoramaPreview {},
      project,
    }) = &mut self.reference
    else {
      return false;
    };
    if self.look.is_none() {
      self.reference = None;
      return true;
    }
    *project = self.project.clone();
    false
  }

  pub fn shot_camera_pair(&self) -> bool {
    self.camera_pair() == Some(CameraPair::Suggestion)
  }

  pub fn shot_original_pair(&self) -> bool {
    self.camera_pair() == Some(CameraPair::Original)
  }

  pub fn can_compare_shot_original(&self) -> bool {
    self.view_mode() == Mode::Camera
      && !self.reference_only()
      && match &self.source {
        Some(id) => self.project.shot_original(id).is_some(),
        None => self.camera_track.originals > 0,
      }
  }

  pub fn shot_pair_expired(&self) -> bool {
    (self.shot_camera_pair() && !self.can_compare_shot_cameras())
      || (self.shot_original_pair() && !self.can_compare_shot_original())
  }

  /// Framing guides are opt-in for each pair. Spatial inspection has
  /// its own preference, which must survive a camera comparison.
  pub fn visible_guides(&self) -> bool {
    if self.camera_point() {
      return self.motion_point.as_ref().is_some_and(|p| p.camera);
    }
    match self.reference.as_ref().map(|r| &r.source) {
      Some(ReferenceSource::ShotCameras { guides } | ReferenceSource::ShotOriginal { guides }) => {
        *guides
      }
      _ => self.guides,
    }
  }
  pub fn set_guides(&mut self, visible: bool) {
    if self.camera_point()
      && let Some(point) = self.motion_point.as_mut()
    {
      point.camera = visible;
      return;
    }
    match self.reference.as_mut().map(|r| &mut r.source) {
      Some(ReferenceSource::ShotCameras { guides } | ReferenceSource::ShotOriginal { guides }) => {
        *guides = visible
      }
      _ => self.guides = visible,
    }
  }
  pub fn suggested_shots(&self) -> usize {
    if let Some(id) = &self.source {
      usize::from(self.project.shot_has_suggestion(id))
    } else {
      self.camera_track.suggested
    }
  }

  pub fn can_compare_shot_cameras(&self) -> bool {
    self.view_mode() == Mode::Camera && self.suggested_shots() > 0 && !self.reference_only()
  }

  /// Keep proposals live only in their own lens comparison. They must
  /// never invalidate the authored film, its sound or its thumbnails.
  pub(super) fn refresh_shot_pair(&mut self, old: &Project) -> bool {
    let original = self.shot_original_pair();
    if !original && !self.shot_camera_pair() {
      return false;
    }
    if self.shot_pair_expired() {
      self.reference = None;
      return true;
    }
    if let Some(pair) = &mut self.reference {
      pair.project = self.project.clone();
    }
    if original {
      // A follows the edited picture, including a change to its input.
      // The ordinary dependency check already invalidates that picture.
      return false;
    }
    fn path<'a>(p: &'a Project, id: &Id) -> Option<&'a review_core::CameraSuggestion> {
      let shot = p.shot(id).ok()?;
      p.clip(&shot.source).ok()?.suggested_camera.as_ref()
    }
    let changed = |id: &Id| path(&self.project, id) != path(old, id);
    if let Some(id) = &self.source {
      changed(id)
    } else {
      self.cuts.iter().any(|c| changed(&c.shot))
    }
  }

  pub fn reference_only(&self) -> bool {
    self.parked.is_some()
  }
  pub fn sequence_project(&self) -> &Arc<Project> {
    if self.reference_only()
      && let Some(a) = &self.reference
    {
      return &a.project;
    }
    &self.project
  }
  /// B owns the lower picture lanes while both sequences exist. When a
  /// removed film is playing, A supplies its own trims and overlays too.
  pub fn picture_cuts(&self) -> &[Cut] {
    if self.reference_only() {
      self.reference_cuts().unwrap_or_default()
    } else {
      &self.cuts
    }
  }
  pub(super) fn rebuild_tracks(&mut self) -> Result<()> {
    let project = self.sequence_project();
    let cuts = self.picture_cuts();
    let overlays = crate::timeline::overlay_rows(project, self.sequence.as_ref(), cuts)?;
    let cameras = crate::timeline::CameraTrack::build(project, cuts)?;
    self.speed_track = crate::timeline::SpeedTrack::build(project, cuts);
    self.camera_track = cameras;
    self.overlay_rows = overlays;
    self.update_scene_lanes();
    Ok(())
  }
  pub fn visit_reference(&mut self, id: Id, at: Time) -> Result<()> {
    self.position_reference(id, at)?;
    if self.reference_only() {
      self.select_source(None)?;
    }
    Ok(())
  }

  /// A visit enters the film. Restoring its tab underneath an open
  /// source must keep that source, its clock and its parent links.
  pub(crate) fn position_reference(&mut self, id: Id, at: Time) -> Result<()> {
    let a = self
      .reference
      .as_ref()
      .context("No reference film is open")?;
    ensure!(
      self.candidate().is_none(),
      "Finish checking the media path first"
    );
    a.project.cut_at(&id, at)?;
    if self.project.sequence(&id).is_ok() {
      self.select_sequence(id)?;
    } else {
      if self.parked.is_none() {
        self.park_tab();
        self.parked = Some(self.bookmark());
      }
      self.sequence = Some(id);
      self.cuts.clear();
      self.rebuild_tracks()?;
    }
    self.alignment = Alignment::Timeline;
    self.inspect_outgoing = None;
    // cut_at already checked this instant on the reference clock.
    self.at = at;
    self.reconcile_shot_loop();
    Ok(())
  }
  pub fn reference_cuts(&self) -> Option<&[Cut]> {
    self
      .reference
      .as_ref()?
      .project
      .cut_list(self.sequence.as_ref()?)
      .ok()
  }
  pub fn live_total(&self) -> Time {
    length(&self.cuts)
  }
  pub fn reference_total(&self) -> Option<Time> {
    self.reference_cuts().map(length)
  }
  /// Two independently edited cuts can share a sequence ID without
  /// sharing any placements. Choose once on entry, never during playback
  /// or an agent refresh. An explicit choice wins for the open comparison.
  pub fn choose_alignment(&mut self) {
    if self.alignment_pinned || self.reference_only() {
      return;
    }
    let Some(reference) = &self.reference else {
      return;
    };
    if !matches!(
      reference.source,
      ReferenceSource::Base { .. }
        | ReferenceSource::Revision { .. }
        | ReferenceSource::Working { .. }
    ) {
      return;
    }
    let Some(earlier) = self.reference_cuts() else {
      return;
    };
    if earlier.is_empty() || self.cuts.is_empty() {
      return;
    }
    let ids: BTreeSet<_> = earlier.iter().map(|c| &c.placement).collect();
    self.alignment = if self.cuts.iter().any(|c| ids.contains(&c.placement)) {
      Alignment::Placement
    } else {
      Alignment::Timeline
    };
  }

  pub fn shared_timeline(&self) -> bool {
    self.alignment == Alignment::Timeline && self.reference_cuts().is_some()
  }
  pub fn time_compare(&self) -> bool {
    self.source.is_none() && self.shared_timeline()
  }
  pub fn total(&self) -> Time {
    let b = self.live_total();
    if self.alignment == Alignment::Timeline {
      b.max(self.reference_total().unwrap_or_default())
    } else {
      b
    }
  }
  pub fn position(&self, reference: bool) -> Option<Result<Position<'_>, Gap>> {
    self.position_at(reference, self.frame_slot(self.at))
  }
  pub(crate) fn position_at(
    &self,
    reference: bool,
    slot: FrameSlot<'_>,
  ) -> Option<Result<Position<'_>, Gap>> {
    self.resolve_position(reference, slot, false)
  }

  /// Resolve the chosen shot even if Camera combines both sides of
  /// a join. Its placement clock can differ from the incoming one.
  pub(crate) fn path_position(&self, reference: bool, slot: FrameSlot<'_>) -> Option<Position<'_>> {
    self.resolve_position(reference, slot, true)?.ok()
  }

  fn resolve_position(
    &self,
    reference: bool,
    FrameSlot { at, outgoing }: FrameSlot<'_>,
    inspect: bool,
  ) -> Option<Result<Position<'_>, Gap>> {
    if self.source.is_some() {
      return None;
    }
    let id = self.sequence.as_ref()?;
    let (project, alignment) = if reference {
      (&self.reference.as_ref()?.project, self.alignment)
    } else {
      (&self.project, Alignment::Timeline)
    };
    let outgoing = outgoing
      .filter(|_| inspect || self.mode != Mode::Camera || alignment == Alignment::Placement);
    let original = reference && self.shot_original_pair();
    let outgoing = if original {
      // Position describes the requested sample, including the first
      // instant of a join where only the outgoing shot contributes.
      project
        .cut_at(id, at)
        .ok()
        .and_then(|cut| cut.transition_at(at))
        .filter(|(join, weight)| *weight <= 0. || (*weight < 1. && Some(&join.from) == outgoing))
        .map(|(join, _)| &join.from)
    } else {
      outgoing
    };
    Some(
      alignment
        .locate(project, &self.project, id, at, outgoing)
        .and_then(|position| {
          if original && project.shot_original(&position.cut.shot).is_none() {
            Err(Gap::NoOriginal)
          } else {
            Ok(position)
          }
        }),
    )
  }
  /// Source inspections have their own clock. The sequence stays parked
  /// behind the source and cannot supply the monitor time or duration.
  pub fn monitor_time(&self, reference: bool) -> Option<Time> {
    self.pane_at(reference, self.frame_slot(self.current()))
  }
  pub(crate) fn pane_at(&self, reference: bool, slot: FrameSlot<'_>) -> Option<Time> {
    let at = slot.at;
    if let Some(id) = &self.source {
      let project = if reference {
        &self.reference.as_ref()?.project
      } else {
        &self.project
      };
      let end = project.duration(id).ok()?;
      return end.is_none_or(|d| at < d).then_some(at);
    }
    self.position_at(reference, slot)?.ok().map(|p| p.at)
  }
  pub fn monitor_duration(&self, reference: bool) -> Option<Time> {
    if let Some(id) = &self.source {
      let project = if reference {
        &self.reference.as_ref()?.project
      } else {
        &self.project
      };
      return project.duration(id).ok().flatten();
    }
    if reference {
      self.reference_total()
    } else {
      Some(self.live_total())
    }
  }
  /// A shot or trim present on only one side may still have a direct
  /// input that can be inspected at the same instant on both sides.
  pub fn shared_input(&self, shown: Time) -> Option<(&Id, Time)> {
    let id = self.source.as_ref()?;
    let earlier = &self.reference.as_ref()?.project;
    let (input, mut at) = match &self.project.get(id).ok()?.object {
      Object::Shot(s) => (&s.source, s.timing(shown).ok()?.input),
      Object::Clip(c) => (&c.source, c.span.start.sample_plus(shown).ok()?),
      _ => return None,
    };
    if self.project.duration(input).ok()?.is_none() {
      at = Time::ZERO;
    }
    if Gap::source(earlier, input, at).is_some()
      || Gap::source(&self.project, input, at).is_some()
      || !(is_picture(&self.project, input) && is_picture(earlier, input)
        || is_audio(&self.project, input) && is_audio(earlier, input))
    {
      return None;
    }
    Some((input, at))
  }

  /// The source clock runs independently. Follow the actual stored
  /// parent time rather than trying to invert a trim, hold or speed curve.
  pub(crate) fn shared_shot_return(&self) -> Option<ShotReturn<'_>> {
    if self.reference_only() || self.preview_pair() {
      return None;
    }
    let earlier = &self.reference.as_ref()?.project;
    let source = self.source.as_ref()?;
    let (id, Some(at)) = self.back_target()? else {
      return None;
    };
    let (placement, shot, a_shot_at, b_shot_at) = if self.parent_id().is_some() {
      let a = earlier.filmed_input(id)?;
      let b = self.project.filmed_input(id)?;
      if a.id != b.id {
        return None;
      }
      (None, b.id, a.shot_at(at).ok()?, b.shot_at(at).ok()?)
    } else {
      let b = self.inspected_cut()?;
      let a = self
        .alignment
        .locate(earlier, &self.project, id, at, Some(&b.placement))
        .ok()?;
      if a.cut.placement != b.placement || a.cut.shot != b.shot {
        return None;
      }
      if self.mode == Mode::Camera {
        // On the first frame of an overlap, the incoming placement
        // can be selected before it has contributed an image.
        let contributes = |project: &Project, t| {
          let Ok(current) = project.cut_at(id, t) else {
            return false;
          };
          match current.transition_at(t) {
            Some((join, weight)) if join.from == b.placement => weight < 1.,
            Some((_, weight)) => current.placement == b.placement && weight > 0.,
            None => current.placement == b.placement,
          }
        };
        if !contributes(&self.project, at) || !contributes(earlier, a.at) {
          return None;
        }
      }
      (
        Some(&b.placement),
        &b.shot,
        a.local,
        at.sample_since(b.span.start).ok()?,
      )
    };
    let current = &self.project.shot(shot).ok()?.source;
    let previous = &earlier.shot(shot).ok()?.source;
    if source != current || current == previous {
      return None;
    }
    Some(ShotReturn {
      id,
      at,
      placement,
      shot,
      a_source: previous,
      b_source: current,
      a_shot_at,
      b_shot_at,
    })
  }

  pub fn gap(&self, reference: bool) -> Option<Gap> {
    self.gap_at(reference, self.frame_slot(self.current()))
  }
  pub(crate) fn gap_at(&self, reference: bool, slot: FrameSlot<'_>) -> Option<Gap> {
    let pair = self.reference.as_ref()?;
    if let Some(id) = &self.source {
      let project = if reference {
        &pair.project
      } else {
        &self.project
      };
      return Gap::source(project, id, slot.at);
    }
    self.position_at(reference, slot)?.err()
  }
  pub fn constrain_comparison(&mut self) -> Result<bool> {
    let mut restored = false;
    if self.reference_cuts().is_none()
      && let Some(earlier) = self.parked.take()
    {
      self.sequence = earlier
        .sequence
        .clone()
        .filter(|id| self.project.sequence(id).is_ok())
        .or_else(|| first_sequence(&self.project));
      self.cuts = self
        .sequence
        .as_ref()
        .and_then(|id| self.project.cuts(id).ok())
        .unwrap_or_default();
      if !self.resume_tab() && self.sequence == earlier.sequence {
        self.restore_anchor(earlier.anchor, earlier.at);
      }
      restored = true;
    }
    self.rebuild_tracks()?;
    if self.reference.is_none() || self.candidate().is_some() {
      self.alignment = Alignment::Placement;
      self.alignment_pinned = false;
    }
    if self.at >= self.total() {
      self.restore_anchor(None, self.at);
    }
    self.reconcile_shot_loop();
    Ok(restored)
  }
}
