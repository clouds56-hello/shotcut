//! Read framing from the exact resolved pictures sent to the renderer.
//! Only the reference pane switches to a proposal or the original. The shot graph,
//! input samples, grade stack and both transition clocks stay untouched.
use super::*;

/// The taking camera travels with the surface it produced. Zoom,
/// projection and depth of field can change independently over time.
#[derive(serde::Serialize)]
pub(crate) struct DisplayedCamera {
  pub placement: Option<Id>,
  pub shot: Id,
  pub at: Time,
  pub camera: review_core::Camera,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub panorama_angles: Option<review_core::PanoramaAngles>,
  #[serde(skip)]
  panorama_surface: Option<(review_core::PanoramaMapping, [f32; 2])>,
  #[serde(skip)]
  targets: Option<Box<PanoramaTargets>>,
}

impl DisplayedCamera {
  fn capture(
    picture: &Picture,
    placement: Option<&Id>,
    rendered: &review_render::Rendered,
  ) -> Self {
    let gate = rendered.panorama_gate(picture);
    Self {
      placement: placement.cloned(),
      shot: picture.shot.clone(),
      at: picture.at,
      camera: picture.camera,
      panorama_angles: gate.map(|g| g.angles()),
      panorama_surface: gate.map(|g| (g.mapping(), g.half_extent)),
      targets: PanoramaTargets::capture(picture, gate).map(Box::new),
    }
  }
}

/// A displayed surface carries zero, one or two taking cameras.
pub(super) struct Lenses(Box<[DisplayedCamera]>);

impl Lenses {
  pub(super) fn frame(frame: &review_core::Frame, rendered: &review_render::Rendered) -> Self {
    Self(
      frame
        .pictures()
        .map(|(id, p)| DisplayedCamera::capture(p, Some(id), rendered))
        .collect(),
    )
  }

  pub(super) fn picture(
    p: &Project,
    req: &Request,
    picture: &Picture,
    placement: Option<&Id>,
    reference: bool,
    rendered: &review_render::Rendered,
  ) -> Self {
    let one = |picture: &Picture, placement: Option<&Id>| {
      Self(Box::new([DisplayedCamera::capture(
        picture, placement, rendered,
      )]))
    };
    if p.shot(&picture.shot).is_ok()
      || matches!(picture.content, review_core::Content::Panorama { .. })
    {
      return one(picture, placement);
    }
    if let Subject::Source(id) = &req.subject
      && id == &picture.shot
      && req.source_view(p, id, reference) == model::ClipView::Framed
    {
      return one(picture, None);
    }
    // A filmed clip wraps the selected shot in a neutral picture.
    if let review_core::Content::Filmed { picture, .. } = &picture.content {
      return one(picture, placement);
    }
    Self(Box::default())
  }
}

impl Preview {
  pub(crate) fn shown_optics(&self, reference: bool) -> &[DisplayedCamera] {
    self.details(reference).map_or(&[], |d| &d.lenses.0)
  }

  /// Use the displayed camera, even when a seek or edit is still pending.
  pub(crate) fn panorama_lens(&self, m: &Model) -> Option<&DisplayedCamera> {
    if m.view_mode() != Mode::Camera || m.reference_only() {
      return None;
    }
    let placement = self.inspected_cut(m).map(|c| &c.placement);
    let visible = self.shown_optics(false);
    let lens = visible
      .iter()
      .find(|l| l.placement.as_ref() == placement)
      .or_else(|| visible.first().filter(|_| visible.len() == 1))?;
    lens.camera.panorama()?;
    Some(lens)
  }

  pub(crate) fn shown_targets(&self, m: &Model) -> Option<&PanoramaTargets> {
    self.panorama_lens(m)?.targets.as_deref()
  }

  pub(crate) fn panorama_surface(
    &self,
    m: &Model,
  ) -> Option<(review_core::PanoramaMapping, [f32; 2])> {
    self.panorama_lens(m)?.panorama_surface
  }

  /// A gesture may already be queued while the prior angle is still
  /// visible. Label only an override that contributed to this surface.
  pub(crate) fn shown_inspection(&self, m: &Model) -> Option<&DisplayedCamera> {
    let lens = self.panorama_lens(m)?;
    let look = self.latest.as_ref()?.look.as_ref()?;
    look
      .covers(lens.placement.as_ref(), &lens.shot)
      .then_some(lens)
  }

  pub(crate) fn shown_panorama_framing(&self, m: &Model) -> Option<super::follow::FramingPair> {
    if !m.panorama_pair() {
      return None;
    }
    let b = self.shown_inspection(m)?;
    let a = self.shown_optics(true).iter().find(|a| {
      a.placement == b.placement
        && a.shot == b.shot
        && a.at == b.at
        && a.camera.panorama().is_some()
    })?;
    b.targets.as_deref()?.compare(a.targets.as_deref())
  }

