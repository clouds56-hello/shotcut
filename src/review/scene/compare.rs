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

// Invert each placement's effective visibility in a private render plan.
// A muted track can contain muted placements. Both switches have to
// be open to see what any one of these placements would contribute.
fn reverse_visibility(track: &mut Track) {
  for p in &mut track.placements {
    p.surface.hidden = !(track.hidden || p.surface.hidden);
  }
  track.hidden = false;
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum Contribution {
  With,
  Without,
  Gap,
}

impl layers::Selection {
  pub(in crate::review) fn clear_pair(&mut self) -> bool {
    self.contribution = false;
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
    a.contribution = false;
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
    (id == "primary"
      || self
        .tape
        .recipe
        .scene
        .as_ref()
        .is_some_and(|stage| stage.tracks.iter().any(|t| t.id == id)))
    .then_some(id)
  }

  pub(in crate::review) fn layer_contribution(&self) -> Option<Contribution> {
    let id = self.layer_comparison()?;
    if !self.tape.layers.contribution || self.tape.layers.pin_preview.is_some() {
      return None;
    }
    let stage = self.tape.recipe.scene.as_deref()?;
    let hidden = if id == "primary" {
      stage.primary.hidden
    } else {
      let t = stage.tracks.iter().find(|t| t.id == id)?;
      let Some(p) = t.at(self.scene_time()) else {
        return Some(Contribution::Gap);
      };
      t.hidden || p.surface.hidden
    };
    Some(if hidden {
      Contribution::With
    } else {
      Contribution::Without
    })
  }

  pub(in crate::review) fn layer_reference(&self, program: &Plan) -> Option<drafts::Reference> {
    let id = self.layer_comparison()?;
    if let Some(pin) = &self.tape.layers.pin_preview {
      return Some(drafts::Reference::pin(pin.plan.clone(), pin.range.clone()));
    }
    let mut plan = program.clone();
    plan.music = None;
    let track = if id == "primary" {
      None
    } else {
      Some(
        plan
          .recipe
          .scene
          .as_ref()?
          .tracks
          .iter()
          .position(|t| t.id == id)?,
      )
    };
    if self.tape.layers.contribution {
      let stage = plan.recipe.scene.as_mut()?;
      if let Some(i) = track {
        reverse_visibility(&mut stage.tracks[i]);
      } else {
        stage.primary.hidden = !stage.primary.hidden;
      }
      return Some(drafts::Reference::layer(plan, track, false));
    }

    plan.recipe.look = Default::default();
    if let Some(i) = track {
      let mut t = plan.recipe.scene.take()?.tracks.swap_remove(i);
      t.hidden = false;
      for p in &mut t.placements {
        p.surface = Default::default()
      }
      let mut stage = Stage::default();
      stage.primary.hidden = true;
      stage.tracks.push(t);
      plan.recipe.scene = Some(Box::new(stage));
    } else {
      plan.recipe.scene = None;
    }
    Some(drafts::Reference::layer(plan, track.map(|_| 0), true))
  }

  pub(in crate::review) fn close_input_comparison(&mut self, cx: &mut Context<Self>) {
    self.compare_layer(None, cx)
  }

  pub(super) fn compare_layer(&mut self, track: Option<String>, cx: &mut Context<Self>) {
    let point = if track.is_none() && self.layer_comparison().is_some() {
      self.tape.layers.picker.take_point(self.media_generation)
    } else {
      None
    };
    self.tape.layers.picker = Default::default();
    self.tape.layers.pin_preview = None;
    self.tape.layers.contribution &= track.is_some();
    self.tape.layers.compared = track;
    self.set_monitor_view(View::Program, cx);
    self
      .tape
      .layers
      .picker
      .return_point(point, self.media_generation);
  }

  pub(super) fn compare_visibility(
    &mut self,
    track: String,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.layer_comparison() == Some(&track) && self.tape.layers.contribution {
      self.compare_layer(None, cx);
    } else {
      let Some(stage) = self.tape.recipe.scene.as_deref() else {
        return;
      };
      let target = if track == "primary" {
        "primary"
      } else {
        let Some(t) = stage.tracks.iter().find(|t| t.id == track) else {
          return;
        };
        let Some(p) = t.at(self.scene_time()).or_else(|| t.placements.first()) else {
          return;
        };
        &p.id
      }
      .to_owned();
      self.close_outputs(cx);
      self.set_panels(None, Some(true));
      self.tape.layers.focus(target);
      self.tape.layers.contribution = true;
      self.compare_layer(Some(track), cx);
    }
    self.focus_player(w, cx);
  }

  fn contribution_button(&self, cx: &Context<Self>) -> Stateful<Div> {
    let active = self.tape.layers.contribution;
    let tip = if active {
      "Show the isolated input    Return to the input before compositing"
    } else {
      "Compare with this layer switched on or off    Preview only. Option-click its eye for a shortcut."
    };
    let button = icon_button("layer-contribution", Icon::Layers, active, tip).size(px(23.));
    measured(self, "layer-contribution", button).on_click(cx.listener(move |v, _, w, cx| {
      v.tape.layers.contribution = !active;
      v.set_monitor_view(View::Program, cx);
      v.focus_player(w, cx);
    }))
  }

  pub(super) fn layer_compare_button(
    &self,
    selected: &str,
    cx: &Context<Self>,
  ) -> Option<Stateful<Div>> {
    let id = if selected == "primary" {
      "primary"
    } else {
      &self
        .tape
        .recipe
        .scene
        .as_ref()?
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
    width: Pixels,
    program: Option<&Arc<gpui::RenderImage>>,
    source: Option<&Arc<gpui::RenderImage>>,
    error: Option<&str>,
    cx: &Context<Self>,
  ) -> Div {
    let track = self.layer_comparison().unwrap();
    // A cut with no authored layers still has V1 and its own output look.
    let empty = Stage::default();
    let stage = self.tape.recipe.scene.as_deref().unwrap_or(&empty);
    let layer = stage.tracks.iter().enumerate().find(|(_, t)| t.id == track);
    let pin = self.tape.layers.pin_preview.as_deref();
    let contribution = self.layer_contribution();
    let gap = layer.is_some_and(|(_, t)| t.at(self.scene_time()).is_none());
    let label = layer.map_or_else(
      || {
        if contribution.is_some() {
          "V1".to_string()
        } else {
          "V1 · Before layers".to_string()
        }
      },
      |(i, t)| {
        let input = match pin {
          Some(pin) => t.placements.iter().find(|p| p.id == pin.id),
          None => t.at(self.scene_time()),
        };
        let name = input.map_or("Gap", |p| self.layer_title(t, p));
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
      match contribution {
        Some(Contribution::With) => format!("With {label}"),
        Some(Contribution::Without) => format!("Without {label}"),
        _ => label,
      }
    };
    if stage.all_hidden_at(self.scene_time()) {
      program_label = format!(
        "Program · All layers hidden · {}",
        format_time(self.scene_time())
      );
    }
    let outside = pin.is_some_and(|p| !p.range.contains(&self.scene_time()));
    let isolated = layer.is_some() && pin.is_none() && contribution.is_none() && !gap;
    let check_input = pin.is_none() && contribution.is_none() && !gap;
    let label = if isolated && self.show_layer_alpha() {
      format!("Alpha · {label}")
    } else {
      label
    };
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
            .child(
              if !active && check_input && (self.show_layer_alpha() || self.tape.layers.continuity)
              {
                self.scan_header(label, layer.map_or(1, |(i, _)| i + 2), width * 0.5, cx)
              } else {
                super::view::info(label).text_ellipsis_middle()
              },
            )
            .when(!active && check_input, |d| {
              d.children(self.continuity_button(cx))
            })
            .when(!active && isolated, |d| {
              d.child(self.layer_background_buttons(cx))
            })
            .when(!active && (gap || outside), |d| {
              d.children(self.placement_button(false, Controls::Monitor, cx))
                .children(self.placement_button(true, Controls::Monitor, cx))
            })
            .when(
              !active && (pin.is_some() || contribution.is_some()) && !gap && !outside,
              |d| d.children(self.difference_button(false, cx)),
            )
            .when(
              !active && pin.is_none() && self.tape.recipe.scene.is_some(),
              |d| d.child(self.contribution_button(cx)),
            )
            .when(active, |d| {
              d.child(
                measured(
                  self,
                  "scene-compare-close",
                  icon_button(
                    "scene-compare-close",
                    Icon::Close,
                    false,
                    "Return to Program    Esc",
                  )
                  .w(px(24.))
                  .h(px(24.)),
                )
                .on_click(cx.listener(|v, _, _, cx| v.close_input_comparison(cx))),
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
