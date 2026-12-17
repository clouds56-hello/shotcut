//! A paired source view uses the same decode clock as version comparison.
//! Only the monitor gets this second plan. The output and the stored edit
//! continue to use the unmodified Program plan and soundtrack.
use super::layers::measured;
use super::*;
use crate::render::{Plan, View};
use std::sync::Arc;

impl Review {
  pub(in crate::review) fn layer_comparison(&self) -> Option<&str> {
    if self.monitor_view() != View::Program
      || self.preview.is_none()
      || self.comparison.active()
      || self.comparing_versions()
    {
      return None;
    }
    let id = self.tape.layers.compared.as_deref()?;
    let stage = self.tape.recipe.scene.as_ref()?;
    (id == "primary" || stage.tracks.iter().any(|t| t.id == id)).then_some(id)
  }

  pub(in crate::review) fn layer_reference(&self, program: &Plan) -> Option<drafts::Reference> {
    let id = self.layer_comparison()?;
    let mut plan = program.clone();
    plan.music = None;
    plan.recipe.look = Default::default();
    if id == "primary" {
      plan.recipe.scene = None;
    } else {
      let mut t = plan
        .recipe
        .scene
        .as_mut()?
        .tracks
        .iter()
        .find(|t| t.id == id)?
        .clone();
      t.hidden = false;
      for p in &mut t.placements {
        p.surface = Default::default()
      }
      let mut stage = Stage::default();
      stage.primary.hidden = true;
      stage.tracks.push(t);
      plan.recipe.scene = Some(Box::new(stage));
    }
    Some(drafts::Reference::aligned(plan))
  }

  pub(super) fn compare_layer(&mut self, track: Option<String>, cx: &mut Context<Self>) {
    self.tape.layers.compared = track;
    self.set_monitor_view(View::Program, cx)
  }

  pub(super) fn layer_compare_button(
    &self,
    selected: &str,
    cx: &Context<Self>,
  ) -> Option<Stateful<Div>> {
    let stage = self.tape.recipe.scene.as_ref()?;
    let id = if selected == "primary" {
      "primary"
    } else {
      &stage
        .tracks
        .iter()
        .find(|t| t.at(self.scene_time()).is_some_and(|p| p.id == selected))?
        .id
    };
    let active = self.layer_comparison() == Some(id);
    let target = (!active).then(|| id.to_owned());
    let button = icon_button(
      "scene-compare",
      Icon::Compare,
      active,
      if active {
        "Close layer comparison"
      } else {
        "Compare this input with Program at the same time"
      },
    );
    Some(
      measured(self, "scene-compare", button).on_click(cx.listener(move |v, _, w, cx| {
        v.compare_layer(target.clone(), cx);
        v.focus_player(w, cx);
      })),
    )
  }

  pub(in crate::review) fn layer_pair(
    &self,
    program: Option<&Arc<gpui::RenderImage>>,
    source: Option<&Arc<gpui::RenderImage>>,
    error: Option<&str>,
    cx: &Context<Self>,
  ) -> Div {
    let track = self.layer_comparison().unwrap();
    let stage = self.tape.recipe.scene.as_ref().unwrap();
    let layer = stage.tracks.iter().enumerate().find(|(_, t)| t.id == track);
    let gap = layer.is_some_and(|(_, t)| t.at(self.scene_time()).is_none());
    let label = layer.map_or_else(
      || "V1 · Before layers".to_string(),
      |(i, t)| {
        let name = t
          .at(self.scene_time())
          .map_or("Gap", |p| super::layers::name(t, p));
        format!("V{} · {name}", i + 2)
      },
    );
    let pane = |label: String, picture: Option<&Arc<gpui::RenderImage>>, active: bool| {
      let body = match (error, picture) {
        (Some(e), _) => player_message(e.to_owned()),
        _ if gap && !active => {
          player_message(format!("No input at {}", format_time(self.scene_time())))
        }
        (_, Some(image)) => still_image(image.clone()),
        _ => player_message("Preparing comparison…"),
      };
      div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.))
        .h_full()
        .bg(rgb(BASE))
        .child(
          div()
            .flex()
            .items_center()
            .px_2()
            .h(px(26.))
            .flex_none()
            .text_size(px(11.))
            .text_color(rgb(if active { ACCENT } else { TEXT }))
            .child(super::view::info(label))
            .when(active, |d| {
              d.child(
                measured(
                  self,
                  "scene-compare-close",
                  icon_button(
                    "scene-compare-close",
                    Icon::Close,
                    false,
                    "Return to Program",
                  )
                  .w(px(24.))
                  .h(px(24.)),
                )
                .on_click(cx.listener(|v, _, _, cx| v.compare_layer(None, cx))),
              )
            }),
        )
        .child(
          div()
            .flex_1()
            .min_h(px(0.))
            .relative()
            .overflow_hidden()
            .child(body),
        )
    };
    div()
      .absolute()
      .inset_0()
      .flex()
      .gap(px(1.))
      .bg(rgb(BORDER))
      .child(pane(label, source, false))
      .child(pane(
        format!("Program · {}", format_time(self.scene_time())),
        program,
        true,
      ))
  }
}