  pub(crate) fn can_compare_panorama(&self, m: &Model) -> bool {
    m.reference.is_none()
      && self.shown_inspection(m).is_some_and(|lens| {
        m.look
          .as_ref()
          .is_some_and(|look| look.covers(lens.placement.as_ref(), &lens.shot))
      })
  }

  pub(crate) fn shown_panorama(&self, m: &Model) -> Option<model::Look> {
    let lens = self.panorama_lens(m)?;
    Some(model::Look {
      shot: lens.shot.clone(),
      placement: lens.placement.clone(),
      through: None,
      camera: lens.camera,
      held_auto_zoom: None,
    })
  }

  pub(crate) fn requested_panorama(&self, m: &Model) -> Option<model::Look> {
    let mut shown = self.shown_panorama(m)?;
    if let Some(view) = &m.look
      && view.covers(shown.placement.as_ref(), &shown.shot)
    {
      // Keep a requested zoom while the next surface is in flight. A
      // moving target's orientation belongs to the displayed frame.
      let mut camera = view.camera;
      if camera.panorama().is_some_and(|p| p.follow.is_some()) {
        camera.yaw = shown.camera.yaw;
        camera.pitch = shown.camera.pitch;
      }
      // An automatic request holds a policy. Dragging or scrolling must
      // start from the fitted focal length on screen, including in a gap.
      if camera.panorama().is_some_and(|p| p.auto_zoom.is_some()) {
        camera.zoom = shown.camera.zoom;
      }
      shown.camera = camera;
      shown.held_auto_zoom = view.held_auto_zoom;
    } else {
      // The grabbed surface keeps the saved lens. A new inspection
      // starts with the preview rule, even on an older linear shot.
      shown.camera = shown
        .camera
        .with_correction(review_core::PanoramaProfile::preview().correction);
    }
    Some(shown)
  }

  pub(crate) fn shown_zoom(&self, reference: bool) -> Vec<f64> {
    self
      .shown_optics(reference)
      .iter()
      .map(|v| v.camera.zoom)
      .collect()
  }
}

/// Preserve the clocks and lens that produced the displayed pair, even
/// when the playhead has already moved to another side of a transition.
#[derive(serde::Serialize)]
pub(crate) struct OriginalSample {
  pub placement: Option<Id>,
  pub shot: Id,
  pub at: Time,
  pub source: Id,
  pub source_at: Option<Time>,
  pub clip: Option<Id>,
  pub clip_at: Option<Time>,
  pub size: Size,
  pub gate: Size,
  pub camera: review_core::Camera,
  pub outline: Option<review_core::SourceGate>,
}

impl ViewSample {
  fn selected_picture(&self, outgoing: Option<&Id>) -> Option<(Option<&Id>, &Picture)> {
    match self {
      Self::Sequence(frame, _) => {
        // A zero-weight side is absent. Use the incoming picture unless
        // the reviewer is inspecting a contributing outgoing placement.
        let (placement, picture) = frame
          .pictures()
          .max_by_key(|(id, _)| Some(*id) == outgoing)?;
        Some((Some(placement), picture))
      }
      Self::Picture(picture, placement) => Some((placement.as_ref().map(|p| &p.id), picture)),
    }
  }
}

impl<'a> Pane<'a> {
  /// Use B's exact resolved media sample. Neither the proposal nor a
  /// second evaluation of retiming can change the source clock on A.
  pub(super) fn original(&self, outgoing: Option<&Id>) -> Option<(Self, Box<OriginalSample>)> {
    let (placement, picture) = self.sample.as_ref().ok()?.selected_picture(outgoing)?;
    let size = picture.content.size();
    let (review_core::Content::Media { input, .. } | review_core::Content::Panorama { input, .. }) =
      &picture.content
    else {
      return None;
    };
    let p = self.project;
    if p.shot_original(&picture.shot) != Some(&input.media) {
      return None;
    }
    let source_at = p.duration(&input.media).ok().flatten().map(|_| input.at);
    let clip_at = input
      .clip
      .as_ref()
      .and_then(|id| input.at.sample_since(p.clip(id).ok()?.span.start).ok());
    let mapping = Box::new(OriginalSample {
      placement: placement.cloned(),
      shot: picture.shot.clone(),
      at: picture.at,
      source: input.media.clone(),
      source_at,
      clip: input.clip.clone(),
      clip_at,
      size,
      gate: picture.size,
      camera: picture.camera,
      outline: picture.camera.source_gate(size, picture.size),
    });
    let sample = p
      .source_picture(&input.media, source_at.unwrap_or_default())
      .map(|source| ViewSample::Picture(Box::new(source), None))
      .map_err(Into::into);
    Some((
      Self {
        project: p,
        reference: true,
        sample,
      },
      mapping,
    ))
  }
}

