//! Filters describe picture inputs and the taking camera. Their counts
//! come from the same sequence as the unfiltered list.
use super::*;
use review_core::{ShotFeature, ShotSetup};

struct OptionLabel {
  key: &'static str,
  name: &'static str,
  tip: &'static str,
  icon: Icon,
}

fn label(feature: Option<ShotFeature>) -> OptionLabel {
  use ShotFeature::*;
  match feature {
    None => OptionLabel {
      key: "order-all",
      name: "All shots",
      tip: "Show the complete order",
      icon: Icon::Shot,
    },
    Some(Scene3D) => OptionLabel {
      key: "order-3d",
      name: "3D scenes",
      tip: "Shot cameras filming a 3D scene directly",
      icon: Icon::Scene,
    },
    Some(MultipleZ) => OptionLabel {
      key: "order-depth",
      name: "Multiple Z levels",
      tip: "Root layers with different stored Z values, before animation and temporary spacing",
      icon: Icon::Layers,
    },
    Some(Perspective) => OptionLabel {
      key: "order-perspective",
      name: "Perspective",
      tip: "Perspective cameras in either 2D or 3D",
      icon: Icon::Camera,
    },
    Some(Lens) => OptionLabel {
      key: "order-lens",
      name: "Lens settings",
      tip: "Focus and aperture are configured, including a closed aperture",
      icon: Icon::Aperture,
    },
    Some(Video) => OptionLabel {
      key: "order-video",
      name: "Video inputs",
      tip: "Uses a recording or panorama, including a held frame",
      icon: Icon::Video,
    },
    Some(Frames) => OptionLabel {
      key: "order-frames",
      name: "Image sequences",
      tip: "Uses a numbered sequence of images, possibly alongside video",
      icon: Icon::Frames,
    },
    Some(Artwork) => OptionLabel {
      key: "order-artwork",
      name: "Artwork only",
      tip: "Uses still images, titles or models without video or image sequences. Motion can still be animated.",
      icon: Icon::Image,
    },
  }
}

pub(super) fn setup_tip(setup: &ShotSetup) -> String {
  let projection = if setup.perspective {
    "Perspective"
  } else {
    "Orthographic"
  };
  let mut text = projection.to_owned();
  if setup.lens {
    text.push_str(" · Lens configured");
  }
  if let Some(scene) = setup.scene {
    let kind = if scene.spatial { "3D" } else { "2D" };
    text.push_str(&format!(
      "\n{kind} scene · {} · {}",
      count_label(scene.layers, "layer"),
      count_label(scene.z_levels, "stored Z level")
    ));
    if let Some([a, b]) = scene.z_range {
      if a == b {
        text.push_str(&format!(" ({a})"));
      } else {
        text.push_str(&format!(" ({a} to {b})"));
      }
    }
  }
  if let Some(inputs) = setup.inputs {
    let labels: Vec<_> = [
      (inputs.video, "video"),
      (inputs.frames, "image sequence"),
      (inputs.images, "image"),
      (inputs.models, "model"),
      (inputs.titles, "title"),
    ]
    .into_iter()
    .filter(|(n, _)| *n != 0)
    .map(|(n, kind)| count_label(n, kind))
    .collect();
    if labels.is_empty() {
      text.push_str("\nNo picture inputs");
    } else {
      text.push_str(&format!("\nWhole shot · {}", labels.join(" · ")));
    }
  } else {
    text.push_str("\nPicture input count unavailable");
  }
  text
}

/// The chip summarizes the whole placement, including off-frame inputs.
/// Keep it inside the poster so the timing and optics still fit at small sizes.
pub(super) fn input_chip(setup: &ShotSetup) -> Option<Div> {
  let mut chip = row()
    .absolute()
    .left(px(2.))
    .top(px(2.))
    .gap(px(2.))
    .px(px(3.))
    .h(px(16.))
    .rounded(px(3.))
    .bg(rgba(0x080b10e0));
  let Some(inputs) = setup.inputs else {
    return Some(chip.child(mono("?", DIM, 10.)));
  };
  if inputs.video > 0 {
    chip = chip.child(Icon::Video.draw(TEXT, 13.));
  }
  if inputs.frames > 0 {
    chip = chip.child(Icon::Frames.draw(BLUE, 13.));
  }
  if inputs.artwork_only() {
    let icon = if inputs.models > 0 {
      Icon::Scene
    } else if inputs.images > 0 {
      Icon::Image
    } else {
      Icon::Title
    };
    chip = chip.child(icon.draw(MINT, 13.));
  } else if inputs.video == 0 && inputs.frames == 0 {
    return None;
  }
  Some(chip)
}

