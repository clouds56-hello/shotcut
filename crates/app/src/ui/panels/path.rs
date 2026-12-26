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

  /// Reusable groups often name their last layer identically. Reserve
  /// room for the immediate parent before truncating the outer path.
  fn labels(&self) -> (String, Option<&str>, &str) {
    match self.0.as_slice() {
      [rest @ .., parent, leaf] => (rest.join(" / "), Some(parent), leaf),
      [leaf] => (String::new(), None, leaf),
      [] => (String::new(), None, ""),
    }
  }

  pub(super) fn line(self, color: u32, size: f32) -> Div {
    let (prefix, parent, leaf) = self.labels();
    let Some(parent) = parent else {
      return txt(leaf.to_owned(), color, size);
    };
    let separator = || txt("/", DIM, size).flex_none();
    let pair = row()
      .gap_1()
      .overflow_hidden()
      .child(txt(parent.to_owned(), SOFT, size))
      .child(separator())
      .child(
        txt(leaf.to_owned(), color, size)
          .flex_none()
          .max_w(gpui::relative(0.62)),
      );
    if prefix.is_empty() {
      return pair;
    }
    row()
      .gap_1()
      .overflow_hidden()
      .child(txt(prefix, DIM, size))
      .child(separator())
      .child(pair.flex_none().max_w(gpui::relative(0.74)))
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn recurring_parts_keep_their_owner_and_full_hint() {
    let part = |parent: &str| PartPath(["Stage", "Cast", parent, "Hand"].map(String::from).into());
    let left = part("Left");
    let right = part("Right");
    assert_eq!(left.labels(), ("Stage / Cast".into(), Some("Left"), "Hand"));
    assert_eq!(
      right.labels(),
      ("Stage / Cast".into(), Some("Right"), "Hand")
    );
    assert_eq!(right.full(), "Stage / Cast / Right / Hand");
    assert_eq!(
      PartPath(vec!["Sky".into()]).labels(),
      (String::new(), None, "Sky")
    );
  }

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
