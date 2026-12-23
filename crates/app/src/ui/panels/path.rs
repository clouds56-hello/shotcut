use super::*;
use review_core::Project;

/// Resolve each local ID in its own composition, including overlays.
/// A clip boundary may move the next part to a different scene.
pub(super) struct PartPath(Vec<String>);

impl PartPath {
  pub(super) fn new(project: &Project, owners: &[Id], layers: &[Id]) -> Self {
    debug_assert_eq!(owners.len(), layers.len());
    Self(
      owners
        .iter()
        .zip(layers)
        .map(|(owner, id)| {
          project
            .get(owner)
            .ok()
            .and_then(|entry| entry.object.layer(id))
            .map_or_else(
              || id.to_string(),
              |layer| crate::model::part_label(project, id, &layer.source, layer.name.as_deref()),
            )
        })
        .collect(),
    )
  }

  pub(super) fn under(mut self, parent: String) -> Self {
    self.0.insert(0, parent);
    self
  }

  pub(super) fn full(&self) -> String {
    self.0.join(" / ")
  }

  /// Keep the distinguishing part visible in a narrow inspector.
  /// The containing link or hint carries the complete path.
  pub(super) fn line(mut self, color: u32, size: f32) -> Div {
    let leaf = self.0.pop().unwrap_or_default();
    if self.0.is_empty() {
      return txt(leaf, color, size);
    }
    row()
      .gap_1()
      .overflow_hidden()
      .child(txt(self.full(), DIM, size))
      .child(txt("/", DIM, size).flex_none())
      .child(
        txt(leaf, color, size)
          .flex_none()
          .max_w(gpui::relative(0.62)),
      )
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn repeated_ids_resolve_in_their_own_scene_and_overlay() {
    let size = json!({"width":96,"height":64});
    let duration = Time::seconds(1);
    let layer = |source: &str, name: &str| {
      json!({
        "id":"part", "source":source, "name":name,
        "span":{"start":Time::ZERO, "duration":duration}, "transform":size
      })
    };
    let project = Project::default()
      .edit(
        &serde_json::from_value::<Vec<review_core::Edit>>(json!([
          {"op":"create","id":"ink","name":"Ink","object":{
            "kind":"media","path":"ink.png","media":{"kind":"image","size":size}
          }},
          {"op":"create","id":"face","name":"Head","object":{
            "kind":"scene_2d","size":size,"duration":duration,"layers":[layer("ink", "Lid")]
          }},
          {"op":"create","id":"actor","name":"Figure","object":{
            "kind":"scene_2d","size":size,"duration":duration,"layers":[layer("face", "Face")]
          }},
          {"op":"create","id":"shot","name":"Close","object":{
            "kind":"shot","source":"actor","size":size,"duration":duration,
            "post":[{"kind":"overlay","layer":layer("ink","Mask")}]
          }},
          {"op":"create","id":"film","name":"Cut","object":{
            "kind":"sequence","size":size,"frame_duration":{"ticks":1,"scale":24},
            "shots":[{"id":"one","shot":"shot"}]
          }}
        ]))
        .unwrap(),
      )
      .unwrap();
    let paths = project
      .occurrences(&"ink".parse().unwrap())
      .unwrap()
      .into_iter()
      .map(|usage| {
        PartPath::new(&project, &usage.layer_owners, &usage.layers)
          .under("Close".into())
          .full()
      })
      .collect::<Vec<_>>();
    assert!(paths.contains(&"Close / Face / Lid".to_owned()));
    assert!(paths.contains(&"Close / Mask".to_owned()));
  }
}
