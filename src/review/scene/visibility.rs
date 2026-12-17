//! The primary surface spans every V1 shot. Only upper tracks have
//! individual placements. Keep the scope and the edit on the same control.
use super::layers::measured;
use super::*;

enum Target {
  Primary,
  Track(String),
  Placement(String),
}

impl Target {
  fn change(&self, hidden: bool) -> Change {
    match self {
      Self::Primary => Change::Primary {
        patch: json!({"hidden":hidden}),
      },
      Self::Track(id) => Change::Track {
        id: id.clone(),
        name: None,
        hidden: Some(hidden),
      },
      Self::Placement(id) => Change::Patch {
        id: id.clone(),
        patch: json!({"surface":{"hidden":hidden}}),
      },
    }
  }
}

struct Eye {
  target: Target,
  hidden: bool,
  disabled: bool,
  tip: String,
}

impl Eye {
  fn track(number: usize, track: Option<&Track>, hidden: bool) -> Self {
    let action = if hidden { "Show" } else { "Hide" };
    let target = track.map_or(Target::Primary, |t| Target::Track(t.id.clone()));
    Self {
      target,
      hidden,
      disabled: false,
      tip: format!("{action} V{number} across the entire timeline"),
    }
  }

  fn placement(number: usize, t: &Track, p: &Placement) -> Self {
    let hidden = p.surface.hidden;
    let action = if hidden { "Show" } else { "Hide" };
    let tip = if t.hidden {
      format!("V{number} is hidden    Show the track in the timeline first")
    } else {
      format!(
        "{action} only this V{number} placement    {} – {}",
        format_time(p.start_ms),
        format_time(p.end_ms)
      )
    };
    Self {
      target: Target::Placement(p.id.clone()),
      hidden: hidden || t.hidden,
      disabled: t.hidden,
      tip,
    }
  }

  fn button(self, view: &Review, id: (&'static str, usize), cx: &Context<Review>) -> Stateful<Div> {
    let Self {
      target,
      hidden,
      disabled,
      mut tip,
    } = self;
    let enabled = !disabled && view.can_trim() && !view.comparison.active();
    if !enabled && !disabled {
      tip.push_str("    Editing unavailable in this view");
    }
    icon_button(
      id,
      if hidden { Icon::Hidden } else { Icon::Original },
      hidden,
      tip,
    )
    .w(px(22.))
    .h(px(20.))
    .when(!enabled, |b| b.opacity(0.45).cursor_default())
    .when(enabled, |b| {
      b.on_click(cx.listener(move |v, _, _, cx| v.scene_change(target.change(!hidden), cx)))
    })
  }
}

impl Review {
  pub(in crate::review) fn primary_eye(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
    self.preview.as_ref()?;
    let stage = self.tape.recipe.scene.as_deref()?;
    let button = Eye::track(1, None, stage.primary.hidden).button(self, ("scene-visible", 1), cx);
    Some(measured(self, "scene-primary-eye", button))
  }

  pub(super) fn track_eye(&self, i: usize, track: &Track, cx: &Context<Self>) -> Stateful<Div> {
    let button =
      Eye::track(i + 2, Some(track), track.hidden).button(self, ("scene-visible", i + 2), cx);
    if i == 0 {
      measured(self, "scene-track-eye", button)
    } else {
      button
    }
  }

  pub(super) fn scene_eye(
    &self,
    i: usize,
    row: &layers::Row<'_>,
    stage: &Stage,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let (eye, index) = match row.layer {
      Some((t, p)) => (Eye::placement(row.number, t, p), i + 1),
      None => (Eye::track(1, None, stage.primary.hidden), 0),
    };
    let button = eye
      .button(self, ("layer-eye", index), cx)
      .w(px(23.))
      .h(px(22.));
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
      && self
        .tape
        .recipe
        .scene
        .as_deref()
        .is_some_and(|stage| stage.all_hidden_at(self.scene_time()))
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
