//! An incoming edit replaces the render queue. The visible pair can
//! survive independently if the same subjects still own both clocks.
use super::*;
use review_core::{Cut, Object};
use std::collections::BTreeSet;
use uuid::Uuid;

#[derive(PartialEq)]
struct Route {
  subject: Subject,
  driver: Option<review_core::PerformanceLink>,
  mode: Mode,
  reference: Option<model::ReferenceSource>,
  alignment: model::Alignment,
  outgoing: Option<Id>,
  visibility: Visibility,
  selected: Option<(Id, Id)>,
  point: Option<model::MotionPoint>,
  frame_layer: bool,
}

impl Route {
  fn capture(m: &Model) -> Option<Self> {
    // A locator, grade or alternate camera can independently change
    // the meaning of A. They require a fresh comparison.
    if m.preview_pair() || m.reference_only() || m.clip_view != model::ClipView::Original {
      return None;
    }
    Some(Self {
      subject: m.subject()?,
      driver: m.driving_layer().cloned(),
      mode: m.view_mode(),
      reference: m.reference.as_ref().map(|r| r.source.clone()),
      alignment: m.alignment,
      outgoing: m.outgoing_choice().cloned(),
      visibility: m.visibility.clone(),
      selected: m.expanded_layer.clone(),
      point: m.motion_point.clone(),
      frame_layer: m.frame_layer,
    })
  }
}

pub(super) struct Held {
  pub(super) project: Arc<Project>,
  token: Uuid,
}

pub(crate) struct BeforeEdit {
  route: Route,
  original: Held,
}

/// Both sides of a dissolve can affect a finished picture even if the
/// inspector only follows one placement.
fn active<'a>(p: &'a Project, id: &Id, at: Time) -> Option<&'a [Cut]> {
  let cut = p.cut_at(id, at).ok()?;
  let end = p.shot_position(id, &cut.placement)?;
  let start = end.checked_sub(usize::from(cut.transition_at(at).is_some()))?;
  p.cut_list(id).ok()?.get(start..=end)
}

/// Only a parameter change on the same timed inputs is safe to hold.
/// A new asset under the same name or ID must never inherit a picture.
fn same_inputs(a: &Object, b: &Object) -> bool {
  match (a, b) {
    (Object::Shot(x), Object::Shot(y)) => {
      x.source == y.source
        && x.size == y.size
        && x.offset == y.offset
        && x.duration == y.duration
        && x.time_map == y.time_map
        && x.post == y.post
    }
    (Object::Clip(x), Object::Clip(y)) => x.source == y.source && x.span == y.span,
    (Object::Media(a), Object::Media(b)) => a == b || a.same_panorama_recording(b),
    (Object::Animation(_), Object::Animation(_)) => true,
    (Object::Scene2D(_), Object::Scene2D(_)) | (Object::Scene3D(_), Object::Scene3D(_)) => {
      let (Some(x), Some(y)) = (a.stage(), b.stage()) else {
        return false;
      };
      x.size == y.size
        && x.duration == y.duration
        && x.layers.len() == y.layers.len()
        && x.layers.iter().zip(&y.layers).all(|(i, j)| {
          i.id == j.id
            && i.source == j.source
            && i.span == j.span
            && i.offset == j.offset
            && i.time_map == j.time_map
            && i.visible == j.visible
            && i.material == j.material
        })
    }
    _ => a == b,
  }
}

#[derive(PartialEq)]
enum Carry {
  Unchanged,
  Updating,
}

impl BeforeEdit {
  fn classify(&self, m: &Model, at: Time, effect: &model::Refresh) -> Option<Carry> {
    if effect.remapped || Route::capture(m)? != self.route {
      return None;
    }
    let old = &self.original.project;
    let next = &m.project;
    let changed = &effect.affected;
    let mut pending = Vec::new();
    match &self.route.subject {
      Subject::Sequence(id) => {
        let (a, b) = (old.sequence(id).ok()?, next.sequence(id).ok()?);
        let shown = active(old, id, at)?;
        if shown != active(next, id, at)?
          || model::screen_changed(a, b, changed)
          || a.audio != b.audio
          || effect.waveform
        {
          return None;
        }
        pending.extend(shown.iter().map(|cut| &cut.shot));
      }
      Subject::Source(id) => {
        pending.push(id);
        if let Some(driver) = &self.route.driver {
          pending.push(&driver.owner);
        }
      }
    }

    // The dependency index includes transitive users. Skip every
    // unaffected branch and visit a shared input at most once.
    let mut visited = BTreeSet::new();
    while let Some(id) = pending.pop() {
      if !changed.contains(id) || !visited.insert(id) {
        continue;
      }
      let a = &old.get(id).ok()?.object;
      let b = &next.get(id).ok()?.object;
      if !same_inputs(a, b) {
        return None;
      }
      pending.extend(b.references());
    }
    Some(if visited.is_empty() {
      Carry::Unchanged
    } else {
      Carry::Updating
    })
  }
}

impl Preview {
  pub(crate) fn before_edit(&self, m: &Model) -> Option<BeforeEdit> {
    let shown = self.latest.as_ref()?;
    if self.error.is_some()
      || !shown.image.as_ref().is_some_and(Result::is_ok)
      || m.reference.is_some() && !shown.reference.as_ref().is_some_and(Result::is_ok)
    {
      return None;
    }
    Some(BeforeEdit {
      route: Route::capture(m)?,
      original: Held {
        project: m.project.clone(),
        token: m.status.token,
      },
    })
  }

  /// The working token advances immediately. A held token names the
  /// earlier picture only. A second edit cannot relabel that picture.
  pub(crate) fn held_token(&self) -> Option<Uuid> {
    Some(self.held.as_ref()?.token)
  }

  pub(crate) fn follow_edit(
    &mut self,
    m: &Model,
    before: Option<BeforeEdit>,
    effect: &model::Refresh,
    trails: &mut Trails,
    playing: bool,
  ) {
    let carry = before.and_then(|old| {
      let at = self.at()?;
      Some((old.classify(m, at, effect)?, old.original))
    });
    if let Some((Carry::Unchanged, old)) = &carry
      && self.held_token().is_none()
    {
      trails.reuse(m, self, &old.project);
    }
    if !effect.picture {
      return;
    }
    if let Some((kind, old)) = carry {
      if kind == Carry::Unchanged
        && self.target == m.current()
        && self.ready(m)
        && self.shown_observer() == ViewAngle::requested(m)
        && self.latest.as_ref().is_some_and(|f| f.look == m.look)
      {
        // Retire every queued slot from the previous graph, including a
        // frame already in flight beyond the next cut. Keep just this one.
        self.request(m, FrameChange::QueueOnly, playing);
        return;
      }
      self.held.get_or_insert(old);
      self.request(m, FrameChange::Refresh, playing);
    } else {
      self.request(m, FrameChange::Replace, playing);
    }
  }
}
