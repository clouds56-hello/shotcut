//! Clip Inspector number fields share editing, paste and focus feedback.
use super::*;
use gpui::KeyDownEvent;

#[derive(Default)]
pub(in crate::review) struct Number {
  pub text: String,
  pub bad_paste: bool,
}

pub(in crate::review) enum Action {
  Edit,
  Cancel,
  Commit,
}

impl Number {
  pub(in crate::review) fn edit(
    &mut self,
    event: &KeyDownEvent,
    initial: String,
    step: impl FnOnce(&str, bool, bool) -> String,
    cx: &mut Context<Review>,
  ) -> Action {
    cx.stop_propagation();
    let stroke = &event.keystroke;
    let key = stroke.key.as_str();
    if stroke.modifiers.platform {
      match key {
        "v" if !event.is_held => {
          if let Some(text) = cx.read_from_clipboard().and_then(|v| v.text()) {
            self.paste(&text);
          }
        }
        "c" if !self.bad_paste => cx.write_to_clipboard(ClipboardItem::new_string(initial)),
        "a" => *self = Self::default(),
        _ => {}
      }
    } else if key == "escape" {
      return Action::Cancel;
    } else if key == "enter" && !event.is_held {
      return Action::Commit;
    } else if !stroke.modifiers.alt && !stroke.modifiers.control {
      self.key(key, stroke.modifiers.shift, step);
    }
    Action::Edit
  }

  fn paste(&mut self, text: &str) {
    let text = text.trim();
    // Keep arbitrary clipboard contents out of both the viewer and the API.
    self.text.clear();
    self.bad_paste = text.is_empty()
      || text.len() > 10
      || !text
        .chars()
        .all(|c| c.is_ascii_digit() || "+-−.,".contains(c));
    if !self.bad_paste {
      self.text = text.replace('−', "-").replace(',', ".");
    }
  }

  fn key(&mut self, key: &str, shift: bool, step: impl FnOnce(&str, bool, bool) -> String) {
    self.bad_paste = false;
    match key {
      "backspace" | "delete" => {
        self.text.pop();
      }
      "up" | "down" => {
        self.text = step(&self.text, key == "up", shift);
      }
      "-" | "+" | "=" => {
        if self.text.starts_with(['+', '-']) {
          self.text.remove(0);
        }
        self.text.insert(0, if key == "-" { '-' } else { '+' });
      }
      "." | "," if !self.text.contains('.') => self.text.push('.'),
      digit if digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit() && self.text.len() < 9 => {
        self.text.push_str(digit)
      }
      _ => {}
    }
  }
}

impl Review {
  pub(in crate::review) fn clip_number(
    &self,
    id: &'static str,
    label: &str,
    range: String,
    text: String,
    valid: Option<bool>,
    enabled: bool,
  ) -> Stateful<Div> {
    let tip = format!("{label}    {range}\n↑ ↓ to adjust · Shift for larger steps");
    let editing = valid.is_some();
    let color = if valid == Some(false) {
      PLAYHEAD
    } else {
      ACCENT
    };
    let number = div()
      .id(id)
      .relative()
      .role(gpui::Role::TextInput)
      .aria_label(format!("{}  {text}", label))
      .aria_description(tip.clone())
      .rounded(px(3.))
      .w(px(68.))
      .h(px(22.))
      .border_1()
      .px_1()
      .bg(rgb(if editing { SELECTED } else { BASE }))
      .border_color(rgb(if editing { color } else { BASE }))
      .text_color(rgb(color))
      .flex()
      .items_center()
      .justify_end()
      .child(
        timecode(text)
          .text_size(px(12.))
          .truncate()
          .text_ellipsis_start(),
      );
    if !enabled {
      return number.opacity(0.55);
    }
    #[cfg(feature = "visual-tests")]
    let number = number.when(self.offscreen, |b| b.child(self.measure_monitor(id)));
    number
      .cursor_text()
      .hover(|s| s.border_color(rgb(color)))
      .tooltip(hint(tip))
  }
}

pub(super) type SliderBounds = std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>;

impl Review {
  pub(super) fn clip_slider(
    &self,
    id: &'static str,
    label: String,
    at: f32,
    neutral: f32,
    dragging: bool,
  ) -> (Stateful<Div>, SliderBounds) {
    let bounds = SliderBounds::default();
    let down = bounds.clone();
    let thumb = div()
      .absolute()
      .left(relative(at))
      .top(px(5.))
      .ml(px(-5.))
      .size(px(10.))
      .rounded_full()
      .bg(rgb(if dragging { GOLD } else { TEXT }));
    #[cfg(feature = "visual-tests")]
    let thumb = thumb.when(self.offscreen, |d| d.child(self.measure_monitor(id)));
    // Reserve half a thumb at each end inside the interactive bounds.
    // Both 0% and 100% must be draggable from the entire thumb.
    let rail = div()
      .relative()
      .mx(px(5.))
      .h(px(20.))
      .child(
        canvas(move |b, _, _| bounds.set(Some(b)), |_, (), _, _| {})
          .absolute()
          .size_full(),
      )
      .child(
        div()
          .absolute()
          .w_full()
          .top(px(9.))
          .h(px(3.))
          .bg(rgb(BORDER))
          .child(
            div()
              .absolute()
              .left(relative(at.min(neutral)))
              .w(relative((at - neutral).abs()))
              .h_full()
              .bg(rgb(ACCENT)),
          ),
      )
      .child(
        div()
          .absolute()
          .left(relative(neutral))
          .top(px(5.))
          .h(px(11.))
          .w(px(1.))
          .bg(rgb(MUTED)),
      )
      .child(thumb);

    let track = div()
      .id(id)
      .relative()
      .role(gpui::Role::Slider)
      .aria_label(label)
      .child(rail);
    (track, down)
  }
}
