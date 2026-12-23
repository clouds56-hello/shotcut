//! Keep links to the inputs of the actual rendered picture. The schedule
//! can already point at another placement when a surface reaches GPUI.
use super::*;
use review_core::{Content, Frame, Motion, ResolvedEffect, Sample};
use serde::Serialize;

/// One occurrence per row. The same recording on two layers can have
/// two local clocks, even when both layers use the same saved clip.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct FrameInput {
  pub id: Id,
  /// None for an untimed object such as an image or lookup table.
  pub at: Option<Time>,
  /// Earlier row supplying the local context of this input.
  pub parent: Option<usize>,
  #[serde(flatten)]
  pub role: InputRole,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "role", rename_all = "snake_case")]
pub(crate) enum InputRole {
  Shot {
    placement: Id,
  },
  Source,
  Layer {
    layer: Id,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
  },
  Overlay {
    layer: Id,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
  },
  Sound {
    placement: Id,
  },
  Camera,
  Binding {
    binding: Id,
  },
  Motion {
    layer: Id,
  },
  Texture,
  Table {
    pass: Id,
  },
}

/// Retain one immutable report on a monitor surface. A thumbnail
/// needs neither an input walk nor a grade trace.
pub(super) struct FrameDetails {
  pub(super) lenses: cameras::Lenses,
  pub(super) mark: Option<Box<measurement::ShownPoint>>,
  pub(super) transition: Option<Box<ShownTransition>>,
  rows: Vec<FrameInput>,
  grades: Vec<review_core::GradeUse>,
}

impl Still {
  pub(crate) fn grades(&self) -> &[review_core::GradeUse] {
    self.details.as_deref().map_or(&[], |d| d.grades.as_slice())
  }
}

impl FrameInput {
  pub(crate) fn performance(
    &self,
    m: &Model,
    at: Time,
    rows: &[Self],
  ) -> Option<review_core::PerformanceLink> {
    if m.reference_only() {
      return None;
    }
    let mut root = self;
    while let (InputRole::Source, Some(i)) = (&root.role, root.parent) {
      root = rows.get(i)?;
    }
    let link = match &root.role {
      InputRole::Layer { layer, .. } | InputRole::Overlay { layer, .. } => {
        let (owner, owner_at) = match root.parent {
          Some(i) => (&rows.get(i)?.id, rows[i].at?),
          None if matches!(root.role, InputRole::Overlay { .. }) && m.source.is_none() => {
            (m.sequence.as_ref()?, at)
          }
          _ => return None,
        };
        let link = review_core::PerformanceLink::new(&m.project, owner, layer, owner_at).ok()?;
        if link.source != root.id || link.input_time(&m.project)? != root.at? {
          return None;
        }
        link
      }
      InputRole::Source if m.source.as_ref() == Some(&root.id) => m.driving_layer()?.clone(),
      _ => return None,
    };
    let view = link.enter(&m.project, &self.id, root.at?)?;
    (view.input_time(&m.project)? == self.at?).then_some(view)
  }
}

impl Preview {
  pub(super) fn details(&self, reference: bool) -> Option<&FrameDetails> {
    self.image(reference)?.as_ref().ok()?.details.as_deref()
  }

  pub(crate) fn frame_inputs<'a>(&'a self, m: &Model) -> Cow<'a, [FrameInput]> {
    // Audio and animation plots have their own clock and no video surface.
    if let Some(id) = m.plot_source() {
      let mut inputs = Walk::new(&m.project);
      let at = m.current();
      let selected = inputs.add(id, at, None, InputRole::Source);
      if let Ok(clip) = m.project.clip(id)
        && let Ok(offset) = clip.span.start.sample_plus(at)
      {
        inputs.add(&clip.source, offset, Some(selected), InputRole::Source);
      }
      return Cow::Owned(inputs.rows);
    }
    Cow::Borrowed(self.details(false).map_or(&[], |d| d.rows.as_slice()))
  }
}

impl FrameDetails {
  pub(super) fn frame(
    p: &Project,
    frame: &Frame,
    rendered: &review_render::Rendered,
    reference: bool,
    mark: Option<Box<measurement::ShownPoint>>,
  ) -> Self {
    let grades = frame.grade_uses();
    let lenses = cameras::Lenses::frame(frame, rendered);
    let transition = ShownTransition::frame(frame);
    if reference {
      return Self {
        rows: Vec::new(),
        lenses,
        mark,
        transition,
        grades,
      };
    }
    let mut walk = Walk::new(p);
    for (placement, picture) in frame.pictures() {
      walk.picture(
        picture,
        None,
        InputRole::Shot {
          placement: placement.clone(),
        },
      );
    }
    walk.post(&frame.sequence, frame.at, &frame.post, None);
    for sound in &frame.audio {
      walk.sample(
        &sound.input,
        None,
        InputRole::Sound {
          placement: sound.placement.clone(),
        },
      );
    }
    Self {
      rows: walk.rows,
      lenses,
      mark,
      transition,
      grades,
    }
  }

  pub(super) fn picture(
    p: &Project,
    req: &Request,
    picture: &Picture,
    placement: Option<transitions::Inspected>,
    reference: bool,
    lenses: cameras::Lenses,
    mark: Option<Box<measurement::ShownPoint>>,
  ) -> Self {
    let transition = ShownTransition::picture(p, req, placement.as_ref());
    if reference {
      return Self {
        rows: Vec::new(),
        grades: Vec::new(),
        transition,
        lenses,
        mark,
      };
    }
    let mut walk = Walk::new(p);
    // Canvas and Scene can see through a filmed clip. Keep the selected
    // clip as a parent in that view, along with its independent clock.
    let parent = match &req.subject {
      Subject::Source(id) if id != &picture.shot && p.clip(id).is_ok() => {
        Some(walk.add(id, req.at, None, InputRole::Source))
      }
      _ => None,
    };
    let role = placement.map_or(InputRole::Source, |p| InputRole::Shot { placement: p.id });
    walk.picture(picture, parent, role);
    Self {
      rows: walk.rows,
      lenses,
      mark,
      transition,
      grades: if req.mode == Mode::Camera {
        picture.grade_uses()
      } else {
        Vec::new()
      },
    }
  }
}

