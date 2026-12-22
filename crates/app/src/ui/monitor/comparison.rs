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

impl Review {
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
    if let [sample] = shown
      && let Some(pair) = &sample.framing
    {
      let zoom = if reference {
        pair.suggested.camera.zoom
      } else {
        pair.authored.zoom
      };
      return format!("{default} · {zoom:.2}×");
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
