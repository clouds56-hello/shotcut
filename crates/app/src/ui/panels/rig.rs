//! Local channels, scene relationships and their solved result are
//! different quantities. Show all three without editing the document.
use super::*;
use crate::model::{LayerEdge, LayerSample};
mod pose;
use review_core::{
  BindingMode, Constraint, LayerPose, LinkKind, Motion, ScenePose, Stage, Transform,
};

pub(super) fn point_label(target: &review_core::Anchor) -> Div {
  let name = match target.space {
    review_core::AnchorSpace::Surface => "Surface UV",
    review_core::AnchorSpace::Rigid if target.depth == 0.5 => "Rigid UV",
    review_core::AnchorSpace::Rigid => "Rigid UVW",
  };
  let [u, v] = target.uv.map(|x| x * 100.);
  let mut coords = format!("{u:.1}%  {v:.1}%");
  if target.depth != 0.5 {
    coords.push_str(&format!("  {:.1}%", target.depth * 100.));
  }
  field(name, coords)
}

fn morph_row(morph: &review_core::Morph, sample: &review_core::MorphSample) -> Div {
  let count = morph.part_count();
  let noun = if count == 1 { "part" } else { "parts" };
  row()
    .gap_1()
    .flex_none()
    .h(px(38.))
    .child(
      column()
        .min_w_0()
        .flex_1()
        .child(
          row()
            .gap_1()
            .when(morph.control.is_some(), |r| {
              r.child(Icon::Link.draw(BLUE, 11.))
            })
            .child(strong(morph.label().to_owned(), TEXT, 11.)),
        )
        .child(txt(
          match morph.control {
            Some(range) => format!("Public {}…{} · {count} {noun}", range.min, range.max),
            None => format!("{} · {count} {noun} · ×{:.2}", morph.id, sample.strength),
          },
          SOFT,
          10.5,
        )),
    )
    .child(mono(
      format!("{:+.3}", sample.weight),
      if sample.strength == 0. { DIM } else { MINT },
      11.,
    ))
}

impl Review {
  pub(super) fn instance_controls(
    &self,
    owner: &Id,
    layer: &Id,
    clock: LayerSample,
    cx: &mut Context<Self>,
  ) -> Option<Div> {
    let project = self.preview.shown_project(&self.model);
    let sample = project.layer_controls(owner, layer, clock.at).ok()??;
    if sample.controls.is_empty() {
      return None;
    }
    let (title, color) = match clock.edge {
      None => ("Scene controls", SOFT),
      Some(LayerEdge::Entry) => ("At entry", AMBER),
      Some(LayerEdge::Exit) => ("At exit", AMBER),
    };
    let name = crate::model::label_in(project, &sample.scene);
    let key = format!("control-source-{owner}-{layer}");
    let action = Action::InspectInput {
      id: sample.scene,
      at: sample.scene_at,
    };
    let link = clickable(
      SharedString::from(key.clone()),
      format!(
        "Open shared scene {name} at {} with its default motion",
        seconds(sample.scene_at)
      ),
    )
    .gap_1()
    .w_full()
    .min_w_0()
    .rounded(px(4.))
    .py(px(3.))
    .hover(|s| s.bg(rgb(HOVER)))
    .child(Icon::Link.draw(BLUE, 13.))
    .child(strong(name, BLUE, 11.))
    .child(space())
    .child(mono(seconds(sample.scene_at), SOFT, 10.).flex_none())
    .child(Icon::Arrow.draw(BLUE, 12.))
    .on_click(cx.listener(move |v, _, w, c| v.apply_displayed(action.clone(), w, c)));
    let mut body = column()
      .flex_none()
      .bg(rgb(HEADER))
      .rounded(px(5.))
      .px_2()
      .py_1()
      .gap_1()
      .child(self.trace_control(key, div().w_full().child(link)))
      .child(
        row()
          .child(txt(title, color, 10.5))
          .child(space())
          .child(txt("Default", DIM, 10.).w(px(49.)).flex_none().text_right())
          .child(txt("Here", SOFT, 10.).w(px(49.)).flex_none().text_right()),
      );
    for control in sample.controls {
      let override_color = if control.custom.is_some() { MINT } else { SOFT };
      let detail = match &control.custom {
        Some(review_core::Scalar::Constant(_)) => "Fixed on this layer".to_owned(),
        Some(review_core::Scalar::Curve { keys }) => format!(
          "{} on this layer at {}",
          count_label(keys.len(), "key"),
          seconds(sample.local)
        ),
        None => "Follows shared motion".to_owned(),
      };
      let axis = pose::single_axis(&control);
      let mut hint = format!(
        "{} · {}…{} · {detail}\nDefault {:+.3}   Here {:+.3} × {} = {:+.3}",
        control.name,
        control.range.min,
        control.range.max,
        control.authored,
        control.value,
        control.strength,
        control.weight
      );
      for (part, target) in &control.pose_targets {
        for (property, amount) in target.channels() {
          let shift = pose::delta(property, amount * control.weight);
          hint.push_str(&format!("\n{part} · {property:?} offset {shift}"));
        }
      }
      let custom = control.custom.is_some();
      let keyed = control.custom.is_some_and(|v| !v.keys().is_empty());
      let value = |num: f64, color| {
        let label = match axis {
          Some((property, amount)) => pose::delta(property, num * amount),
          None => format!("{num:+.3}"),
        };
        mono(label, color, 10.5).w(px(49.)).flex_none().text_right()
      };
      let line = row()
        .w_full()
        .h(px(17.))
        .gap_1()
        .when(keyed, |r| r.child(Icon::Curves.draw(MINT, 11.)))
        .when(custom && !keyed, |r| r.child(Icon::Pin.draw(MINT, 11.)))
        .child(txt(control.name, TEXT, 11.))
        .child(space())
        .child(value(control.authored, DIM))
        .child(value(control.value, override_color));
      let id = SharedString::from(format!("control-{owner}-{layer}-{}", control.id));
      body = body.child(icons::hinted(line, id, hint.clone()).aria_label(hint));
    }
    Some(body)
  }