impl Preview {
  pub(crate) fn shown_original(&self) -> Option<&OriginalSample> {
    let frame = self.latest.as_ref()?;
    frame.reference.as_ref()?.as_ref().ok()?;
    frame.original.as_deref()
  }
}

#[derive(serde::Serialize)]
pub(crate) struct CameraSample {
  pub placement: Option<Id>,
  pub shot: Id,
  pub at: Time,
  pub framing: Option<review_core::ShotFraming>,
}

impl CameraSample {
  fn preview(project: &Project, placement: Option<Id>, picture: &mut Picture) -> Result<Self> {
    let framing = project.shot_framing_at(&picture.shot, picture.at)?;
    if let Some(pair) = &framing {
      picture.camera = pair.suggested.camera;
      picture.target = None;
    }
    Ok(Self {
      placement,
      shot: picture.shot.clone(),
      at: picture.at,
      framing,
    })
  }
}

impl ViewSample {
  fn preview_cameras(&mut self, project: &Project) -> Result<Box<[CameraSample]>> {
    match self {
      Self::Sequence(frame, _) => frame
        .pictures_mut()
        .map(|(id, picture)| CameraSample::preview(project, Some(id.clone()), picture))
        .collect(),
      Self::Picture(picture, placement) => Ok(Box::new([CameraSample::preview(
        project,
        placement.as_ref().map(|p| p.id.clone()),
        picture,
      )?])),
    }
  }
}

impl Pane<'_> {
  /// A failed evaluation only invalidates the comparison side.
  pub(super) fn preview_cameras(&mut self) -> Box<[CameraSample]> {
    if let Ok(sample) = &mut self.sample {
      match sample.preview_cameras(self.project) {
        Ok(cameras) => return cameras,
        Err(e) => self.sample = Err(e),
      }
    }
    Box::default()
  }
}

impl Preview {
  pub(crate) fn shown_cameras(&self) -> Option<&[CameraSample]> {
    let frame = self.latest.as_ref()?;
    frame.reference.as_ref()?.as_ref().ok()?;
    let cameras = &frame.cameras;
    (!cameras.is_empty()).then_some(cameras)
  }
}

/// One inspected shot, with both projections computed from the displayed
/// input. Sizes are normalized to the actual preview surface after fit.
#[derive(Clone, Copy, serde::Serialize)]
pub struct ProjectedGuide {
  pub corners: review_render::Outline,
  pub extent: review_render::Point,
  pub outside: bool,
}

impl CameraSample {
  pub(crate) fn guide(&self, reference: bool, output: Size) -> Option<ProjectedGuide> {
    let pair = self.framing.as_ref()?;
    let (points, margins) = if reference {
      (
        pair.suggested.projected_subject?,
        pair.suggested.guide_margins_px?,
      )
    } else {
      (
        pair.authored_projected_subject?,
        pair.authored_guide_margins_px?,
      )
    };
    let inner = review_render::fitted_gate(pair.suggested.gate, output).ok()?;
    let corners = points.map(|p| p.map(|v| v as f32));
    if !corners.iter().flatten().all(|n| n.is_finite()) {
      return None;
    }
    Some(ProjectedGuide {
      corners,
      extent: [
        inner.width as f32 / output.width as f32,
        inner.height as f32 / output.height as f32,
      ],
      outside: margins.outside(),
    })
  }
}

impl Preview {
  pub(crate) fn guide_sample(&self, m: &Model) -> Option<&CameraSample> {
    if !m.shot_camera_pair() || !m.visible_guides() {
      return None;
    }
    let shown = self.shown_cameras()?;
    let placement = self.latest.as_ref()?.outgoing.as_ref();
    shown
      .iter()
      .find(|s| s.placement.as_ref() == placement)
      .or_else(|| shown.last())
  }

  pub(crate) fn guide_status(&self, m: &Model) -> Option<serde_json::Value> {
    let sample = self.guide_sample(m)?;
    let projection = |side| sample.guide(side, self.image(side)?.as_ref().ok()?.size);
    let (a, b) = (projection(true), projection(false));
    (a.is_some() || b.is_some()).then(|| {
      serde_json::json!({
          "placement":sample.placement,
          "shot":sample.shot,
          "at":sample.at,
          "a":a,
          "b":b,
      })
    })
  }
}
