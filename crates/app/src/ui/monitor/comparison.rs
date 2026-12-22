//! Keep the version roles visible even when a sequence itself is named A or B.
use super::*;

pub(super) fn badge(source: &ReferenceSource, reference: bool, compact: bool) -> &'static str {
  match source {
    _ if source.is_preview() || matches!(source, ReferenceSource::Update { .. }) => {
      if reference {
        "A"
      } else {
        "B"
      }
    }
    _ => match (reference, compact) {
      (true, false) => "A · Reference",
      (false, false) => "B · Current",
      (true, true) => "A Ref",
      (false, true) => "B Edit",
    },
  }
}

/// The timeline follows the request. A/B labels belong to the two
/// complete pictures that are on screen, including a held pair.
pub(super) struct LensLabel {
  value: String,
  pub help: String,
}

impl LensLabel {
  fn from_cameras(values: &[crate::preview::DisplayedCamera]) -> Option<Self> {
    let zoom = |v: &crate::preview::DisplayedCamera| camera::zoom_label(v.camera.zoom);
    let (value, help) = match values {
      [one] => (zoom(one), format!("Camera zoom · {}", zoom(one))),
      [from, to] => (
        format!("{} → {}", zoom(from), zoom(to)),
        format!("Outgoing · {}    Incoming · {}", zoom(from), zoom(to)),
      ),
      _ => return None,
    };
    Some(Self { value, help })
  }

  pub(super) fn fits(
    &self,
    width: f32,
    audio: bool,
    proxy: bool,
    compact: bool,
    badge: &str,
  ) -> bool {
    // Reserve room for the side badge, the name and the clock. Never
    // take away an audio control to fit a second magnification.
    // A camera comparison uses a single letter. Its shorter badge
    // leaves room for both lenses even with a narrow inspector.
    let fixed = match (compact, badge.len() == 1) {
      (true, true) => 148.,
      (true, false) => 176.,
      (false, true) => 184.,
      (false, false) => 237.,
    };
    let controls = if audio { 34. } else { 0. } + if proxy { 42. } else { 0. };
    width >= fixed + controls + 24. + self.value.chars().count() as f32 * 6.5
  }

  pub(super) fn draw(&self, reference: bool) -> Div {
    let tint = if reference { BLUE } else { MINT };
    let key = if reference { "lens-a" } else { "lens-b" };
    div().flex_none().child(
      icons::hinted(
        row()
          .gap(px(3.))
          .child(Icon::Camera.draw(tint, 12.))
          .child(mono(self.value.clone(), tint, 10.5)),
        key,
        self.help.clone(),
      )
      .aria_label(self.help.clone()),
    )
  }
}

impl Review {
  pub(super) fn lens_label(&self, reference: bool) -> Option<LensLabel> {
    let mut value = LensLabel::from_cameras(self.preview.shown_optics(reference))?;
    if let Some(join) = self.preview.shown_transition(reference) {
      value.help.push_str("    ");
      value.help.push_str(&self.transition_help(reference, join));
    }
    Some(value)
  }

  pub(super) fn original_label(&self, reference: bool) -> String {
    if !reference {
      return if self.model.source.is_some() {
        "Shot"
      } else {
        "In edit"
      }
      .into();
    }
    let Some(input) = self.preview.shown_original() else {
      return "Original".into();
    };
    let name = self.model.label(&input.source);
    if self.model.visible_guides() && input.outline.is_none() {
      return format!("No finite gate · {name}");
    }
    format!("Original · {name}")
  }

  pub(super) fn shot_camera_label(&self, reference: bool) -> String {
    let default = if reference { "Suggested" } else { "In edit" };
    let Some(shown) = self.preview.shown_cameras() else {
      return default.into();
    };
    let count = shown
      .iter()
      .filter(|sample| sample.framing.is_some())
      .count();
    if reference && count == 0 {
      return "No suggestion".into();
    }
    if reference && count < shown.len() {
      return format!("Suggested · {count}/{}", shown.len());
    }
    default.into()
  }

  pub(super) fn gap_panel(&self, gap: Gap, reference: bool, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let color = if reference { BLUE } else { MINT };
    let update = matches!(
      m.reference.as_ref().map(|r| &r.source),
      Some(ReferenceSource::Update { .. })
    );
    let label = match gap {
      Gap::NoOriginal => "No single original",
      Gap::NoPlacement => "No matching shot",
      Gap::ShortPlacement => "Reference shot ended",
      Gap::NoSequence if !reference => "Only in reference",
      Gap::NoSequence | Gap::NoSource if update => "Only in working copy",
      Gap::NoSequence | Gap::NoSource => "Only in current edit",
      Gap::End if m.source.is_some() => "End of source",
      Gap::End if reference => "End of reference",
      Gap::End if update => "End of working copy",
      Gap::End => "End of current edit",
    };
    let mut panel = column()
      .items_center()
      .justify_center()
      .gap_1()
      .px_1()
      .max_w_full();
    let link = if gap == Gap::NoOriginal && !self.showing_frame_inputs() {
      Some((
        "gap-frame-inputs",
        "View inputs",
        "See the layers and sources in this picture".into(),
        Icon::FrameInputs,
        Action::FrameInputs { open: true },
      ))
    } else if matches!(gap, Gap::NoPlacement | Gap::ShortPlacement) {
      Some((
        "gap-at-time",
        "Compare by time",
        "Compare at this sequence time".to_owned(),
        Icon::Clock,
        Action::CompareBy {
          mode: Alignment::Timeline,
        },
      ))
    } else if reference && let Some((id, at)) = self.compare_input() {
      let name = m
        .project
        .get(id)
        .map(|o| o.name.clone())
        .unwrap_or_else(|_| id.to_string());
      Some((
        "compare-input",
        "Compare input",
        format!("Compare {name} at {}", elapsed(at)),
        Icon::Link,
        Action::InspectInput { id: id.clone(), at },
      ))
    } else {
      None
    };
    if link.is_none() || gap != Gap::End {
      let icon = if gap == Gap::End {
        Icon::Clock
      } else {
        Icon::Shot
      };
      panel = panel.child(icon.draw(color, 19.));
    }
    panel
      .child(strong(label, TEXT, 13.).flex_none())
      .when_some(
        m.monitor_duration(reference).filter(|_| gap == Gap::End),
        |s, t| s.child(mono(seconds(t), SOFT, 12.).flex_none()),
      )
      .when_some(link, |s, (id, title, help, glyph, action)| {
        s.child(
          clickable(id, help)
            .gap_1()
            .rounded(px(5.))
            .px_2()
            .py_1()
            .bg(rgb(RAISED))
            .hover(|s| s.bg(rgb(HOVER)))
            .child(glyph.draw(color, 14.))
            .child(self.trace_control(id, strong(title, TEXT, 11.)))
            .on_click(cx.listener(move |v, _, w, c| v.apply(action.clone(), w, c))),
        )
      })
  }
}
