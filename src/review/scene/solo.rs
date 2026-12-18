//! Inspect any subset of tracks in the composed frame. This filter belongs
//! to a sequence tab. Output jobs, linked sequences and history use the edit.
use super::{layers::measured, *};
use crate::render::{Plan, View};

pub(super) fn hidden(ids: &[String], id: &str, authored: bool) -> bool {
  if ids.is_empty() {
    authored
  } else {
    !ids.iter().any(|s| s == id)
  }
}

impl Review {
  pub(in crate::review) fn solo_tracks(&self) -> &[String] {
    let ids = &self.tape.layers.solo_tracks;
    if ids.is_empty()
      || self.preview.is_none()
      || self.monitor_view() != View::Program
      || self.comparison.active()
      || self.comparing_versions()
      || self.layer_comparison().is_some()
      || self.output_comparison().is_some()
      || self.tape.recipe.scene.is_none()
    {
      return &[];
    }
    ids
  }

  pub(super) fn can_solo(&self) -> bool {
    self.preview.is_some()
      && self.mesh.is_none()
      && !self.comparing_versions()
      && !self.comparison.active()
      && !self.loading
      && !self.holding_source()
  }

  pub(in crate::review) fn validate_solo(&self, ids: &[String]) -> Result<(), String> {
    if !self.can_solo() {
      return Err("Open a single sequence and release the source preview before soloing.".into());
    }
    let stage = self
      .tape
      .recipe
      .scene
      .as_deref()
      .ok_or("Open a composition to solo tracks.")?;
    for (i, id) in ids.iter().enumerate() {
      if id != "primary" && !stage.tracks.iter().any(|t| t.id == *id) {
        return Err(format!(
          "Unknown track '{id}'. Use primary for V1 or a track ID from scene list."
        ));
      }
      if ids[..i].contains(id) {
        return Err(format!("Track '{id}' is already in this selection."));
      }
    }
    Ok(())
  }

  pub(in crate::review) fn set_solo_tracks(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
    if ids.is_empty() && self.tape.layers.solo_tracks.is_empty()
      || !ids.is_empty() && ids == self.solo_tracks()
    {
      return;
    }
    self.clear_layer_pair();
    self.tape.output_comparison = None;
    self.tape.layers.picker = Default::default();
    self.tape.layers.move_id = None;
    self.tape.layers.solo_tracks = ids;
    self.switch_monitor(View::Program, cx);
  }

  pub(super) fn toggle_solo(&mut self, track: String, cx: &mut Context<Self>) {
    let mut ids = self.solo_tracks().to_vec();
    if let Some(i) = ids.iter().position(|id| id == &track) {
      ids.remove(i);
    } else {
      ids.push(track);
    }
    if self.validate_solo(&ids).is_ok() {
      self.set_solo_tracks(ids, cx);
    }
  }

  pub(in crate::review) fn monitor_plan(&self, audio: bool) -> Result<Plan, String> {
    let mut plan = self.render_plan(None, audio)?;
    let ids = self.solo_tracks();
    if !ids.is_empty()
      && let Some(stage) = plan.recipe.scene.as_deref_mut()
    {
      stage.primary.hidden = hidden(ids, "primary", stage.primary.hidden);
      for t in &mut stage.tracks {
        t.hidden = hidden(ids, &t.id, t.hidden);
      }
    }
    Ok(plan)
  }

  pub(in crate::review) fn solo_gap(&self) -> bool {
    let ids = self.solo_tracks();
    if ids.is_empty() || ids.iter().any(|id| id == "primary") {
      return false;
    }
    let at = self.scene_time();
    self.tape.recipe.scene.as_deref().is_some_and(|stage| {
      !stage
        .tracks
        .iter()
        .any(|t| ids.contains(&t.id) && t.at(at).is_some_and(|p| !p.surface.hidden))
    })
  }

  pub(in crate::review) fn solo_exit(&self, space: f32, cx: &Context<Self>) -> Stateful<Div> {
    let ids = self.solo_tracks();
    let labels = std::iter::once("primary")
      .chain(
        self
          .tape
          .recipe
          .scene
          .iter()
          .flat_map(|s| s.tracks.iter().map(|t| t.id.as_str())),
      )
      .enumerate()
      .filter(|(_, id)| !hidden(ids, id, false))
      .map(|(i, _)| format!("V{}", i + 1))
      .collect::<Vec<_>>();
    let tracks = labels.join(" + ");
    let gap = self.solo_gap();
    let mut tip = format!(
      "Exit solo    Esc\nSolo {tracks} · Preview only. Exports use saved visibility.\nClick a track eye to add or remove it."
    );
    if gap {
      tip.push_str("\nNo enabled placement on these tracks at the playhead.");
    }
    let full = format!("Solo {tracks}");
    let mut label = if labels.len() > 1 && space < (full.len() * 7 + 32) as f32 {
      format!("Solo ×{}", labels.len())
    } else {
      full
    };
    if gap {
      label.push_str(" · Gap");
    } else if let Some(status) = self.scene_readout(space - 90.) {
      label.push_str(&format!(" · {status}"));
    }
    let button = div()
      .id("scene-solo-exit")
      .role(gpui::Role::Button)
      .aria_label("Exit solo")
      .aria_description(tip.clone())
      .tooltip(hint(tip))
      .cursor_pointer()
      .flex()
      .flex_1()
      .min_w(px(0.))
      .overflow_hidden()
      .items_center()
      .gap_1()
      .px_1()
      .h(px(25.))
      .rounded(px(3.))
      .text_color(rgb(ACCENT))
      .text_size(px(11.))
      .hover(|s| s.bg(rgb(SELECTED)))
      .child(Icon::Close.glyph(ACCENT).size(px(14.)).flex_none())
      .child(div().min_w(px(0.)).truncate().child(label))
      .on_click(cx.listener(|v, _, window, cx| {
        v.set_solo_tracks(Vec::new(), cx);
        v.focus_player(window, cx);
      }));
    measured(self, "scene-solo-exit", button)
  }
}
