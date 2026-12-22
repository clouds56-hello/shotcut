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
}

impl DisplayedCamera {
  fn capture(picture: &Picture, placement: Option<&Id>) -> Self {
    Self {
      placement: placement.cloned(),
      shot: picture.shot.clone(),
      at: picture.at,
      camera: picture.camera,
    }
  }
}

pub(super) enum Lenses {
  None,
  One(DisplayedCamera),
  Pair([DisplayedCamera; 2]),
}

impl Lenses {
  pub(super) fn frame(frame: &review_core::Frame) -> Self {
    let mut cameras = frame
      .pictures()
      .map(|(id, p)| DisplayedCamera::capture(p, Some(id)));
    match (cameras.next(), cameras.next()) {
      (Some(a), Some(b)) => Self::Pair([a, b]),
      (Some(a), None) => Self::One(a),
      _ => Self::None,
    }
  }

  pub(super) fn picture(
    p: &Project,
    req: &Request,
    picture: &Picture,
    placement: Option<&Id>,
    reference: bool,
  ) -> Self {
    if p.shot(&picture.shot).is_ok() {
      return Self::One(DisplayedCamera::capture(picture, placement));
    }
    if let Subject::Source(id) = &req.subject
      && id == &picture.shot
      && req.source_view(p, id, reference) == model::ClipView::Framed
    {
      return Self::One(DisplayedCamera::capture(picture, None));
    }
    // A filmed clip wraps the selected shot in a neutral picture.
    if let review_core::Content::Filmed { picture, .. } = &picture.content {
      return Self::One(DisplayedCamera::capture(picture, placement));
    }
    Self::None
  }
}

impl Preview {
  pub(crate) fn shown_optics(&self, reference: bool) -> &[DisplayedCamera] {
    match self.details(reference).map(|d| &d.lenses) {
      Some(Lenses::One(value)) => std::slice::from_ref(value),
      Some(Lenses::Pair(values)) => values,
      _ => &[],
    }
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
    let review_core::Content::Media { input, size } = &picture.content else {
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
      size: *size,
      gate: picture.size,
      camera: picture.camera,
      outline: picture.camera.source_gate(*size, picture.size),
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

impl Displayed {
  pub(super) fn select_camera(&mut self, m: &Model) {
    self.guide_outgoing = m
      .inspect_outgoing
      .as_ref()
      .is_some_and(|id| self.cameras.first().and_then(|s| s.placement.as_ref()) == Some(id));
  }
}

impl Preview {
  /// Changing the inspected side of a dissolve need not replace either
  /// picture. A seek must leave the guide on the held side until the swap.
  pub(crate) fn inspect_camera(&mut self, m: &Model) {
    if let Some(frame) = &mut self.latest
      && frame.at == m.current()
    {
      frame.select_camera(m);
    }
  }
  pub(crate) fn guide_sample(&self, m: &Model) -> Option<&CameraSample> {
    if !m.shot_camera_pair() || !m.visible_guides() {
      return None;
    }
    let shown = self.shown_cameras()?;
    if self.latest.as_ref()?.guide_outgoing {
      shown.first()
    } else {
      shown.last()
    }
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
