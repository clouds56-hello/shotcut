//! Temporary visibility belongs to this workstation. A branch is a pair of
//! stable IDs. Derive its display interval from each side of the comparison
//! separately so a changed constraint also changes the affected artwork.
use super::*;

mod subject;
#[cfg(test)]
mod tests;
use review_core::SceneParts;
use std::ops::Range;

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerScope {
  #[default]
  Layer,
  Branch,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, untagged)]
pub enum Target {
  Layer(Id, Id),
  Branch { scene: Id, root: Id },
}

impl Target {
  pub fn key(&self) -> (&Id, &Id) {
    match self {
      Self::Layer(scene, layer) | Self::Branch { scene, root: layer } => (scene, layer),
    }
  }

  pub fn scope(&self) -> LayerScope {
    match self {
      Self::Branch { .. } => LayerScope::Branch,
      Self::Layer(..) => LayerScope::Layer,
    }
  }

  fn covers(&self, p: &Project, other: &Self) -> bool {
    let (owner, layer) = self.key();
    self == other
      || (self.scope() == LayerScope::Branch
        && other.key().0 == owner
        && p.scene_parts(owner).is_ok_and(|parts| {
          interval(parts, layer)
            .zip(parts.get(other.key().1))
            .is_some_and(|(r, part)| r.contains(&part.order))
        }))
  }

  pub fn exists(&self, p: &Project) -> bool {
    let (owner, layer) = self.key();
    match self.scope() {
      LayerScope::Layer => enabled(p, owner, layer),
      LayerScope::Branch => group(p, owner, layer),
    }
  }
}

fn enabled(p: &Project, owner: &Id, layer: &Id) -> bool {
  p.get(owner)
    .ok()
    .and_then(|e| e.object.layer(layer))
    .is_some_and(|l| l.visible)
}

fn group(p: &Project, scene: &Id, root: &Id) -> bool {
  p.scene_parts(scene)
    .ok()
    .and_then(|parts| parts.get(root))
    .is_some_and(|part| part.descendants > 0)
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Visibility {
  pub hidden: BTreeSet<(Id, Id)>,
  #[serde(default)]
  pub hidden_branches: BTreeSet<(Id, Id)>,
  pub bypassed: BTreeSet<(Id, Id)>,
  pub unlit: BTreeSet<(Id, Id)>,
  pub solo: Option<Target>,
}

#[derive(Clone, Copy, Default)]
pub struct Switches {
  pub solo: bool,
  pub hidden: bool,
  pub excluded: bool,
}

impl Switches {
  pub fn shown(self) -> bool {
    !self.hidden && !self.excluded
  }
}

/// Skip all hierarchy work for an unfiltered owner. Every subtree occupies
/// one contiguous interval in attachment order. An outer hidden branch
/// covers any hidden descendants, whose individual flags remain intact.
pub struct Mask<'a> {
  visibility: &'a Visibility,
  owner: &'a Id,
  parts: Option<SceneParts<'a>>,
  blocked: Vec<Range<usize>>,
  only: Option<&'a Target>,
  selected: Option<Range<usize>>,
}

fn interval(parts: SceneParts<'_>, layer: &Id) -> Option<Range<usize>> {
  Some(parts.get(layer)?.branch_range())
}

impl Mask<'_> {
  pub fn switches(&self, layer: &Id, scope: LayerScope) -> Switches {
    let group = scope == LayerScope::Branch;
    let here = self.parts.and_then(|parts| interval(parts, layer));
    let blocked = here.as_ref().is_some_and(|pos| {
      let end = self.blocked.partition_point(|b| b.start <= pos.start);
      end > 0 && self.blocked[end - 1].contains(&pos.start)
    });
    let hidden = blocked
      || (!group
        && !self.visibility.hidden.is_empty()
        && self
          .visibility
          .hidden
          .contains(&(self.owner.clone(), layer.clone())));
    let Some(only) = self.only else {
      return Switches {
        hidden,
        ..Default::default()
      };
    };
    let solo = only.scope() == scope && only.key().1 == layer;
    let included = match (&self.selected, here) {
      (Some(selected), Some(pos)) => {
        selected.contains(&pos.start) || group && pos.contains(&selected.start)
      }
      _ => solo,
    };
    Switches {
      hidden: hidden && !solo,
      solo,
      excluded: !included,
    }
  }
  pub fn visible(&self, layer: &Id) -> bool {
    self.switches(layer, LayerScope::Layer).shown()
  }
}

