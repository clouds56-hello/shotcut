//! Timeline eyes address whole tracks. Inspector eyes on upper tracks
//! address one placement. Both operate on the private monitor filter.
//! Read the current display for the action, but merge a click into the tab's
//! stored switches. A comparison temporarily masks them in visibility_preview.
mod controls;
use super::layers::measured;
use super::*;

struct Eye<'a> {
  number: usize,
  track: &'a str,
  preview: Option<&'a str>,
  placement: Option<&'a str>,
  overridden: bool,
  hidden: bool,
  disabled: bool,
  tip: String,
}

impl<'a> Eye<'a> {
  fn track(number: usize, track: Option<&'a Track>, hidden: bool, filter: &LayerFilter) -> Self {
    let id = track.map_or("primary", |t| &t.id);
    let hidden = filter.track_hidden(id, hidden);
    let action = if hidden { "Show" } else { "Hide" };
    Self {
      number,
      track: id,
      preview: track.is_none_or(|t| !t.placements.is_empty()).then_some(id),
      placement: None,
      overridden: filter.preview.tracks.contains_key(id),
      hidden,
      disabled: false,
      tip: format!("{action} V{number} in preview    Entire track · Esc to restore"),
    }
  }

  fn placement(
    number: usize,
    t: &'a Track,
    p: &'a Placement,
    at: u64,
    filter: &LayerFilter,
  ) -> Self {
    let hidden = filter.placement_hidden(p);
    let disabled = filter.track_hidden(&t.id, t.hidden);
    let action = if hidden { "Show" } else { "Hide" };
    let tip = if disabled {
      format!("V{number} is hidden    Show the whole track before checking this placement")
    } else {
      format!(
        "{action} this V{number} placement in preview    {} – {} · Esc to restore",
        format_time(p.start_ms),
        format_time(p.end_ms)
      )
    };
    Self {
      number,
      track: &t.id,
      preview: p.local(at).map(|_| t.id.as_str()),
      placement: Some(&p.id),
      overridden: filter.preview.placements.contains_key(&p.id),
      hidden: hidden || disabled,
      disabled,
      tip,
    }
  }

  fn button(self, view: &Review, id: (&'static str, usize), cx: &Context<Review>) -> Stateful<Div> {
    let Self {
      number,
      track,
      preview,
      placement,
      overridden,
      hidden,
      disabled,
      mut tip,
    } = self;
    let solo = view.solo_tracks();
    let soloing = !solo.is_empty();
    let selected = solo.iter().any(|id| id == track);
    let can_solo = view.can_solo();
    let track = track.to_owned();
    let placement = placement.map(str::to_owned);
    let enabled = can_solo && (soloing || !disabled);
    let preview = preview.filter(|_| can_solo).map(str::to_owned);
    if soloing {
      tip = match (selected, solo.len()) {
        (true, 1) => "Exit solo    Esc".into(),
        (true, _) => format!("Remove V{number} from solo"),
        _ => format!("Add V{number} to solo"),
      };
      tip.push_str("    Preview only. Saved visibility is unchanged.");
    } else if can_solo {
      tip.push_str(&format!("    Shift-click to solo V{number} · Preview only"));
    } else if !disabled {
      tip.push_str("    Preview unavailable in this view");
    }
    if let Some(track) = &preview {
      tip.push_str(
        if view.layer_comparison() == Some(track) && view.tape.layers.contribution {
          "    Option-click to close comparison"
        } else {
          "    Option-click to compare without editing"
        },
      );
    }
    let crossed = if soloing { !selected } else { hidden };
    icon_button(
      id,
      if crossed {
        Icon::Hidden
      } else {
        Icon::Original
      },
      if soloing {
        selected
      } else {
        hidden || overridden
      },
      tip,
    )
    .w(px(22.))
    .h(px(20.))
    .when(overridden && !soloing, |b| {
      b.border_1().border_color(rgb(ACCENT))
    })
    .when(!enabled || (soloing && !selected), |b| b.opacity(0.55))
    .when(!can_solo, |b| b.cursor_default())
    .when(can_solo, |b| {
      b.on_click(cx.listener(move |v, event: &gpui::ClickEvent, w, cx| {
        if event.modifiers().alt {
          if let Some(track) = &preview {
            v.compare_visibility(track.clone(), w, cx);
          }
        } else if event.modifiers().shift || soloing {
          v.toggle_solo(track.clone(), cx);
          v.focus_player(w, cx);
        } else if enabled {
          let mut next = v.tape.layers.filter.preview.clone();
          if let Some(id) = &placement {
            next.placements.insert(id.clone(), hidden);
          } else {
            next.tracks.insert(track.clone(), hidden);
          }
          v.set_visibility_preview(next, cx);
          v.focus_player(w, cx);
        }
      }))
    })
  }
}

impl Review {
  pub(in crate::review) fn primary_eye(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
    self.preview.as_ref()?;
    let stage = self.tape.recipe.scene.as_deref()?;
    let button = Eye::track(1, None, stage.primary.hidden, self.layer_filter()).button(
      self,
      ("scene-visible", 1),
      cx,
    );
    Some(measured(self, "scene-primary-eye", button))
  }

