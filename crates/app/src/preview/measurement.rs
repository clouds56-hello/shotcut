//! A marked surface can be inspected from the taking lens as well as
//! from the observer. Keep a small projection with the exact displayed
//! image, so G never has to seek, decode or build a path.
use super::*;
use review_core::{Content, Frame, PathRequest, PathScope, PointDepth};

#[derive(serde::Serialize)]
pub(crate) struct ShownPoint {
  pub scope: PathScope,
  pub at: Time,
  pub shot: Option<Id>,
  pub shot_at: Option<Time>,
  pub scene: Id,
  pub layer: Id,
  pub input: Id,
  pub uv: [f64; 2],
  pub world: [f64; 3],
  pub depth: Option<PointDepth>,
  pub gate: Option<[f64; 2]>,
  pub image: [f64; 2],
  pub weight: f32,
  #[serde(skip)]
  sampling: Option<PointSampling>,
  #[serde(skip)]
  mode: Mode,
}

/// Pixels on the displayed preview surface per taking-frame pixel.
/// The two axes can differ slightly after fitting to an integer gate.
/// This is a geometric estimate, independent of manual display zoom,
/// later image processing or the resolution of the original drawing.
#[derive(Clone, Copy, serde::Serialize)]
pub(crate) struct PointSampling {
  pub shot_size: Size,
  pub pixel_scale: [f64; 2],
  pub shot_radius_px: Option<f64>,
  pub preview_radius_px: Option<[f64; 2]>,
}

struct Projection {
  image: [f64; 2],
  pixel_scale: [f64; 2],
}

impl Projection {
  fn sampling(&self, shot_size: Size, shot_radius_px: Option<f64>) -> PointSampling {
    PointSampling {
      shot_size,
      pixel_scale: self.pixel_scale,
      shot_radius_px,
      preview_radius_px: shot_radius_px.map(|r| self.pixel_scale.map(|s| s * r)),
    }
  }
}

/// Project the complete shot gate into the same rounded intermediate
/// rectangle used by the renderer. Canvas can reveal points beyond
/// the photographed area. A letterbox cannot.
fn image_position(gate: [f64; 2], shot: Size, target: Size, ratio: f64) -> Option<Projection> {
  let inner = review_render::fitted_gate(shot, target).ok()?;
  let scale = [
    f64::from(inner.width) / f64::from(target.width),
    f64::from(inner.height) / f64::from(target.height),
  ];
  let mut image = gate;
  for i in 0..2 {
    let p = (gate[i] - 0.5) * ratio + 0.5;
    if !(0.0..=1.).contains(&p) {
      return None;
    }
    image[i] = (p - 0.5) * scale[i] + 0.5;
  }
  Some(Projection {
    image,
    pixel_scale: [
      ratio * f64::from(inner.width) / f64::from(shot.width),
      ratio * f64::from(inner.height) / f64::from(shot.height),
    ],
  })
}

impl ShownPoint {
  fn from_picture(
    project: &Project,
    query: &PathRequest,
    picture: &Picture,
    mode: Mode,
    target: Size,
    ratio: f64,
  ) -> Option<Self> {
    let anchor = query.target.as_ref()?;
    let Content::Scene {
      scene,
      layers,
      size,
      ..
    } = &picture.content
    else {
      return None;
    };
    // Check the filtered picture first. A motion query alone could solve
    // a controller or layer removed by the reviewer's visibility mask.
    if !layers
      .iter()
      .any(|p| p.layer == anchor.layer && p.opacity > 0.)
    {
      return None;
    }
    let sample = project.picture_motion(query, picture).ok()?;
    let point = sample.point.filter(|p| p.active)?;
    let source = &project.get(scene).ok()?.object.layer(&anchor.layer)?.source;
    let position = if sample.camera.is_some() {
      point.gate?
    } else {
      // Canvas can also show a raw stage. Its neutral projection
      // has no authored camera, gate or optical reading.
      picture.camera.project(point.world, *size, picture.size)?
    };
    let projection = image_position(position, picture.size, target, ratio)?;
    let depth = sample
      .camera
      .map(|c| c.point_depth(point.world, *size, picture.size));
    Some(Self {
      scope: query.scope.clone(),
      at: sample.at,
      shot: sample.camera.map(|_| picture.shot.clone()),
      shot_at: sample.shot_at,
      scene: scene.clone(),
      layer: anchor.layer.clone(),
      input: source.clone(),
      uv: anchor.uv,
      world: point.world,
      depth,
      sampling: depth.map(|d| projection.sampling(picture.size, d.blur_radius_px)),
      gate: point.gate,
      image: projection.image,
      weight: 1.,
      mode,
    })
  }
}

impl Request {
  fn point_query(&self, reference: bool) -> Option<&PathRequest> {
    if self.mode == Mode::Scene {
      return None;
    }
    Some(&self.path[usize::from(reference)].as_ref()?.query)
  }

