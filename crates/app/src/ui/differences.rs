//! Inspect an A/B field from a displayed occurrence or an open source.
//! The library and the timeline must land on the same History row.
use super::*;
use crate::library::frames::occurrence;
use crate::preview::{FrameInput, InputRole};
use crate::versions::{FrameLevel, SourceDifference};
use review_core::Address;

impl Review {
  pub(super) fn difference_hint(&self, row: &SourceDifference<'_>, indirect: bool) -> String {
    let mut help = format!(
      "Inspect {} · {} in History",
      self.model.label(&row.at.object),
      row.label
    );
    if let (Some(a), Some(b)) = (row.before, row.after) {
      help.push_str(&format!("\nA   {a}\nB   {b}"));
    }
    if indirect {
      help.push_str("\nThe source itself is unchanged. This is a change in one of its inputs.");
    }
    help
  }

  pub(super) fn reveal_difference(
    &mut self,
    at: &Address,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    self.apply(Action::HistoryPanel { open: true }, window, cx);
    self.apply(
      Action::InspectChange {
        at: Some(at.clone()),
      },
      window,
      cx,
    );
  }

  pub(super) fn frame_change(
    &self,
    rows: &[FrameInput],
    index: usize,
    detail: &str,
    available: f32,
    cx: &mut Context<Self>,
  ) -> Option<Div> {
    let (level, change) = self.frame_changes()?.link(rows, index)?;
    let input = rows.get(index)?;
    let (label, color) = match level {
      FrameLevel::Placement => ("Use", AMBER),
      FrameLevel::Sound => ("Audio", AMBER),
      FrameLevel::Layer => ("Layer", AMBER),
      FrameLevel::Grade => ("Grade", AMBER),
      FrameLevel::Source => ("Source", AMBER),
      FrameLevel::Input => ("Input", BLUE),
      FrameLevel::OnlyInB => ("Only B", MINT),
    };
    let mut help = self.difference_hint(&change, level == FrameLevel::Input);
    if level == FrameLevel::OnlyInB {
      help.push_str("\nThis source only exists in B.");
    }
    let shot = matches!(input.role, InputRole::Shot { .. });
    let role = if shot { detail } else { label };
    let field = if level == FrameLevel::OnlyInB {
      label
    } else {
      change.label
    };
    let glyph = if level == FrameLevel::Input {
      Icon::Link
    } else {
      Icon::History
    };
    // Leave space for the local time. Keep the shot number when the
    // whole label will not fit, or the type of change for other rows.
    let width = |s: &str| s.chars().count() as f32 * 5.4;
    let both = role != field && width(role) + width(field) + 15. <= available;
    let (title, with_icon) = if both {
      (
        format!("{role} · {field}"),
        width(role) + width(field) + 30. <= available,
      )
    } else if !shot
      && matches!(level, FrameLevel::Input | FrameLevel::Source)
      && width(field) + 20. <= available
    {
      (field.to_owned(), true)
    } else if width(role) + 3. <= available {
      (role.to_owned(), width(role) + 18. <= available)
    } else {
      (String::new(), true)
    };
    let at = change.at.clone();
    let path = occurrence(rows, index);
    let button = clickable(SharedString::from(format!("change{path}")), help)
      .h(px(17.))
      .max_w(px(available.max(16.)))
      .gap(px(2.))
      .px(px(2.))
      .rounded(px(3.))
      .bg(rgba(color << 8 | 0x14))
      .hover(|s| s.bg(rgb(DARK)))
      .when(with_icon, |b| b.child(glyph.draw(color, 12.).flex_none()))
      .when(!title.is_empty(), |b| b.child(strong(title, color, 10.)))
      .on_click(cx.listener(move |v, _, w, c| {
        c.stop_propagation();
        let rows = v.preview.frame_inputs(&v.model);
        if v
          .frame_changes()
          .and_then(|p| p.link(&rows, index))
          .is_some_and(|(now, field)| now == level && field.at == &at)
          && occurrence(&rows, index) == path
        {
          v.reveal_difference(&at, w, c);
        }
      }));
    Some(self.trace_control(
      format!("frame-change-{index}"),
      div().flex_none().child(button),
    ))
  }
}
