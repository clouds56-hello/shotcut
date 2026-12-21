//! Each pair of switches names its scope in the tooltip and accessibility
//! label. The group and the root drawing keep separate preview choices.
use super::*;
use crate::model::Switches;

#[derive(Clone, Copy)]
pub(super) struct LayerButtons<'a> {
  owner: &'a Id,
  layer: &'a review_core::Layer,
  members: Option<usize>,
  pub state: Switches,
}

impl<'a> LayerButtons<'a> {
  pub fn new(
    owner: &'a Id,
    layer: &'a review_core::Layer,
    members: Option<usize>,
    mask: &crate::model::VisibilityMask<'_>,
  ) -> Self {
    let scope = if members.is_some() {
      LayerScope::Branch
    } else {
      LayerScope::Layer
    };
    Self {
      owner,
      layer,
      members,
      state: mask.switches(&layer.id, scope),
    }
  }

  pub fn controls(self, view: &Review, cx: &mut Context<Review>) -> Div {
    let Self {
      owner,
      layer,
      members,
      state,
    } = self;
    if !layer.visible && members.is_none() {
      return div().flex_none().child(txt("Disabled", DIM, 10.));
    }
    let (prefix, scope, name) = match members {
      Some(n) => (
        "branch-",
        LayerScope::Branch,
        format!("{} · {}", layer.id, count_label(n, "part")),
      ),
      None if view.model.project.scene_parts(owner).is_err() => (
        "",
        LayerScope::Layer,
        format!("{} among overlays of {}", layer.id, view.model.label(owner)),
      ),
      None => ("", LayerScope::Layer, format!("layer {}", layer.id)),
    };
    let mut action = |id: &str, glyph, label: &str, active, mode| {
      let key = format!("{prefix}{id}-{owner}-{}", layer.id);
      let toggle = button(
        cx,
        SharedString::from(format!("{prefix}{id}/{owner}/{}", layer.id)),
        glyph,
        format!("{label} {name} in preview"),
        active,
        Action::PreviewLayer {
          owner: owner.clone(),
          layer: layer.id.clone(),
          scope,
          mode,
        },
      )
      .size(px(23.));
      view.trace_control(key, div().flex_none().child(toggle))
    };
    let solo = if state.solo {
      action(
        "solo",
        Icon::Solo,
        "End solo for",
        true,
        LayerMode::ClearSolo,
      )
    } else {
      action("solo", Icon::Solo, "Solo", false, LayerMode::Solo)
    };
    let eye = if state.shown() {
      action("eye", Icon::Eye, "Hide", false, LayerMode::Hidden)
    } else {
      let verb = if state.excluded {
        "Exit solo and show"
      } else {
        "Show"
      };
      action("eye", Icon::Hidden, verb, state.hidden, LayerMode::Shown)
    };
    row().flex_none().gap(px(3.)).child(solo).child(eye)
  }

  pub fn root(self, view: &Review, cx: &mut Context<Review>) -> Div {
    row()
      .h(px(26.))
      .gap_1()
      .child(Icon::Layers.draw(SOFT, 13.))
      .child(txt("This layer only", SOFT, 11.))
      .child(space())
      .child(self.controls(view, cx))
  }
}