pub(super) fn sample(setup: &ShotSetup, at: Time, width: f32) -> Div {
  let space_for_z = width >= 232.;
  let mut sample = row().w_full().gap(px(3.));
  if let Some(scene) = setup.scene {
    let tint = if scene.spatial { BLUE } else { SOFT };
    sample = sample.child(strong(if scene.spatial { "3D" } else { "2D" }, tint, 10.).flex_none());
  } else {
    sample = sample.child(Icon::Image.draw(SOFT, 12.));
  }
  sample = sample.child(mono(elapsed(at), SOFT, 10.5));
  if setup.lens || setup.perspective || space_for_z {
    sample = sample.child(space());
  }
  if let Some(scene) = setup
    .scene
    .filter(|scene| space_for_z && scene.z_levels > 1)
  {
    sample = sample.child(mono(format!("Z×{}", scene.z_levels), BLUE, 10.));
  }
  if setup.lens {
    sample = sample.child(Icon::Aperture.draw(camera::FOCUS.tint, 12.));
  } else if setup.perspective {
    sample = sample.child(Icon::Camera.draw(BLUE, 12.));
  }
  sample
}

impl Review {
  pub(in crate::ui::panels::browser) fn order_filter_button(
    &self,
    width: f32,
    cx: &mut Context<Self>,
  ) -> Div {
    let state = &self.library.order;
    let open = state.choosing;
    let tip = if open {
      "Return to shot order"
    } else {
      "Filter shots by picture inputs, scene, depth or camera"
    };
    let control = icon(
      "filters",
      Icon::Filter,
      tip,
      open || state.feature.is_some(),
    )
    .size(px(if width < 210. { 23. } else { 26. }))
    .on_click(cx.listener(move |v, _, _, c| {
      if v.showing_order().is_some() {
        v.library.order.choosing = !open;
        c.notify();
      }
    }));
    self.trace_control("filters", div().flex_none().child(control))
  }

  pub(super) fn order_filter_options(&self, list: &ShotList<'_>, cx: &mut Context<Self>) -> Div {
    let mut controls = column()
      .w_full()
      .flex_1()
      .id("order-options")
      .overflow_y_scroll();
    let active = self.library.order.feature;
    for feature in std::iter::once(None).chain(ShotFeature::ALL.map(Some)) {
      let OptionLabel {
        key,
        icon,
        name,
        tip,
      } = label(feature);
      let count = list.rows(feature).len();
      let selected = feature == active;
      let color = if selected {
        MINT
      } else if count == 0 {
        DIM
      } else {
        TEXT
      };
      let tip = format!("{name} · {}\n{tip}", count_label(count, "shot"));
      let control = clickable(key, tip)
        .w_full()
        .h(px(25.))
        .gap_1()
        .px_1()
        .rounded(px(4.))
        .when(selected, |r| r.bg(rgb(SELECTED)))
        .hover(|s| s.bg(rgb(HOVER)))
        .child(icon.draw(color, 14.))
        .child(txt(name, color, 11.).flex_1())
        .child(mono(count.to_string(), color, 11.))
        .on_click(
          cx.listener(move |v, _, w, c| v.apply(Action::FilterShotOrder { feature }, w, c)),
        );
      controls = controls.child(self.trace_control(key, div().flex_none().child(control)));
    }
    column().flex_1().child(controls)
  }

  pub(super) fn order_filter_label(
    &self,
    feature: ShotFeature,
    count: usize,
    cx: &mut Context<Self>,
  ) -> Div {
    let OptionLabel {
      icon, name, tip, ..
    } = label(Some(feature));
    let chip = icons::hinted(
      row()
        .gap_1()
        .flex_1()
        .min_w_0()
        .child(icon.draw(MINT, 13.))
        .child(strong(name, MINT, 11.))
        .child(space())
        .child(mono(count.to_string(), MINT, 11.).flex_none()),
      "shot-feature",
      tip.to_owned(),
    );
    let clear = button(
      cx,
      "order-filter-clear",
      Icon::Close,
      "Show all shots",
      false,
      Action::FilterShotOrder { feature: None },
    )
    .size(px(22.));
    row()
      .h(px(28.))
      .flex_none()
      .bg(rgb(SELECTED))
      .gap_1()
      .pl_2()
      .pr_1()
      .child(chip)
      .child(self.trace_control("order-filter-clear", div().flex_none().child(clear)))
  }
}
