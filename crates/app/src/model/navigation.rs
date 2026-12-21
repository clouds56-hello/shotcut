//! A library selection starts a new inspection. Following links keeps
//! a route back to each time and selection. The main timeline stays live
//! and uses its existing placement anchor during project updates.
use super::*;
use std::collections::BTreeMap;

const MAX_PARENTS: usize = 64;

impl Model {
  /// Resolve a retiming key in the current inspector. Scene layers live on
  /// the shot's input clock, whereas its camera and overlays use local time.
  /// Stop at the last playable sample when the final key is exclusive.
  pub fn speed_key(&self, owner: &Id, at: Time, exclusive: bool) -> Option<(Time, Option<Id>)> {
    let (root, origin, placement) = if let Some(id) = &self.source {
      (id, Time::ZERO, None)
    } else if self.sequence.as_ref() == Some(owner) {
      (owner, Time::ZERO, None)
    } else {
      let cut = self.inspected_cut()?;
      (&cut.shot, cut.span.start, Some(cut.placement.clone()))
    };
    let local = if root == owner {
      at
    } else {
      let shot = self.project.shot(root).ok()?;
      if &shot.source != owner {
        return None;
      }
      shot
        .time_map
        .first_at(at.boundary_since(shot.offset).ok()?)
        .ok()??
    };
    let end = self.project.duration(root).ok()??;
    if local > end || (local == end && !exclusive) {
      return None;
    }
    let target = origin.boundary_plus(local).ok()?;
    let time = if exclusive {
      last_frame_before(target, self.step()).max(origin)
    } else {
      target
    };
    Some((time, placement))
  }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Detail {
  layer: Option<(Id, Id)>,
  framed: bool,
  clip_view: ClipView,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Parent {
  source: Id,
  at: Time,
  scope: Scope,
  detail: Detail,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Navigation {
  poses: BTreeMap<Id, [f64; 3]>,
  parents: Vec<Parent>,
  parked: Detail,
}

fn spatial(project: &Project, id: &Id) -> bool {
  project
    .get(id)
    .is_ok_and(|e| matches!(e.object, Object::Scene3D(_) | Object::Geometry(_)))
}

fn valid_source(project: &Project, id: &Id) -> bool {
  project
    .get(id)
    .is_ok_and(|e| !matches!(e.object, Object::Sequence(_)))
}

fn asset_camera([yaw, pitch, zoom]: [f64; 3]) -> Observer {
  Observer {
    yaw,
    pitch,
    zoom,
    include_camera: false,
    focus: None,
    overview: None,
  }
}

impl Model {
  pub fn asset_pose() -> Observer {
    asset_camera([-28., 18., 1.25])
  }
  pub fn spatial_source(&self) -> bool {
    self
      .source
      .as_ref()
      .is_some_and(|id| spatial(&self.project, id))
  }
  pub fn observing(&self) -> bool {
    if self.source.is_none() {
      self.mode == Mode::Scene
    } else {
      self.spatial_source()
    }
  }
  pub fn pose(&self) -> Observer {
    if let Some(id) = self.source.as_ref().filter(|id| spatial(&self.project, id)) {
      self
        .navigation
        .poses
        .get(id)
        .copied()
        .map(asset_camera)
        .unwrap_or_else(Self::asset_pose)
    } else {
      self.observer
    }
  }
  pub fn set_pose(&mut self, pose: Observer) {
    if let Some(id) = self.source.as_ref().filter(|id| spatial(&self.project, id)) {
      self
        .navigation
        .poses
        .insert(id.clone(), [pose.yaw, pose.pitch, pose.zoom]);
    } else {
      self.observer = pose
    }
  }
  pub fn parent_id(&self) -> Option<&Id> {
    self.navigation.parents.last().map(|p| &p.source)
  }
  pub fn source_path(&self) -> Vec<&Id> {
    self
      .navigation
      .parents
      .iter()
      .map(|p| &p.source)
      .chain(self.source.iter())
      .collect()
  }

  fn detail(&self) -> Detail {
    Detail {
      layer: self.expanded_layer.clone(),
      framed: self.frame_layer,
      clip_view: self.clip_view,
    }
  }
  fn restore_detail(&mut self, detail: Detail) {
    self.clip_view = if self.suggestion().is_some() {
      detail.clip_view
    } else {
      ClipView::Original
    };
    self.expanded_layer = detail.layer.filter(|(s, l)| {
      self
        .project
        .get(s)
        .ok()
        .and_then(|e| e.object.layer(l))
        .is_some()
    });
    self.frame_layer = detail.framed && self.expanded_layer.is_some();
  }

  fn open_source(&mut self, id: Id, at: Time, follow: bool) -> Result<()> {
    let scope = match self.project.get(&id)?.object {
      Object::Sequence(_) => bail!("select an input or saved clip"),
      Object::Clip(_) => Scope::Clips,
      Object::Shot(_) => self.scope,
      _ => Scope::Assets,
    };
    if !follow {
      self.navigation.parents.clear();
    }
    if self.source.as_ref() != Some(&id) {
      if let Some(source) = self.source.clone() {
        if follow {
          if let Some(index) = self.navigation.parents.iter().position(|p| p.source == id) {
            self.navigation.parents.truncate(index);
          } else {
            if self.navigation.parents.len() >= MAX_PARENTS {
              self.navigation.parents.remove(0);
            }
            self.navigation.parents.push(Parent {
              source,
              at: self.source_at,
              scope: self.scope,
              detail: self.detail(),
            });
          }
        }
      } else {
        self.navigation.parked = self.detail();
      }
      self.restore_detail(Detail::default());
    }
    self.source = Some(id);
    self.table_space = Default::default();
    self.cadence = None;
    self.scope = scope;
    self.map_occurrences();
    self.seek(at);
    Ok(())
  }

  pub fn select_source(&mut self, id: Option<Id>) -> Result<()> {
    if let Some(id) = id {
      return self.open_source(id, Time::ZERO, false);
    }
    self.navigation.parents.clear();
    if self.source.take().is_some() {
      let parked = std::mem::take(&mut self.navigation.parked);
      self.restore_detail(parked);
    }
    self.source_at = Time::ZERO;
    self.cadence = None;
    self.map_occurrences();
    Ok(())
  }

  pub fn inspect_input(&mut self, id: Id, at: Time) -> Result<()> {
    self.open_source(id, at, true)
  }

  pub fn back(&mut self) -> Result<()> {
    if let Some(parent) = self.navigation.parents.pop() {
      self.source = Some(parent.source);
      self.cadence = None;
      self.scope = parent.scope;
      self.map_occurrences();
      self.seek(parent.at);
      self.restore_detail(parent.detail);
      Ok(())
    } else {
      self.select_source(None)
    }
  }

  /// Ignore missing assets and stale point-of-view settings in a local
  /// workspace. On deletion keep the closest surviving source visible.
  pub fn reconcile_navigation(&mut self) -> Result<()> {
    self
      .navigation
      .poses
      .retain(|id, pose| spatial(&self.project, id) && asset_camera(*pose).valid());
    self.navigation.parents.truncate(MAX_PARENTS);
    self
      .navigation
      .parents
      .retain(|parent| valid_source(&self.project, &parent.source));
    if self
      .source
      .as_ref()
      .is_some_and(|id| !valid_source(&self.project, id))
    {
      self.back()?;
    }
    if self.source.is_none() {
      self.navigation.parents.clear();
    }
    self.restore_detail(self.detail());
    Ok(())
  }
}