  pub(super) fn track_eye(&self, i: usize, track: &Track, cx: &Context<Self>) -> Stateful<Div> {
    let button = Eye::track(i + 2, Some(track), track.hidden, self.layer_filter()).button(
      self,
      ("scene-visible", i + 2),
      cx,
    );
    #[cfg(feature = "visual-tests")]
    if i > 0
      && self
        .tape
        .recipe
        .scene
        .as_ref()
        .is_some_and(|s| i + 1 == s.tracks.len())
    {
      return measured(self, "scene-top-eye", button);
    }
    if i == 0 {
      measured(self, "scene-track-eye", button)
    } else {
      button
    }
  }

  // The placement eye must never switch scope and affect a whole track.
  // Keep the track action separate and reachable with the timeline closed.
  pub(super) fn track_visibility_action(
    &self,
    i: usize,
    row: &layers::Row<'_>,
    cx: &Context<Self>,
  ) -> Option<Stateful<Div>> {
    let (track, placement) = row.layer?;
    if !self.can_solo() || !self.solo_tracks().is_empty() {
      return None;
    }
    let hidden = self.layer_filter().track_hidden(&track.id, track.hidden);
    let number = row.number;
    let (label, tip) = if hidden {
      (
        format!("Show V{number}"),
        format!("Show the entire V{number} track in preview    Keep individual placement settings"),
      )
    } else if self.visibility_preview().tracks.contains_key(&track.id) {
      (
        format!("Reset V{number}"),
        format!(
          "Restore saved visibility for V{number} only    Other preview settings stay in place"
        ),
      )
    } else {
      return None;
    };
    let id = track.id.clone();
    let action = button(("preview-track", i), label, !hidden)
      .role(gpui::Role::Button)
      .aria_label(tip.clone())
      .tooltip(hint(tip))
      .h(px(20.))
      .px_1()
      .text_size(px(10.))
      .on_click(cx.listener(move |v, _, w, cx| {
        let mut next = v.tape.layers.filter.preview.clone();
        if hidden {
          next.tracks.insert(id.clone(), true);
        } else {
          next.tracks.remove(&id);
        }
        if v.solo_tracks().is_empty() && v.validate_visibility_preview(&next).is_ok() {
          v.set_visibility_preview(next, cx);
          v.focus_player(w, cx);
        }
      }));
    let action = if self.scene_target() == Some(placement.id.as_str()) {
      measured(self, "scene-selected-track-action", action)
    } else {
      action
    };
    Some(if i == 0 {
      measured(self, "scene-first-track-action", action)
    } else {
      action
    })
  }

  pub(super) fn scene_eye(
    &self,
    i: usize,
    row: &layers::Row<'_>,
    stage: &Stage,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let (eye, index) = match row.layer {
      Some((t, p)) => (
        Eye::placement(row.number, t, p, self.scene_time(), self.layer_filter()),
        i + 1,
      ),
      None => (
        Eye::track(1, None, stage.primary.hidden, self.layer_filter()),
        0,
      ),
    };
    let button = eye
      .button(self, ("layer-eye", index), cx)
      .w(px(23.))
      .h(px(22.));
    #[cfg(feature = "visual-tests")]
    let button = if row
      .layer
      .is_some_and(|(_, p)| self.scene_target() == Some(p.id.as_str()))
    {
      measured(self, "scene-selected-eye", button)
    } else {
      button
    };
    if index == 0 {
      measured(self, "scene-eye", button)
    } else if i == 0 {
      measured(self, "scene-placement-eye", button)
    } else {
      button
    }
  }

  pub(in crate::review) fn program_hidden(&self) -> bool {
    self.preview.is_some()
      && self.monitor_view() == crate::render::View::Program
      && !self.comparing_versions()
      && self.layer_comparison().is_none()
      && self.output_comparison().is_none()
      && self.solo_tracks().is_empty()
      && self.tape.recipe.scene.as_deref().is_some_and(|stage| {
        let filter = self.layer_filter();
        let at = self.scene_time();
        filter.track_hidden("primary", stage.primary.hidden)
          && stage
            .tracks
            .iter()
            .all(|t| t.at(at).is_none_or(|p| filter.hidden(t, p)))
      })
  }

  pub(in crate::review) fn hidden_layers_button(
    &self,
    space: f32,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let tip =
      "Inspect layers    V1 is hidden across the timeline and no other layer is enabled here";
    let button = div()
      .id("inspect-hidden-layers")
      .role(gpui::Role::Button)
      .aria_label("Inspect hidden layers")
      .aria_description(tip)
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
      .text_color(rgb(GOLD))
      .text_size(px(11.))
      .hover(|s| s.bg(rgb(BORDER)))
      .child(Icon::Layers.glyph(GOLD).size(px(14.)).flex_none())
      .when(space >= 68., |d| {
        d.child(if space >= 122. {
          "All layers hidden"
        } else {
          "Hidden"
        })
      })
      .on_click(cx.listener(move |v, _, w, cx| {
        v.tape.layers.show_all = false;
        v.select_layer("primary".into(), w, cx);
      }));
    measured(self, "inspect-hidden-layers", button)
  }
}
