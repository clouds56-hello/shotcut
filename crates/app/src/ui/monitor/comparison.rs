//! Keep the version roles visible even when a sequence itself is named A or B.
use super::*;

pub(super) fn badge(source: &ReferenceSource, reference: bool, compact: bool) -> &'static str {
  let short = compact || source.is_preview() || matches!(source, ReferenceSource::Update { .. });
  match (reference, short) {
    (true, true) => "A",
    (false, true) => "B",
    (true, false) => "A · Reference",
    (false, false) => "B · Current",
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
    // Narrow comparisons and camera previews use a single letter.
    // Keep the extra space for the revision, clock and lens values.
    let fixed = if compact {
      148.
    } else if badge.len() == 1 {
      184.
    } else {
      237.
    };
    let controls = if audio { 34. } else { 0. } + if proxy { 42. } else { 0. };
    width >= fixed + controls + 24. + self.value.chars().count() as f32 * 6.5
  }

  pub(super) fn width(&self, compact: bool) -> f32 {
    if compact {
      self.value.chars().count() as f32 * 6.5 + 5.
    } else {
      62.
    }
  }

  pub(super) fn draw(&self, reference: bool, compact: bool) -> Div {
    let tint = if reference { BLUE } else { MINT };
    let key = if reference { "lens-a" } else { "lens-b" };
    div().flex_none().child(
      icons::hinted(
        row()
          .gap(px(3.))
          .when(!compact, |r| r.child(Icon::Camera.draw(tint, 12.)))
          .child(mono(self.value.clone(), tint, 10.5)),
        key,
        self.help.clone(),
      )
      .aria_label(self.help.clone()),
    )
  }
}

struct InputChange {
  heading: &'static str,
  caption: String,
  detail: String,
}

impl InputChange {
  fn new(m: &crate::model::Model, link: &crate::model::ShotReturn<'_>) -> Option<Self> {
    let a = m.reference.as_ref()?.project.get(link.a_source).ok()?;
    let b = m.project.get(link.b_source).ok()?;
    let heading = match (&a.object, &b.object) {
      (Object::Scene2D(_), Object::Scene3D(_)) => "Scene changed · 2D → 3D",
      (Object::Scene3D(_), Object::Scene2D(_)) => "Scene changed · 3D → 2D",
      (Object::Scene2D(_) | Object::Scene3D(_), _) => "A uses another scene",
      _ => "A uses another input",
    };
    let caption = if a.name == b.name {
      format!("{} → {}", link.a_source, link.b_source)
    } else {
      a.name.clone()
    };
    let detail = format!(
      "A · {} · {} ({})    B · {} · {} ({})",
      panels::kind(&a.object).1,
      a.name,
      link.a_source,
      panels::kind(&b.object).1,
      b.name,
      link.b_source,
    );
    Some(Self {
      heading,
      caption,
      detail,
    })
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
    let back = if reference && gap == Gap::NoSource {
      self.compare_shot_return()
    } else {
      None
    };
    let change = back.as_ref().and_then(|link| InputChange::new(m, link));
    let label = match gap {
      Gap::NoOriginal => "No single original",
      Gap::NoPlacement => "No matching shot",
      Gap::ShortPlacement => "Reference shot ended",
      Gap::NoSequence if !reference => "Sequence only in A",
      Gap::NoSequence | Gap::NoSource if update => "Only in working copy",
      Gap::NoSequence => "Sequence only in B",
      Gap::NoSource => "Source only in B",
      Gap::End if m.source.is_some() => "End of source",
      Gap::End if reference => "End of A",
      Gap::End if update => "End of working copy",
      Gap::End => "End of B",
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
    } else if let Some(parent) = back {
      let name = m.label(parent.shot);
      let destination = if parent.id == parent.shot {
        "Back to shot"
      } else if parent.placement.is_some() {
        "Compare shot"
      } else {
        "Back to clip"
      };
      let at = elapsed(parent.at);
      let help = if parent.placement.is_some() {
        format!("Compare {name} in {} at {at}", m.label(parent.id))
      } else if parent.id == parent.shot {
        format!("Compare both versions of {name} at {at}")
      } else {
        format!("Return to {} at {at} to compare {name}", m.label(parent.id))
      };
      Some((
        "gap-back-shot",
        destination,
        help,
        Icon::Back,
        Action::SourceBack {},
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
    if change.is_none() && (link.is_none() || gap != Gap::End) {
      let icon = if gap == Gap::End {
        Icon::Clock
      } else {
        Icon::Shot
      };
      panel = panel.child(icon.draw(color, 19.));
    }
    panel
      .child(strong(change.as_ref().map_or(label, |c| c.heading), TEXT, 13.).flex_none())
      .when_some(change, |s, change| {
        let caption = txt(change.caption, color, 12.).max_w_full();
        s.child(
          icons::hinted(caption, "gap-inputs", change.detail.clone()).aria_label(change.detail),
        )
      })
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