struct Walk<'a> {
  project: &'a Project,
  rows: Vec<FrameInput>,
}

impl<'a> Walk<'a> {
  fn new(project: &'a Project) -> Self {
    Self {
      project,
      rows: Vec::new(),
    }
  }
  fn add(&mut self, id: &Id, at: Time, parent: Option<usize>, role: InputRole) -> usize {
    let index = self.rows.len();
    let at = self.project.duration(id).ok().flatten().map(|_| at);
    self.rows.push(FrameInput {
      id: id.clone(),
      at,
      parent,
      role,
    });
    index
  }

  fn clip(&mut self, id: &Id, at: Time, parent: Option<usize>, role: InputRole) -> usize {
    let local = self
      .project
      .clip(id)
      .ok()
      .and_then(|clip| at.sample_since(clip.span.start).ok());
    self.add(id, local.unwrap_or_default(), parent, role)
  }

  fn sample(&mut self, input: &Sample, parent: Option<usize>, role: InputRole) {
    if let Some(id) = &input.clip {
      let clip = self.clip(id, input.at, parent, role);
      self.add(&input.media, input.at, Some(clip), InputRole::Source);
    } else {
      self.add(&input.media, input.at, parent, role);
    }
  }

  fn motion(
    &mut self,
    motion: Option<&Motion>,
    at: Time,
    parent: Option<usize>,
    role: impl FnOnce() -> InputRole,
  ) {
    if let Some(Motion::Asset { id }) = motion {
      self.add(id, at, parent, role());
    }
  }

  fn post(&mut self, owner: &Id, at: Time, post: &[ResolvedEffect], parent: Option<usize>) {
    for effect in post {
      if let Some((pass, grade)) = effect.grade()
        && let Some(lut) = grade.active_table()
      {
        self.sample(&lut.source, parent, InputRole::Table { pass: pass.clone() });
      }
      if let Some(overlay) = effect.overlay() {
        let id = &overlay.layer;
        let input = self
          .project
          .get(owner)
          .ok()
          .and_then(|e| e.object.layer(id));
        self.content(
          &overlay.content,
          parent,
          InputRole::Overlay {
            layer: id.clone(),
            name: input.and_then(|l| l.name.clone()),
          },
        );
        if let Some(layer) = input
          && let Ok(Some(local)) = layer.span.local(at)
        {
          self.motion(layer.motion.as_ref(), local, parent, || InputRole::Motion {
            layer: id.clone(),
          });
        }
      }
    }
  }
  fn picture(&mut self, picture: &Picture, parent: Option<usize>, role: InputRole) {
    let Ok(shot) = self.project.shot(&picture.shot) else {
      // A source opened in isolation has a synthetic Picture wrapper.
      self.content(&picture.content, parent, role);
      return;
    };
    let row = Some(self.add(&picture.shot, picture.at, parent, role));
    self.content(&picture.content, row, InputRole::Source);
    self.motion(shot.motion.as_ref(), picture.at, row, || InputRole::Camera);
    self.post(&picture.shot, picture.at, &picture.post, row);
  }

  fn content(&mut self, content: &Content, parent: Option<usize>, role: InputRole) {
    match content {
      Content::Transparent { .. } => {}
      Content::Media { input, .. }
      | Content::Panorama { input, .. }
      | Content::Chart { input, .. } => self.sample(input, parent, role),
      Content::Geometry { asset, texture, .. } => {
        let row = Some(self.add(asset, Time::ZERO, parent, role));
        if let Some(texture) = texture {
          self.content(texture, row, InputRole::Texture);
        }
      }
      Content::Filmed { clip, picture } => {
        if clip == &picture.shot {
          self.picture(picture, parent, role);
        } else {
          let row = self.clip(clip, picture.at, parent, role);
          self.picture(picture, Some(row), InputRole::Source);
        }
      }
      Content::Scene {
        scene, at, layers, ..
      } => {
        let row = Some(self.add(scene, *at, parent, role));
        // Drawing inputs already reflect hide, solo and layer clocks.
        let parts = self.project.scene_parts(scene).ok();
        for plane in layers {
          self.content(
            &plane.content,
            row,
            InputRole::Layer {
              layer: plane.layer.clone(),
              name: parts
                .and_then(|p| p.get(&plane.layer)?.name)
                .map(str::to_owned),
            },
          );
        }
        if let Ok(e) = self.project.get(scene)
          && let Some(stage) = e.object.stage()
        {
          // A controller can still animate its children when its own
          // artwork is hidden. Binding offsets run on the scene clock.
          for b in &stage.rig.bindings {
            if let Ok(Some(local)) = b.span.local(*at)
              && let Ok(t) = local.sample_plus(b.offset)
            {
              self.motion(Some(&b.motion), t, row, || InputRole::Binding {
                binding: b.id.clone(),
              });
            }
          }
          for l in &stage.layers {
            if l.motion.is_some()
              && let Ok(Some(local)) = l.span.local(*at)
            {
              self.motion(l.motion.as_ref(), local, row, || InputRole::Motion {
                layer: l.id.clone(),
              });
            }
          }
        }
      }
    }
  }
}
