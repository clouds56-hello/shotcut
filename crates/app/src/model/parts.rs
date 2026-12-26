//! Layer order and disclosures belong to this workstation. The scene and
//! its poses retain their own stable layer identities and draw order.
use super::*;
use review_core::{ScenePart, SceneParts, Stage};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct PartNavigation(BTreeMap<Id, Disclosure>);

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Disclosure {
  stack: bool,
  open: BTreeSet<Id>,
  bindings: BTreeSet<Id>,
}

/// A placed input has a half-open span. Inspect the nearest usable pose
/// outside that span without making the placement active in the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerEdge {
  Entry,
  Exit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayerSample {
  pub at: Time,
  pub local: Time,
  pub edge: Option<LayerEdge>,
}

impl LayerSample {
  pub fn new(span: review_core::Span, at: Time, step: Time) -> Self {
    let (at, edge) = if at < span.start {
      (span.start, Some(LayerEdge::Entry))
    } else if let Ok(end) = span.end()
      && at >= end
    {
      (
        last_frame_before(end, step).max(span.start),
        Some(LayerEdge::Exit),
      )
    } else {
      (at, None)
    };
    Self {
      at,
      local: at.sample_since(span.start).unwrap_or_default(),
      edge,
    }
  }
}

#[derive(Clone, Copy)]
pub struct PartList<'a> {
  scene: &'a Id,
  parts: SceneParts<'a>,
  state: Option<&'a Disclosure>,
  selected: Option<ScenePart<'a>>,
  pub grouped: bool,
  leading: Option<InputGroup>,
  pub tree: bool,
}

#[derive(Clone, Copy)]
pub struct PartRow<'a> {
  pub part: ScenePart<'a>,
  pub open: bool,
  /// The reviewer explicitly closed an ancestor of the selection. Keep
  /// a link to it in the folded row, including while following the part.
  pub folded: Option<&'a Id>,
}

/// A photographed caption may itself be a scene. Public or placed controls
/// distinguish reusable performances without guessing from names or files.
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
enum InputGroup {
  Controlled,
  Scene,
  Other,
}

impl InputGroup {
  fn of(project: &Project, source: &Id) -> Self {
    let Some(s) = project
      .input_scene(source)
      .and_then(|id| project.get(id).ok())
      .and_then(|e| e.object.stage())
    else {
      return Self::Other;
    };
    if s.rig.morphs.iter().any(|m| m.control.is_some())
      || s.layers.iter().any(|l| l.controls.is_some())
    {
      Self::Controlled
    } else {
      Self::Scene
    }
  }

  fn leading(project: &Project, scene: &Id, parts: SceneParts<'_>) -> Option<Self> {
    if parts.grouped() {
      return None;
    }
    let mut inputs = parts.rows().map(|r| Self::of(project, r.source));
    let first = inputs.next()?;
    let mut best = first;
    let mut mixed = false;
    for input in inputs {
      mixed |= input != first;
      best = best.min(input);
      if mixed && best == Self::Controlled {
        break;
      }
    }
    // Even identical instances can take turns. Offer the stack switch
    // when the grouped view can differ from the authored layer order.
    if !mixed && best != Self::Other {
      let layers = &project.get(scene).ok()?.object.stage()?.layers;
      mixed = layers
        .windows(2)
        .any(|pair| pair[0].span != pair[1].span || pair[0].visible != pair[1].visible);
    }
    mixed.then_some(best)
  }
}

impl<'a> PartList<'a> {
  /// Even a single placed model needs a route to its shape and surface
  /// above the lighting and finishing controls.
  pub fn composed(self, project: &Project) -> bool {
    self.mixed()
      || self.parts.rows().any(|r| {
        project.input_scene(r.source).is_some()
          || project
            .get(r.source)
            .is_ok_and(|entry| matches!(entry.object, Object::Geometry(_)))
      })
  }

  pub fn mixed(self) -> bool {
    self.leading.is_some()
  }

  /// Rank the groups at the displayed scene time. The preview mask and
  /// fades must never move a row while someone is toggling its eye.
  pub fn input_rows(self, project: &Project, stage: &Stage, at: Time) -> (Vec<usize>, Vec<usize>) {
    debug_assert!(self.tree && self.mixed());
    let (mut cast, mut scenes, mut pictures, mut later) = (vec![], vec![], vec![], vec![]);
    for (i, layer) in stage.layers.iter().enumerate().rev() {
      if !layer.visible || !matches!(layer.span.local(at), Ok(Some(_))) {
        later.push(i);
        continue;
      }
      match InputGroup::of(project, &layer.source) {
        InputGroup::Controlled => cast.push(i),
        InputGroup::Scene => scenes.push(i),
        InputGroup::Other => pictures.push(i),
      }
    }
    let mut groups = [cast, scenes, pictures, later]
      .into_iter()
      .filter(|g| !g.is_empty());
    let first = groups.next().unwrap_or_default();
    (first, groups.flatten().collect())
  }

