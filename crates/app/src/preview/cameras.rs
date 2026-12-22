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
      Self::Picture(picture) => Ok(Box::new([CameraSample::preview(project, None, picture)?])),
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
