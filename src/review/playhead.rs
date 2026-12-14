//! Output timecode uses the same integer frame starts as the renderer.
//! Source timestamps have their own time base and stay in milliseconds.
use super::*;
use crate::render::FPS;
use gpui::KeyDownEvent;

fn frame_at(ms: u64) -> u64 {
  // Frame n starts at floor(n * 1000 / FPS), including 33 and 66 ms.
  (((u128::from(ms) + 1) * u128::from(FPS) - 1) / 1000) as u64
}

fn frame_start(frame: u64) -> u64 {
  (u128::from(frame) * 1000 / u128::from(FPS)).min(u128::from(u64::MAX)) as u64
}

pub(super) fn frame_edge(ms: u64, back: bool) -> u64 {
  if back {
    frame_start(frame_at(ms.saturating_sub(1)))
  } else {
    frame_start(frame_at(ms) + 1)
  }
}

pub(super) fn format(ms: u64) -> String {
  let frame = frame_at(ms);
  let secs = frame / FPS;
  format!(
    "{:02}:{:02}:{:02}:{:02}",
    secs / 3600,
    secs / 60 % 60,
    secs % 60,
    frame % FPS
  )
}

pub(super) fn parse(text: &str) -> Option<u64> {
  let mut fields = text.split(':');
  let mut number = |hour: bool| {
    let field = fields.next()?;
    if field.len() < 2 || (!hour && field.len() != 2) || !field.bytes().all(|c| c.is_ascii_digit())
    {
      return None;
    }
    field.parse::<u64>().ok()
  };
  let (hours, minutes, seconds, frames) = (
    number(true)?,
    number(false)?,
    number(false)?,
    number(false)?,
  );
  if fields.next().is_some() || minutes >= 60 || seconds >= 60 || frames >= FPS {
    return None;
  }
  hours
    .checked_mul(3_600_000)?
    .checked_add(minutes * 60_000 + seconds * 1000 + frame_start(frames))
}

pub(super) struct Clock {
  focus: FocusHandle,
  digits: String,
}

impl Clock {
  pub(super) fn new(cx: &App) -> Self {
    Self {
      focus: cx.focus_handle(),
      digits: String::new(),
    }
  }

  pub(super) fn editing(&self, window: &Window) -> bool {
    self.focus.is_focused(window)
  }

  fn input(&self) -> String {
    let s = format!("{:0>8}", self.digits);
    let hour = s.len() - 6;
    format!(
      "{}:{}:{}:{}",
      &s[..hour],
      &s[hour..hour + 2],
      &s[hour + 2..hour + 4],
      &s[hour + 4..]
    )
  }
}

impl Review {
  fn clock_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
    cx.stop_propagation();
    let key = &event.keystroke;
    if key.modifiers.platform || key.modifiers.control || key.modifiers.alt {
      return;
    }
    match key.key.as_str() {
      "escape" => self.focus_player(window, cx),
      "enter" => {
        if self.clock.digits.is_empty() {
          self.focus_player(window, cx);
        } else if let Some(ms) = parse(&self.clock.input()).filter(|&ms| ms <= self.tape_duration())
        {
          self.focus_player(window, cx);
          self.seek_tape(ms, 0., cx);
        }
      }
      "backspace" | "delete" => {
        self.clock.digits.pop();
      }
      digit if digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit() => {
        if self.clock.digits.len() < format(self.tape_duration()).len() - 3 {
          self.clock.digits.push_str(digit);
        }
      }
      _ => return,
    }
    cx.notify();
  }

  pub(super) fn output_clock(&self, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
    let editing = self.clock.editing(window);
    let value = if editing && !self.clock.digits.is_empty() {
      self.clock.input()
    } else {
      format(self.tape_position())
    };
    let valid = !editing || parse(&value).is_some_and(|ms| ms <= self.tape_duration());
    let tip = if !valid {
      format!(
        "Enter a position through {} with frames 00–{:02}",
        format(self.tape_duration()),
        FPS - 1
      )
    } else {
      format!("Timeline · {FPS} fps    Type HHMMSSFF    Enter to seek    Esc to cancel")
    };
    div()
      .id("program-clock")
      .track_focus(&self.clock.focus)
      .flex_none()
      .cursor_text()
      .rounded(px(3.))
      .bg(rgb(if editing { SELECTED } else { BASE }))
      .px_1()
      .py(px(2.))
      .border_1()
      .border_color(rgb(if !valid {
        PLAYHEAD
      } else if editing {
        ACCENT
      } else {
        BASE
      }))
      .hover(|style| style.border_color(rgb(ACCENT)))
      .text_color(rgb(if valid { ACCENT } else { PLAYHEAD }))
      .child(timecode(value).text_size(px(14.)))
      .tooltip(hint(tip))
      .on_click(cx.listener(|v, _, w, cx| {
        if !v.notes.composing() && !v.tape.dragging() {
          if v.transport_rate() != 0. {
            v.transport(transport::Transport::Stop, w, cx);
          }
          v.clock.digits.clear();
          v.clock.focus.focus(w, cx);
          cx.notify();
        }
      }))
      .on_key_down(cx.listener(Self::clock_key))
      .when(editing, |clock| {
        clock.on_mouse_down_out(cx.listener(|v, _, w, cx| {
          v.focus_player(w, cx);
          cx.notify();
        }))
      })
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn every_frame_start_agrees_with_stepping_and_seeking() {
    for second in [0, 59, 3599, 86_400, 360_000] {
      for ms in second * 1000..(second + 1) * 1000 {
        let start = parse(&format(ms)).unwrap();
        assert!(start <= ms);
        assert_eq!(frame_edge(ms, false), frame_edge(start, false));
        assert_eq!(frame_edge(frame_edge(ms, false), true), start);
      }
    }
    assert_eq!(format(1766), "00:00:01:23");
    assert_eq!(format(1999), "00:00:01:29");
    assert_eq!(parse("01:02:03:02"), Some(3_723_066));
  }

  #[test]
  fn invalid_fields_are_never_carried_into_other_units() {
    for text in [
      "0:00:00:00",
      "00:00:00:30",
      "00:60:00:00",
      "00:00:60:00",
      "00:00:00:1",
      "00:00:00:00:",
      "+1:02:03:04",
      "18446744073709551615:00:00:00",
    ] {
      assert_eq!(parse(text), None, "{text}");
    }
  }
}
