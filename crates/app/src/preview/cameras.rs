//! Read framing from the exact resolved pictures sent to the renderer.
//! Only the reference pane borrows a suggested lens. The shot graph,
//! input samples, grade stack and both transition clocks stay untouched.
use super::*;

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
        placement.clone(),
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