impl Visibility {
  pub fn mask<'a>(&'a self, p: &'a Project, owner: &'a Id) -> Mask<'a> {
    let only = self
      .solo
      .as_ref()
      .filter(|target| target.key().0 == owner && target.exists(p));
    let parts = (only.is_some() || !self.hidden_branches.is_empty())
      .then(|| p.scene_parts(owner).ok().filter(|parts| parts.grouped()))
      .flatten();
    let mut blocked = vec![];
    let mut selected = None;
    if let Some(parts) = parts {
      if let Some(target) = only {
        selected = interval(parts, target.key().1);
        if target.scope() == LayerScope::Layer
          && let Some(r) = &mut selected
        {
          r.end = r.start + 1;
        }
      }
      // Solo can temporarily lift an enclosing mute without changing its eye.
      for (_, root) in self
        .hidden_branches
        .iter()
        .filter(|(scene, _)| scene == owner)
      {
        if let Some(range) = interval(parts, root).filter(|v| v.len() > 1)
          && !selected
            .as_ref()
            .is_some_and(|pos| range.contains(&pos.start))
        {
          blocked.push(range);
        }
      }
      blocked.sort_unstable_by_key(|v| v.start);
      let mut next = 0;
      blocked.retain(|r| {
        if r.start < next {
          return false;
        }
        next = r.end;
        true
      });
    }
    Mask {
      visibility: self,
      owner,
      parts,
      blocked,
      only,
      selected,
    }
  }

  pub(crate) fn reconcile(&mut self, p: &Project) {
    self
      .hidden
      .retain(|(owner, layer)| enabled(p, owner, layer));
    self
      .hidden_branches
      .retain(|(owner, layer)| group(p, owner, layer));
    self
      .bypassed
      .retain(|(owner, pass)| p.get(owner).is_ok_and(|e| e.object.grade(pass).is_some()));
    self.unlit.retain(|(scene, id)| {
      p.get(scene)
        .ok()
        .and_then(|e| e.object.lighting())
        .is_some_and(|light| light.lights.iter().any(|l| l.id == *id))
    });
    if self.solo.as_ref().is_some_and(|s| !s.exists(p)) {
      self.solo = None;
    }
  }

  /// Reveal the requested part through any enclosing hidden groups.
  /// Child settings are left alone when showing the enclosing group.
  fn reveal(&mut self, p: &Project, owner: &Id, layer: &Id, scope: LayerScope) {
    if scope == LayerScope::Layer {
      self.hidden.remove(&(owner.clone(), layer.clone()));
    }
    if !self.hidden_branches.is_empty()
      && let Ok(parts) = p.scene_parts(owner)
      && let Some(part) = parts.get(layer)
    {
      // A solo already lifts the enclosing eyes temporarily. Showing a
      // child should only change settings currently blocking that child.
      let lifted = self
        .solo
        .as_ref()
        .filter(|target| target.key().0 == owner)
        .and_then(|target| parts.get(target.key().1));
      self.hidden_branches.retain(|(s, root)| {
        s != owner
          || interval(parts, root).is_none_or(|r| {
            !r.contains(&part.order) || lifted.is_some_and(|solo| r.contains(&solo.order))
          })
      });
    }
  }

  pub fn preview(
    &mut self,
    p: &Project,
    owner: Id,
    layer: Id,
    scope: LayerScope,
    mode: LayerMode,
  ) -> Result<()> {
    let target = match scope {
      LayerScope::Layer => {
        ensure!(
          enabled(p, &owner, &layer),
          "expected a visible authored layer"
        );
        Target::Layer(owner, layer)
      }
      LayerScope::Branch => {
        ensure!(
          group(p, &owner, &layer),
          "expected a layer with attached parts"
        );
        Target::Branch {
          scene: owner,
          root: layer,
        }
      }
    };
    let (owner, layer) = target.key();
    match mode {
      LayerMode::Hidden => {
        if self.solo.as_ref().is_some_and(|s| target.covers(p, s)) {
          self.solo = None;
        }
        let hidden = match scope {
          LayerScope::Layer => &mut self.hidden,
          LayerScope::Branch => &mut self.hidden_branches,
        };
        hidden.insert((owner.clone(), layer.clone()));
      }
      LayerMode::Shown => {
        if self.mask(p, owner).switches(layer, scope).excluded {
          self.solo = None;
        }
        self.reveal(p, owner, layer, scope);
      }
      LayerMode::Solo => self.solo = Some(target),
      LayerMode::ClearSolo => {
        if self.solo.as_ref() == Some(&target) {
          self.solo = None;
        }
      }
    }
    Ok(())
  }

  /// An observer looks into a scene before the taking camera's post
  /// stack. Embedded films inside that scene keep their own overlays.
  pub fn picture(&self, p: &Project, picture: &mut Picture, mode: Mode) -> Option<SoloFrame> {
    let mut filter = Filter::new(p, self);
    if mode == Mode::Camera {
      filter.picture(picture);
    } else {
      picture.post.clear();
      filter.apply(&mut picture.content);
    }
    if let Some(subject) = filter.subject() {
      subject.picture(picture);
    }
    filter.result()
  }

  pub fn frame(&self, p: &Project, frame: &mut Frame) -> Option<SoloFrame> {
    let mut filter = Filter::new(p, self);
    for (_, picture) in frame.pictures_mut() {
      filter.picture(picture);
    }
    filter.post(&frame.sequence, &mut frame.post);
    if let Some(subject) = filter.subject() {
      subject.frame(frame);
    }
    filter.result()
  }
}