  pub(super) fn related_layer(
    &self,
    id: impl Into<ElementId>,
    role: &'static str,
    scene: &Id,
    layer: &Id,
    cx: &mut Context<Self>,
  ) -> Div {
    let target = layer.clone();
    let scene = scene.clone();
    let name = crate::model::part_name(self.preview.shown_project(&self.model), &scene, layer);
    let link = clickable(id, format!("Inspect {role} · {name}    {layer}"))
      .h(px(23.))
      .w_full()
      .gap_1()
      .rounded(px(4.))
      .hover(|s| s.bg(rgb(HOVER)))
      .child(txt(role, SOFT, 11.).flex_none())
      .child(space())
      .child(txt(name, BLUE, 11.))
      .child(Icon::Arrow.draw(BLUE, 11.))
      .on_click(cx.listener(move |v, _, w, c| {
        v.apply_displayed(
          Action::LayerDetails {
            placement: None,
            scene: scene.clone(),
            layer: Some(target.clone()),
          },
          w,
          c,
        )
      }));
    self.trace_control(
      format!("related-{role}-{layer}"),
      div().w_full().flex_none().child(link),
    )
  }

  pub(super) fn rig_details(
    &self,
    s: &Stage,
    pose: &ScenePose,
    list: crate::model::PartList<'_>,
    cx: &mut Context<Self>,
  ) -> Div {
    if s.rig.is_empty() {
      return div();
    }
    let mut panel = section().child(
      row()
        .child(heading(Icon::Animation, "Motion"))
        .child(space())
        .child(mono(seconds(pose.at), SOFT, 11.))
        .when(!s.layers.is_empty(), |r| {
          r.child(self.scene_jump(SceneSection::Motion, SceneSection::Layers, cx))
        }),
    );
    for (i, b) in s.rig.bindings.iter().enumerate() {
      let local = b.span.local(pose.at).ok().flatten();
      let at = b
        .offset
        .sample_plus(local.unwrap_or_default())
        .unwrap_or(b.offset);
      let (name, asset) = match &b.motion {
        Motion::Inline { .. } | Motion::Input { .. } => ("Embedded".to_owned(), None),
        Motion::Asset { id } => (
          crate::model::label_in(self.preview.shown_project(&self.model), id),
          Some(id),
        ),
      };
      let style = if b.mode == BindingMode::Relative {
        "Relative"
      } else {
        "Absolute"
      };
      let label = if local.is_some() {
        seconds(at)
      } else {
        format!("At {}", seconds(b.span.start))
      };
      let opened = list.binding_open(&b.id);
      let toggle = picture_button(
        cx,
        ("binding", i),
        if opened { Icon::Down } else { Icon::Arrow },
        format!(
          "{} roles in {}",
          if opened { "Collapse" } else { "Inspect" },
          b.id
        ),
        opened,
        Action::BindingDetails {
          scene: pose.scene.clone(),
          binding: b.id.clone(),
          open: !opened,
        },
      )
      .size(px(19.));
      let mut line = row()
        .gap_1()
        .flex_none()
        .h(px(44.))
        .child(self.trace_control(format!("binding-{}", b.id), div().flex_none().child(toggle)))
        .child(
          column()
            .min_w_0()
            .flex_1()
            .child(strong(name, if local.is_some() { TEXT } else { DIM }, 12.))
            .child(txt(format!("{}  ·  {style}", b.id), SOFT, 10.5)),
        )
        .child(mono(label, if local.is_some() { MINT } else { DIM }, 10.5));
      if let Some(id) = asset {
        let cue = picture_button(
          cx,
          ("cue", i),
          Icon::Animation,
          format!("Inspect curves for {} at {}", b.id, elapsed(at)),
          false,
          Action::InspectInput { id: id.clone(), at },
        )
        .size(px(23.));
        line =
          line.child(self.trace_control(format!("cue-{}", b.id), div().flex_none().child(cue)));
      }
      if opened {
        let mut block = column().flex_none().child(line);
        for (role, target) in &b.targets {
          let name =
            crate::model::part_name(self.preview.shown_project(&self.model), &pose.scene, target);
          let action = Action::LayerDetails {
            scene: pose.scene.clone(),
            layer: Some(target.clone()),
            placement: None,
          };
          let id = SharedString::from(format!("role/{}/{}", b.id, role));
          let link = clickable(
            id,
            format!("Inspect {name} · {role} in {}    {target}", b.id),
          )
          .h(px(24.))
          .w_full()
          .pl(px(22.))
          .gap_1()
          .rounded(px(4.))
          .hover(|s| s.bg(rgb(HOVER)))
          .child(txt(role.to_string(), SOFT, 11.))
          .child(space())
          .child(txt(name, BLUE, 11.))
          .child(Icon::Arrow.draw(BLUE, 11.))
          .on_click(cx.listener(move |v, _, w, c| v.apply_displayed(action.clone(), w, c)));
          block = block.child(self.trace_control(
            format!("role-{}-{role}", b.id),
            div().w_full().flex_none().child(link),
          ));
        }
        panel = panel.child(
          self
            .detail_scroll()
            .section(format!("binding-{}", b.id).into(), block),
        );
      } else {
        panel = panel.child(line);
      }
    }
    if !s.rig.morphs.is_empty() {
      panel = panel.child(field("Morphs", s.rig.morphs.len().to_string()));
      for (morph, sample) in s.rig.morphs.iter().zip(&pose.morphs) {
        panel = panel.child(morph_row(morph, sample));
      }
    }
    if !s.rig.constraints.is_empty() {
      panel = panel.child(field("Constraints", s.rig.constraints.len().to_string()));
    }
    for link in &pose.links {
      if link.kind == LinkKind::Unreachable {
        let short = (link.to[0] - link.from[0]).hypot(link.to[1] - link.from[1]);
        panel = panel.child(strong(
          format!("{}  ·  {:.1} px beyond reach", link.layer, short),
          RED,
          11.,
        ));
      }
    }
    panel
  }

