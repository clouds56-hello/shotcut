//! Different ways to find a part without changing the stack or its timing.
use super::*;
use crate::model::{PartList, PartRow, part_name};
use review_core::Attachment;

impl Review {
  pub(super) fn hierarchy_button(
    &self,
    scene: &Id,
    list: PartList<'_>,
    cx: &mut Context<Self>,
  ) -> Div {
    if !list.grouped {
      return div();
    }
    let tree = list.tree;
    let toggle = picture_button(
      cx,
      "layer-tree",
      Icon::Hierarchy,
      if tree {
        "Show layers in stack order"
      } else if list.mixed() {
        "Show current characters and scenes first"
      } else {
        "Group parts by attachment"
      },
      tree,
      Action::LayerTree {
        scene: scene.clone(),
        enabled: !tree,
      },
    )
    .size(px(23.));
    self.trace_control("layer-tree", div().flex_none().child(toggle))
  }

  pub(super) fn part_row(
    &self,
    scene: &Id,
    row_data: PartRow<'_>,
    layer: Div,
    cx: &mut Context<Self>,
  ) -> Div {
    let PartRow { part, open, folded } = row_data;
    let title = part_name(self.preview.shown_project(&self.model), scene, part.layer);
    let depth = part.depth.min(4) as f32;
    let mut line = row().w_full().flex_none().pl(px(depth * 5.)).gap(px(2.));
    if part.descendants > 0 {
      let id = SharedString::from(format!("branch/{scene}/{}", part.layer));
      let tip = format!(
        "{} {} under {title}",
        if open { "Fold" } else { "Show" },
        count_label(part.descendants, "part")
      );
      let toggle = picture_button(
        cx,
        id,
        if open { Icon::Down } else { Icon::Arrow },
        tip,
        open,
        Action::LayerBranch {
          scene: scene.clone(),
          layer: part.layer.clone(),
          open: !open,
        },
      )
      .size(px(18.));
      line = line.child(self.trace_control(
        format!("branch-{}", part.layer),
        div().flex_none().child(toggle),
      ));
    } else if part.parent.is_some() {
      line = line.child(
        div()
          .w(px(9.))
          .h(px(10.))
          .flex_none()
          .border_l_1()
          .border_b_1()
          .border_color(rgb(EDGE)),
      );
    }
    let layer = column().flex_1().min_w_0().child(layer);
    let line = line.child(layer);
    let mut block = column().w_full().flex_none().child(line);
    if let Some(id) = folded {
      let name = part_name(self.preview.shown_project(&self.model), scene, id);
      let action = Action::LayerDetails {
        scene: scene.clone(),
        layer: Some(id.clone()),
        placement: None,
      };
      let link = clickable("folded-selection", format!("Reveal {name} under {title}"))
        .h(px(23.))
        .gap_1()
        .pl(px(depth * 5. + 18.))
        .rounded(px(4.))
        .hover(|s| s.bg(rgb(HOVER)))
        .child(Icon::Hierarchy.draw(MINT, 13.))
        .child(txt("Selected", SOFT, 10.))
        .child(txt(name, MINT, 11.))
        .on_click(cx.listener(move |v, _, w, c| v.apply_displayed(action.clone(), w, c)));
      block =
        block.child(self.trace_control("folded-selection", div().w_full().flex_none().child(link)));
    }
    block
  }

  pub(super) fn attachment_reading(
    &self,
    scene: &Id,
    part: review_core::ScenePart<'_>,
    cx: &mut Context<Self>,
  ) -> Div {
    let timing = self.model.source.is_none() && !self.model.reference_only();
    let tracks = |key, cx: &mut Context<Self>| {
      row()
        .w_full()
        .flex_none()
        .gap_1()
        .child(Icon::Hierarchy.draw(BLUE, 12.))
        .child(txt(
          format!("This group · {}", count_label(part.descendants + 1, "part")),
          SOFT,
          11.,
        ))
        .child(space())
        .child(self.branch_button(key, scene, part.layer, cx))
    };
    let Some(link) = part.via else {
      return if timing {
        tracks("part-tracks", cx)
      } else {
        div()
      };
    };
    let label = match link {
      Attachment::Parent => "Parented",
      Attachment::Follow => "Following",
      Attachment::IkRoot => "IK upper",
      Attachment::IkJoint => "IK lower",
    };
    let name = part_name(self.preview.shown_project(&self.model), scene, part.root);
    let jump = Action::LayerDetails {
      placement: None,
      scene: scene.clone(),
      layer: Some(part.root.clone()),
    };
    let root = clickable(
      "root-pose",
      format!("Inspect root · {name}    {}", part.root),
    )
    .flex_1()
    .min_w_0()
    .h(px(21.))
    .gap_1()
    .rounded(px(4.))
    .hover(|s| s.bg(rgb(HOVER)))
    .child(Icon::Hierarchy.draw(BLUE, 12.))
    .child(txt(name, BLUE, 11.))
    .child(Icon::Arrow.draw(BLUE, 11.))
    .on_click(cx.listener(move |v, _, w, c| v.apply_displayed(jump.clone(), w, c)));
    let affiliation = row()
      .w_full()
      .flex_none()
      .gap_1()
      .child(self.trace_control("root-pose", div().flex_1().min_w_0().child(root)))
      .child(txt(label, SOFT, 11.).flex_none())
      .when(timing, |line| {
        line.child(self.branch_button("part-tracks", scene, part.root, cx))
      });
    column()
      .w_full()
      .flex_none()
      .child(affiliation)
      .when(timing && part.descendants > 0, |c| {
        c.child(tracks("subtree-tracks", cx))
      })
  }
}