/// This is a property of the submitted image, not the transport clock.
/// Applied means that an active plane survived the mask. It may still
/// be occluded or out of frame in the camera view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SoloFrame {
  Missing,
  Outside,
  Empty,
  Applied,
}

impl SoloFrame {
  pub fn inspect_alpha(self) -> bool {
    matches!(self, Self::Applied | Self::Empty)
  }
}

struct Filter<'a> {
  project: &'a Project,
  settings: &'a Visibility,
  reading: Option<SoloFrame>,
}

impl<'a> Filter<'a> {
  fn new(project: &'a Project, settings: &'a Visibility) -> Self {
    Self {
      project,
      settings,
      reading: settings.solo.as_ref().map(|_| SoloFrame::Outside),
    }
  }

  fn result(self) -> Option<SoloFrame> {
    if self.reading == Some(SoloFrame::Outside)
      && self
        .settings
        .solo
        .as_ref()
        .is_some_and(|s| !s.exists(self.project))
    {
      return Some(SoloFrame::Missing);
    }
    self.reading
  }

  fn record(&mut self, mask: &Mask<'_>, active: bool) {
    // A nonempty occurrence takes precedence when the same subject is
    // filmed twice in an overlap or appears in more than one insert.
    if mask.only.is_some() && self.reading != Some(SoloFrame::Applied) {
      self.reading = Some(if active {
        SoloFrame::Applied
      } else {
        SoloFrame::Empty
      });
    }
  }

  fn picture(&mut self, picture: &mut Picture) {
    self.apply(&mut picture.content);
    self.post(&picture.shot, &mut picture.post)
  }

  fn post(&mut self, owner: &Id, post: &mut Vec<ResolvedEffect>) {
    let mask = self.settings.mask(self.project, owner);
    let mut active = false;
    post.retain_mut(|effect| {
      if let Effect::Grade { id, grade } = effect {
        if !self.settings.bypassed.is_empty()
          && self
            .settings
            .bypassed
            .contains(&(owner.clone(), id.clone()))
        {
          // A neutral grade keeps the route visible without reading its table.
          grade.amount = 0.;
        }
        return true;
      }
      let Effect::Overlay { layer } = effect else {
        return true;
      };
      if !mask.visible(&layer.layer) {
        return false;
      }
      active = true;
      self.apply(&mut layer.content);
      true
    });
    self.record(&mask, active);
  }

  fn apply(&mut self, content: &mut Content) {
    match content {
      Content::Scene {
        scene,
        layers,
        lighting,
        links,
        ..
      } => {
        let unlit = &self.settings.unlit;
        if let Some(lights) = lighting
          && !unlit.is_empty()
        {
          lights
            .lights
            .retain(|l| !unlit.contains(&(scene.clone(), l.id.clone())));
        }
        let mask = self.settings.mask(self.project, scene);
        links.retain(|link| mask.visible(&link.layer));
        layers.retain_mut(|layer| {
          let visible = mask.visible(&layer.layer);
          if visible {
            self.apply(&mut layer.content)
          }
          visible
        });
        self.record(&mask, !layers.is_empty());
      }
      Content::Geometry { texture, .. } => {
        if let Some(t) = texture {
          self.apply(t)
        }
      }
      Content::Filmed { picture, .. } => self.picture(picture),
      Content::Transparent { .. }
      | Content::Media { .. }
      | Content::Panorama { .. }
      | Content::Chart { .. } => {}
    }
  }
}
