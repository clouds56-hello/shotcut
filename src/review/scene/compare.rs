//! A paired source view uses the same decode clock as version comparison.
//! Only the monitor gets this second plan. The output and the stored edit
//! continue to use the unmodified Program plan and soundtrack.
use super::layers::measured;
use super::navigation::Controls;
use super::*;
use crate::render::{Plan, View};
use std::sync::Arc;

// The proposed edit lives only in this reference. A child edit must
// never replace it under the playhead. Parent edits invalidate it.
pub(super) struct PinPreview {
  pub(super) id: String,
  track: String,
  source: String,
  from: u64,
  range: std::ops::Range<u64>,
  pub(super) revision: u64,
  plan: Plan,
}

impl layers::Selection {
  pub(in crate::review) fn clear_pair(&mut self) -> bool {
    let preview = self.pin_preview.take();
    self.compared.take().is_some() || preview.is_some()
  }
}

impl Review {
  pub(in crate::review) fn clear_layer_pair(&mut self) -> bool {
    self.tape.layers.clear_pair()
  }

  pub(in crate::review) fn pin_preview_state(&self) -> Option<Value> {
    self.layer_comparison()?;
    let p = self.tape.layers.pin_preview.as_deref()?;
    let head = self.drafts.book.head_revision(&p.source);
    Some(
      json!({"id":p.id,"sequence_id":p.source,"pinned":p.from,"preview":p.revision,"head":head,"stale":head!=Some(p.revision)}),
    )
  }

  pub(super) fn preview_pin(
    &mut self,
    id: &str,
    revision: u64,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let mut plan = self.render_plan(None, false)?;
    let stage = plan
      .recipe
      .scene
      .as_deref_mut()
      .ok_or("Open a composition first.")?;
    let track = stage
      .tracks
      .iter()
      .find(|t| t.at(self.scene_time()).is_some_and(|p| p.id == id))
      .ok_or("Move the playhead inside this pin.")?
      .id
      .clone();
    let item = stage.placement_mut(id)?;
    let range = item.start_ms..item.end_ms;
    let Source::Sequence { snapshot } = &mut item.source else {
      return Err("This input is no longer a sequence.".into());
    };
    let source = snapshot.sequence_id.clone();
    let from = snapshot.revision;
    **snapshot = self
      .drafts
      .book
      .pinned(&self.clips_dir, &source, Some(revision))?;
    stage.validate()?;
    stage
      .check_assets(&self.clips_dir)
      .map_err(|e| e.to_string())?;
    plan.stack = crate::render::Bindings::compile(
      &plan.recipe,
      &self.library.clips,
      self
        .source_dir
        .as_deref()
        .ok_or("Choose a source folder.")?,
      &self.clips_dir,
      self.tape.sequence_id.as_deref(),
    )?;
    plan.music = None;
    let a = &mut self.tape.layers;
    a.error = None;
    a.picker = Default::default();
    a.compared = None;
    a.pin_preview = Some(Box::new(PinPreview {
      id: id.into(),
      track,
      source,
      from,
      range,
      revision,
      plan,
    }));
    self.set_monitor_view(View::Program, cx);
    Ok(())
  }

  pub(in crate::review) fn layer_comparison(&self) -> Option<&str> {
    if self.monitor_view() != View::Program
      || self.preview.is_none()
      || self.comparison.active()
      || self.comparing_versions()
    {
      return None;
    }
    if let Some(pin) = &self.tape.layers.pin_preview {
      return Some(&pin.track);
    }
    let id = self.tape.layers.compared.as_deref()?;
    let stage = self.tape.recipe.scene.as_ref()?;
    (id == "primary" || stage.tracks.iter().any(|t| t.id == id)).then_some(id)
  }

  pub(in crate::review) fn layer_reference(&self, program: &Plan) -> Option<drafts::Reference> {
    let id = self.layer_comparison()?;
    if let Some(pin) = &self.tape.layers.pin_preview {
      return Some(drafts::Reference::pin(pin.plan.clone(), pin.range.clone()));
    }
    self
      .isolated_track(program.clone(), id)
      .map(drafts::Reference::input)
  }

  fn isolated_track(&self, mut plan: Plan, id: &str) -> Option<Plan> {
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
    Some(plan)
  }

  pub(super) fn compare_layer(&mut self, track: Option<String>, cx: &mut Context<Self>) {
    self.tape.layers.picker = Default::default();
    self.tape.layers.pin_preview = None;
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
    let active = self.tape.layers.pin_preview.is_none() && self.layer_comparison() == Some(id);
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
    let pin = self.tape.layers.pin_preview.as_deref();
    let gap = layer.is_some_and(|(_, t)| t.at(self.scene_time()).is_none());
    let label = layer.map_or_else(
      || "V1 · Before layers".to_string(),
      |(i, t)| {
        let input = match pin {
          Some(pin) => t.placements.iter().find(|p| p.id == pin.id),
          None => t.at(self.scene_time()),
        };
        let name = input.map_or("Gap", |p| super::layers::name(t, p));
        format!("V{} · {name}", i + 2)
      },
    );
    let mut program_label = format!(
      "{} · {}",
      self
        .scene_preview_label()
        .filter(|_| !self.moving_layer())
        .unwrap_or("Program"),
      format_time(self.scene_time())
    );
    let label = if let Some(p) = pin {
      program_label = format!(
        "Program · Pin r{} · {}",
        p.from,
        format_time(self.scene_time())
      );
      let status = match self.drafts.book.head_revision(&p.source) {
        Some(head) if head != p.revision => format!(" · Now r{head}"),
        None => " · Offline".to_string(),
        _ => String::new(),
      };
      format!("Preview r{}{status} · {label}", p.revision)
    } else {
      label
    };
    if stage.all_hidden_at(self.scene_time()) {
      program_label = format!(
        "Program · All layers hidden · {}",
        format_time(self.scene_time())
      );
    }
    let outside = pin.is_some_and(|p| !p.range.contains(&self.scene_time()));
    let isolated = layer.is_some() && pin.is_none() && !gap;
    let pane = |label: String, picture: Option<&Arc<gpui::RenderImage>>, active: bool| {
      let body = match (error, picture) {
        (Some(e), _) => player_message(e.to_owned()),
        _ if outside && !active => player_message("Outside the previewed pin"),
        _ if gap && !active => {
          player_message(format!("No input at {}", format_time(self.scene_time())))
        }
        (_, Some(image)) if !active && isolated => {
          self.layer_picture(self.tape.layers.background.input(image.clone()), false, cx)
        }
        (_, Some(image)) => self.layer_picture(still_image(image.clone()), active, cx),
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
            .when(!active && isolated, |d| {
              d.child(self.layer_background_buttons(cx))
            })
            .when(!active && (gap || outside), |d| {
              d.children(self.placement_button(false, Controls::Monitor, cx))
                .children(self.placement_button(true, Controls::Monitor, cx))
            })
            .when(!active && pin.is_some() && !outside, |d| {
              d.children(self.difference_button(cx))
            })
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
      .child(pane(program_label, program, true))
  }
}
