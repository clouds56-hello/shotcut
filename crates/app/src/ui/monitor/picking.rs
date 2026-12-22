//! Resolve a short click against the exact frame under the pointer.
//! A drag never queues a GPU read. A new selection supersedes a late one.
use super::*;
use crate::transport::Subject;
use review_core::Project;
use review_render::Guides;
use std::sync::Arc;

pub(crate) struct ScenePick {
  guides: Arc<Guides>,
  uv: Point,
  project: Arc<Project>,
  reference: Option<Arc<Project>>,
  subject: Subject,
  scene: Id,
  prior: Option<(Id, Id)>,
}

impl ScenePick {
  pub(super) fn new(
    v: &Review,
    guides: Arc<Guides>,
    reference: bool,
    uv: Point,
  ) -> Option<Box<Self>> {
    let m = &v.model;
    let scene = m.inspected_scene()?.clone();
    if !m.observing() || m.reference_only() {
      return None;
    }
    Some(Box::new(Self {
      guides,
      uv,
      scene,
      project: m.project.clone(),
      reference: if reference {
        Some(m.reference.as_ref()?.project.clone())
      } else {
        None
      },
      subject: m.subject()?,
      prior: m.expanded_layer.clone(),
    }))
  }

  fn current(&self, v: &Review) -> bool {
    let m = &v.model;
    m.observing()
      && !m.reference_only()
      && m.subject().as_ref() == Some(&self.subject)
      && m.inspected_scene() == Some(&self.scene)
      && m.expanded_layer == self.prior
      && Arc::ptr_eq(&self.project, &m.project)
      && self.reference.as_ref().is_none_or(|ref_project| {
        m.reference
          .as_ref()
          .is_some_and(|r| Arc::ptr_eq(ref_project, &r.project))
      })
  }

  fn resolve(&self, part: (Id, Id)) -> Option<Id> {
    let (scene, id) = match &self.reference {
      Some(a) if self.scene != part.0 => {
        crate::preview::matching_layer(a, &self.project, &self.guides.shot, &part)?
      }
      _ => part,
    };
    if self.scene != scene {
      return None;
    }
    self.project.get(&scene).ok()?.object.layer(&id)?;
    Some(id)
  }
}

impl Review {
  pub(super) fn start_orbit(&mut self, start: gpui::Point<Pixels>, pick: Option<Box<ScenePick>>) {
    self.pending_layer_pick = None;
    let Observer { yaw, pitch, .. } = self.model.pose();
    self.drag = Some(Drag::Orbit {
      start,
      yaw,
      pitch,
      pick,
    });
  }

  pub(in crate::ui) fn select_at(
    &mut self,
    request: ScenePick,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if !request.current(self) {
      return;
    }
    let ticket = Rc::new(());
    self.pending_layer_pick = Some(ticket.clone());
    let guides = request.guides.clone();
    let uv = request.uv;
    cx.spawn_in(w, async move |view, cx| {
      let result = cx
        .background_executor()
        .spawn(async move {
          guides
            .layer_at(uv)
            .map(|hit| hit.map(|l| (l.scene.clone(), l.layer.clone())))
        })
        .await;
      let _ = cx.update(|window, cx| {
        let _ = view.update(cx, |v, cx| {
          if v
            .pending_layer_pick
            .take_if(|t| Rc::ptr_eq(t, &ticket))
            .is_none()
            || !request.current(v)
          {
            return;
          }
          match result {
            Ok(Some(hit)) => {
              if let Some(id) = request.resolve(hit) {
                v.apply(
                  Action::LayerDetails {
                    scene: request.scene,
                    layer: Some(id),
                    placement: None,
                  },
                  window,
                  cx,
                );
              }
            }
            Ok(None) => {}
            Err(e) => {
              v.error = Some(format!("Cannot identify layer: {e}"));
              cx.notify();
            }
          }
        });
      });
    })
    .detach();
  }
}