  pub(super) fn frame_point(
    &self,
    p: &Project,
    frame: &Frame,
    reference: bool,
    size: Size,
  ) -> Option<Box<ShownPoint>> {
    let query = self.point_query(reference)?;
    let PathScope::Placement { placement, .. } = &query.scope else {
      return None;
    };
    let (_, picture) = frame.pictures().find(|(id, _)| *id == placement)?;
    let mut mark = ShownPoint::from_picture(p, query, picture, self.mode, size, 1.)?;
    if let Some(join) = &frame.transition {
      let weight = review_render::transition_weight(join.blend, join.progress, mark.image, size);
      mark.weight = if placement == &join.placement {
        1. - weight
      } else {
        weight
      };
      if mark.weight <= 0. {
        return None;
      }
    }
    Some(Box::new(mark))
  }

  pub(super) fn picture_point(
    &self,
    p: &Project,
    picture: &Picture,
    reference: bool,
    size: Size,
    ratio: f64,
  ) -> Option<Box<ShownPoint>> {
    let query = self.point_query(reference)?;
    // Camera sees a filmed clip in a neutral wrapper. Canvas has
    // already entered the shot. Never descend through a second filming.
    let picture = match (&query.scope, &picture.content) {
      (PathScope::Source { id }, Content::Filmed { picture: inner, .. })
        if self.mode == Mode::Camera
          && &picture.shot == id
          && p
            .filmed_input(id)
            .is_some_and(|film| film.id != id && film.id == &inner.shot) =>
      {
        inner
      }
      _ => picture,
    };
    ShownPoint::from_picture(p, query, picture, self.mode, size, ratio).map(Box::new)
  }
}

impl Preview {
  /// Guard a retained surface against a new choice or a clear while
  /// the next picture is in flight. There is no second overlay in Scene.
  pub(crate) fn shown_motion_point(&self, m: &Model, reference: bool) -> Option<&ShownPoint> {
    if !m.visible_guides() {
      return None;
    }
    self.projected_mark(m, reference)
  }

  pub(crate) fn point_sampling(&self, m: &Model, reference: bool) -> Option<PointSampling> {
    self.projected_mark(m, reference)?.sampling
  }

  pub(crate) fn point_follow(&self, m: &Model) -> Option<crate::magnify::Follow> {
    let scale = m.point_scale()?;
    let center = |side| self.projected_mark(m, side).map(|p| p.image);
    Some(crate::magnify::Follow {
      scale,
      a: center(true),
      b: center(false),
    })
  }

  fn projected_mark(&self, m: &Model, reference: bool) -> Option<&ShownPoint> {
    let selected = m.motion_point.as_ref()?;
    if !m.picture_point() || reference && m.reference.is_none() {
      return None;
    }
    // A seek or quality change retires the clock before the old pair
    // leaves the screen. Keep its matching guide and center with its
    // own image. A new subject clears the displayed pair on replacement.
    let mark = self.details(reference)?.mark.as_deref()?;
    let (scene, layer) = m.expanded_layer.as_ref()?;
    (mark.mode == m.view_mode()
      && mark.layer == *layer
      && (reference || mark.scene == *scene)
      && mark.input == selected.input
      && mark.uv == selected.uv)
      .then_some(mark)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn fit_the_mark_inside_the_film_and_reveal_overscan_only_in_canvas() {
    let wide = Size {
      width: 1600,
      height: 900,
    };
    let square = Size {
      width: 501,
      height: 501,
    };
    let at = image_position([0., 0.], wide, square, 1.).unwrap();
    assert_eq!(at.image, [0., 0.5 - 141. / 501.]);
    assert_eq!(at.pixel_scale, [501. / 1600., 282. / 900.]);
    assert_eq!(at.sampling(wide, None).preview_radius_px, None);
    assert_eq!(
      at.sampling(wide, Some(2.)).preview_radius_px,
      Some([501. / 800., 282. / 450.])
    );
    let side = image_position([1., 0.25], square, wide, 1.).unwrap();
    assert_eq!(side.image, [0.5 + 450. / 1600., 0.25]);
    let reduced = image_position([0.5, 0.5], wide, wide, 0.6)
      .unwrap()
      .sampling(wide, Some(0.75));
    assert_eq!(reduced.pixel_scale, [0.6, 0.6]);
    assert_eq!(reduced.shot_radius_px, Some(0.75));
    assert!((reduced.preview_radius_px.unwrap()[0] - 0.45).abs() < 1e-7);
    assert!(image_position([0.5, -0.2], wide, square, 1.).is_none());
    assert!(image_position([0.5, -0.2], wide, square, 0.65).is_some());
    assert!(image_position([f64::NAN, 0.], wide, square, 1.).is_none());
  }
}