  pub(super) fn pose_details(
    &self,
    s: &Stage,
    layer: &LayerPose,
    pose: &ScenePose,
    spatial: Option<&Object>,
    cx: &mut Context<Self>,
  ) -> Div {
    let mut panel = column()
      .flex_none()
      .bg(rgb(HEADER))
      .rounded(px(5.))
      .px_2()
      .py_1()
      .gap_1()
      .child(self.pose_table(layer, spatial));
    for (morph, sample) in s.rig.morphs.iter().zip(&pose.morphs) {
      if morph.drives(&layer.layer) {
        panel = panel.child(morph_row(morph, sample));
        if let Some(target) = morph.vertex_targets.get(&layer.layer) {
          panel = panel.child(field("Model vertices", target.offsets.len().to_string()));
        }
        if let Some(target) = morph.pose_targets.get(&layer.layer) {
          for (axis, amount) in target.channels() {
            panel = panel.child(field(
              format!("{axis:?} offset"),
              pose::delta(axis, amount * sample.weight),
            ));
          }
        }
      }
    }
    for cue in &layer.cues {
      panel = panel.child(field(
        format!("{} · {}", cue.binding, cue.target),
        seconds(cue.at),
      ));
    }
    let mut count = 0usize;
    let mut linked = |el: Div, role: &'static str, to: &Id| {
      count += 1;
      el.child(self.related_layer(("related", count), role, &pose.scene, to, cx))
    };
    let at = |mut panel: Div, target: &review_core::Anchor| {
      panel = panel.child(point_label(target));
      if target.space == review_core::AnchorSpace::Surface
        && let Ok(p) = pose.point(target)
      {
        panel = panel.child(field("World", spatial::xyz(p)));
      }
      panel
    };
    let id = &layer.layer;
    for c in &s.rig.constraints {
      panel = match c {
        Constraint::Parent { layer, target, .. } if layer == id => {
          at(linked(panel, "Parent", &target.layer), target)
        }
        Constraint::Follow { layer, target, .. } if layer == id => {
          at(linked(panel, "Follows", &target.layer), target)
        }
        Constraint::LookAt { layer, target, .. } if layer == id => {
          at(linked(panel, "Aims at", &target.layer), target)
        }
        Constraint::TwoBoneIk {
          upper,
          lower,
          root,
          goal,
          bend,
        } if upper == id || lower == id => {
          let mut result = at(linked(panel, "IK root", &root.layer), root);
          result = at(linked(result, "Goal", &goal.layer), goal);
          result = if upper == id {
            linked(result, "Lower", lower)
          } else {
            linked(result, "Upper", upper)
          };
          result.child(field("Bend", format!("{bend:?}")))
        }
        _ => panel,
      };
    }
    panel
  }
}