  pub fn stage_layers(project: &Project, source: &Id) -> Option<usize> {
    let id = project.input_scene(source)?;
    let stage = project.get(id).ok()?.object.stage()?;
    Some(stage.layers.len())
  }

  pub fn selected_group(self) -> Option<ScenePart<'a>> {
    self
      .selected
      .filter(|part| part.parent.is_some() || part.descendants > 0)
  }

  pub fn binding_open(self, id: &Id) -> bool {
    self.state.is_some_and(|s| s.bindings.contains(id))
  }

  pub fn rows(self) -> impl Iterator<Item = PartRow<'a>> {
    let mut rows = self.parts.rows();
    let mut skip = 0;
    std::iter::from_fn(move || {
      let part = rows.nth(std::mem::take(&mut skip))?;
      let open = self.state.is_some_and(|s| s.open.contains(part.layer));
      let mut folded = None;
      if !open && part.descendants != 0 {
        skip = part.descendants;
        folded = self
          .selected
          .filter(|s| part.order != s.order && part.branch_range().contains(&s.order))
          .map(|s| s.layer);
      }
      Some(PartRow { part, open, folded })
    })
  }
}

impl PartNavigation {
  pub(super) fn reconcile(&mut self, p: &Project) {
    self.0.retain(|id, state| {
      let Ok(parts) = p.scene_parts(id) else {
        return false;
      };
      state
        .open
        .retain(|layer| parts.get(layer).is_some_and(|part| part.descendants > 0));
      state
        .bindings
        .retain(|b| parts.bindings().iter().any(|item| item.id == *b));
      if !parts.grouped() && InputGroup::leading(p, id, parts).is_none() {
        state.stack = false;
      }
      state.stack || !state.open.is_empty() || !state.bindings.is_empty()
    });
  }
}

/// A local measurement attached to the expanded layer. Preserve the
/// input ID with the coordinates to reject a replacement on either side.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotionPoint {
  pub input: Id,
  pub uv: [f64; 2],
  /// Filmed output stays clean until requested, independent of spatial guides.
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub camera: bool,
  /// Preserve a reversible display choice with this mark and its parent
  /// route. Camera and Canvas use independent centers for A and B.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub follow: Option<crate::magnify::Scale>,
}

impl MotionPoint {
  fn panel(project: &Project, source: &Id) -> bool {
    project.get(source).is_ok_and(|entry| match &entry.object {
      Object::Media(_) | Object::Title(_) | Object::Shot(_) | Object::Clip(_) => true,
      Object::Geometry(g) => matches!(g.as_ref(), review_core::Geometry::Panel),
      _ => false,
    })
  }

  pub fn matches(&self, project: &Project, layer: &review_core::Layer) -> bool {
    layer.source == self.input
      && Self::panel(project, &layer.source)
      && self.uv.iter().all(|v| (0.0..=1.).contains(v))
  }
}

impl Model {
  pub fn inspect_point(&mut self, scene: Id, layer: Id, uv: [f64; 2]) -> Result<()> {
    ensure!(
      self.observing() && !self.reference_only() && self.inspected_scene() == Some(&scene),
      "inspect this scene from the current picture first"
    );
    let part = self
      .project
      .get(&scene)?
      .object
      .layer(&layer)
      .context("select a layer in this scene")?;
    ensure!(
      uv.iter().all(|v| (0.0..=1.).contains(v)),
      "use a point inside the picture"
    );
    ensure!(
      MotionPoint::panel(&self.project, &part.source),
      "choose a picture layer or open the nested scene first"
    );
    let mark = MotionPoint {
      input: part.source.clone(),
      uv,
      camera: false,
      follow: None,
    };
    self.select_part((scene, layer));
    self.motion_point = Some(mark);
    self.motion_trails = true;
    self.guides = true;
    Ok(())
  }

  pub fn part_list<'a>(&'a self, scene: &'a Id) -> Option<PartList<'a>> {
    self.part_list_in(&self.project, scene)
  }

  pub(crate) fn part_list_in<'a>(
    &'a self,
    project: &'a Project,
    scene: &'a Id,
  ) -> Option<PartList<'a>> {
    let parts = project.scene_parts(scene).ok()?;
    let state = self.navigation.parts.0.get(scene);
    let leading = InputGroup::leading(project, scene, parts);
    let grouped = parts.grouped() || leading.is_some();
    let tree = grouped && !state.is_some_and(|s| s.stack);
    let selected = self
      .expanded_layer
      .as_ref()
      .filter(|(s, _)| s == scene)
      .and_then(|(_, l)| parts.get(l));
    Some(PartList {
      scene,
      parts,
      state,
      selected,
      grouped,
      leading,
      tree,
    })
  }

  pub fn part_status(&self) -> Option<serde_json::Value> {
    let list = self.part_list(self.inspected_scene()?)?;
    if !list.grouped && list.parts.bindings().is_empty() {
      return None;
    }
    let total = list.parts.rows().len();
    let shown = if list.tree {
      list.rows().count()
    } else {
      total
    };
    let empty = Disclosure::default();
    let state = list.state.unwrap_or(&empty);
    Some(serde_json::json!({
      "scene":list.scene,"tree":list.tree,"total":total,"shown":shown,
      "scenes_first":list.mixed() && list.tree,
      "controls_first":list.leading==Some(InputGroup::Controlled) && list.tree,
      "open":state.open,"bindings":state.bindings,
      "root":list.selected.map(|v|v.root)
    }))
  }

  pub fn select_part(&mut self, selection: (Id, Id)) {
    if self.expanded_layer.as_ref() != Some(&selection) {
      self.motion_point = None;
    }
    self.expanded_layer = Some(selection);
    self.reveal_part();
  }

  pub fn reveal_part(&mut self) {
    let Some((scene, layer)) = &self.expanded_layer else {
      return;
    };
    let Ok(parts) = self.project.scene_parts(scene) else {
      return;
    };
    let mut cursor = parts.get(layer).and_then(|p| p.parent);
    if cursor.is_none() {
      return;
    }
    let state = self.navigation.parts.0.entry(scene.clone()).or_default();
    while let Some(parent) = cursor {
      state.open.insert(parent.clone());
      cursor = parts.get(parent).and_then(|p| p.parent);
    }
  }

  fn current_parts(&self, scene: &Id) -> Result<SceneParts<'_>> {
    ensure!(
      self.inspected_scene() == Some(scene),
      "inspect this scene first"
    );
    Ok(self.project.scene_parts(scene)?)
  }

  pub fn layer_tree(&mut self, scene: Id, enabled: bool) -> Result<()> {
    ensure!(
      self.inspected_scene() == Some(&scene)
        && self.part_list(&scene).is_some_and(|list| list.grouped),
      "inspect a scene with attachments, different inputs or staggered scenes"
    );
    self.navigation.parts.0.entry(scene).or_default().stack = !enabled;
    if enabled {
      self.reveal_part();
    }
    Ok(())
  }

  pub fn layer_branch(&mut self, scene: Id, layer: Id, open: bool) -> Result<()> {
    ensure!(
      self
        .current_parts(&scene)?
        .get(&layer)
        .is_some_and(|p| p.descendants > 0),
      "expected a layer with attached parts"
    );
    ensure!(
      self.part_list(&scene).is_some_and(|v| v.tree),
      "open the layer hierarchy first"
    );
    let branches = &mut self.navigation.parts.0.entry(scene).or_default().open;
    if open {
      branches.insert(layer);
    } else {
      branches.remove(&layer);
    }
    Ok(())
  }

  pub fn binding_details(&mut self, scene: Id, binding: Id, open: bool) -> Result<()> {
    ensure!(
      self
        .current_parts(&scene)?
        .bindings()
        .iter()
        .any(|b| b.id == binding),
      "unknown motion binding"
    );
    let bindings = &mut self.navigation.parts.0.entry(scene).or_default().bindings;
    if open {
      bindings.insert(binding);
    } else {
      bindings.remove(&binding);
    }
    Ok(())
  }
}

/// Repeated uses of one drawing can each have a distinct name. For an
/// unnamed instance preserve its local ID unless it matches its input.
pub fn part_label(project: &Project, layer: &Id, source: &Id, name: Option<&str>) -> String {
  if let Some(name) = name {
    return name.to_owned();
  }
  if layer == source
    && let Ok(e) = project.get(source)
  {
    e.name.clone()
  } else {
    layer.as_str().replace(['-', '_'], " ")
  }
}

pub fn part_name(project: &Project, scene: &Id, layer: &Id) -> String {
  project
    .scene_parts(scene)
    .ok()
    .and_then(|parts| parts.get(layer))
    .map_or_else(
      || layer.to_string(),
      |part| part_label(project, layer, part.source, part.name),
    )
}

#[cfg(test)]
mod tests {
  use super::*;
  use review_core::Span;

  #[test]
  fn layer_boundaries_remain_inside_short_and_offset_placements() {
    let grid = Time::new(1, 24).unwrap();
    let span = Span {
      start: Time::millis(10),
      duration: Time::millis(990),
    };
    let read = |time| LayerSample::new(span, Time::millis(time), grid);
    assert_eq!(read(9).edge, Some(LayerEdge::Entry));
    assert_eq!(read(9).at, span.start);
    assert_eq!(read(10).edge, None);
    assert_eq!(read(999).local, Time::millis(989));
    assert_eq!(read(1000).edge, Some(LayerEdge::Exit));
    assert_eq!(read(1000).at, grid.times(23).unwrap());
    assert_eq!(read(1300), read(1000));
    let end = Time::millis(1500);
    let narrow = Span {
      start: Time::millis(5),
      duration: Time::millis(1),
    };
    let sample = LayerSample::new(narrow, end, grid);
    assert_eq!(sample.at, narrow.start);
    assert_eq!(sample.local, Time::ZERO);
    assert_eq!(sample.edge, Some(LayerEdge::Exit));
  }
}
