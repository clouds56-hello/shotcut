//! Output timecode uses the same integer frame starts as the renderer.
//! Source timestamps have their own time base and stay in milliseconds.
use super::*;
use crate::render::{
  FPS,
  clock::{frame_at, frame_start},
};
use gpui::KeyDownEvent;
mod input;
use input::Scale;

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
  text: String,
  bad_paste: bool,
}

impl Clock {
  pub(super) fn new(cx: &App) -> Self {
    Self {
      focus: cx.focus_handle(),
      text: String::new(),
      bad_paste: false,
    }
  }

  pub(super) fn editing(&self, window: &Window) -> bool {
    self.focus.is_focused(window)
  }

  fn clear(&mut self) {
    self.text.clear();
    self.bad_paste = false;
  }

  fn paste(&mut self, text: &str) {
    let value = text.trim();
    self.clear();
    // Never retain unrelated clipboard contents in the viewer or its API.
    if value.is_empty()
      || value.len() > 32
      || !value
        .bytes()
        .all(|b| b.is_ascii_digit() || b"+-:.".contains(&b))
    {
      self.bad_paste = true;
    } else {
      self.text.push_str(value);
    }
  }

  fn key(&mut self, key: &str) {
    if self.bad_paste {
      self.clear();
    }
    match key {
      "delete" | "backspace" => {
        self.text.pop();
      }
      "+" | "-" => {
        self.text.clear();
        self.text.push_str(key);
      }
      k if self.text.len() < 32
        && (matches!(k, ":" | ".") || k.len() == 1 && k.as_bytes()[0].is_ascii_digit()) =>
      {
        self.text.push_str(k)
      }
      _ => {}
    }
  }
}

#[derive(Clone, Copy)]
struct Position {
  scale: Scale,
  at: u64,
  first: u64,
  last: u64,
}

impl Position {
  fn target(self, value: &str) -> Option<u64> {
    let ms = self.scale.resolve(value, self.at)?;
    (self.first..=self.last).contains(&ms).then_some(ms)
  }

  fn input(self, clock: &Clock) -> (String, Option<u64>) {
    if clock.bad_paste {
      return ("Invalid time".into(), None);
    }
    if clock.text.is_empty() {
      return (self.scale.display(self.at), Some(self.at));
    }
    let value = self.scale.expand(&clock.text);
    let target = self.target(&value);
    (value, target)
  }
}

impl Review {
  fn clock_position(&self) -> Option<Position> {
    if self.preview.is_some() {
      return Some(Position {
        scale: Scale::Output,
        at: self.tape_position(),
        first: 0,
        last: self.tape_duration(),
      });
    }
    if !self.snapshot.ready || self.snapshot.error.is_some() {
      return None;
    }
    // At a tape boundary the next clip owns the end timestamp.
    let (at, last) = if self.files.active() {
      (self.file_time(), self.snapshot.end_ms)
    } else {
      (
        self.source_position(self.current()?),
        self.snapshot.end_ms.checked_sub(1)?,
      )
    };
    Some(Position {
      scale: Scale::Source,
      at,
      first: self.snapshot.start_ms,
      last,
    })
  }

  pub(super) fn clock_input(&self, window: &Window) -> Option<serde_json::Value> {
    if !self.clock.editing(window) {
      return None;
    }
    let position = self.clock_position()?;
    let (text, target) = position.input(&self.clock);
    Some(serde_json::json!({
      "clock":if position.scale == Scale::Source {"source"} else {"timeline"},
      "text":text, "valid":target.is_some(), "target_ms":target
    }))
  }

  pub(super) fn seek_source_time(
    &mut self,
    value: &str,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let position = self
      .clock_position()
      .filter(|p| p.scale == Scale::Source)
      .ok_or("Open a playable recording or clip first.")?;
    let at = position
      .target(&Scale::Source.expand(value))
      .ok_or("Use a source timestamp within the current recording or clip.")?;
    if self.files.active() {
      self.seek_file(at, cx)
    } else {
      self.clear_skim(cx);
      self.seek_row(self.current_row().ok_or("Select a clip.")?, at, 0., cx);
      Ok(())
    }
  }

  pub(super) fn output_target(&self, value: &str) -> Option<u64> {
    self
      .clock_position()
      .filter(|p| p.scale == Scale::Output)?
      .target(value)
  }

  fn clock_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
    cx.stop_propagation();
    let key = &event.keystroke;
    if key.modifiers.control || key.modifiers.alt {
      return;
    }
    if key.modifiers.platform {
      match key.key.as_str() {
        "v" if !event.is_held => {
          if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.clock.paste(&text);
          }
        }
        "c" => {
          if let Some(position) = self.clock_position()
            && !self.clock.bad_paste
          {
            cx.write_to_clipboard(ClipboardItem::new_string(position.input(&self.clock).0));
          }
        }
        _ => return,
      }
    } else {
      match key.key.as_str() {
        "escape" => {
          self.clock.clear();
          self.focus_player(window, cx);
        }
        "enter" => {
          if !self.clock.bad_paste && self.clock.text.is_empty() {
            self.focus_player(window, cx);
          } else if let Some(position) = self.clock_position() {
            let (value, target) = position.input(&self.clock);
            if let Some(ms) = target {
              match position.scale {
                Scale::Output => self.seek_tape(ms, 0., cx),
                Scale::Source => {
                  if self.seek_source_time(&value, cx).is_err() {
                    return;
                  }
                }
              }
              self.clock.clear();
              self.focus_player(window, cx);
            }
          }
        }
        "=" if key.modifiers.shift => self.clock.key("+"),
        ";" if key.modifiers.shift => self.clock.key(":"),
        value => self.clock.key(value),
      }
    }
    cx.notify();
  }

  pub(super) fn clock_hint(&self, window: &Window) -> Option<Div> {
    if !self.clock.editing(window) {
      return None;
    }
    let position = self.clock_position()?;
    let (_, target) = position.input(&self.clock);
    let time = |ms| position.scale.display(ms);
    let value = match target {
      None => format!("{} – {}", time(position.first), time(position.last)),
      Some(_) if self.clock.text.is_empty() => match position.scale {
        Scale::Source => "MM:SS.mmm   ·   ± ms".into(),
        Scale::Output => "HH:MM:SS:FF   ·   ± frames".into(),
      },
      Some(ms) => format!("{}  →  {}", time(position.at), time(ms)),
    };
    Some(
      div()
        .absolute()
        .bottom(px(8.))
        .right(px(8.))
        .max_w(relative(0.97))
        .bg(gpui::rgba(0x0c1119ee))
        .rounded(px(3.))
        .px_2()
        .py_1()
        .text_color(rgb(if target.is_some() { TEXT } else { 0xff9c90 }))
        .child(timecode(value).truncate().text_size(px(11.))),
    )
  }

  pub(super) fn viewer_clock(&self, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
    let Some(position) = self.clock_position() else {
      let time = self
        .current()
        .map(|clip| self.source_position(clip))
        .unwrap_or_default();
      return timecode(format_time(time))
        .id("source-clock-offline")
        .text_color(rgb(MUTED));
    };
    let editing = self.clock.editing(window);
    let (value, target) = if editing {
      position.input(&self.clock)
    } else {
      (position.scale.display(position.at), Some(position.at))
    };
    let (id, title, format_hint) = match position.scale {
      Scale::Source => (
        "source-clock",
        "Source time",
        "[H:]MM:SS.mmm  ·  Digits end in milliseconds",
      ),
      Scale::Output => (
        "program-clock",
        "Timeline timecode",
        "HH:MM:SS:FF  ·  Digits end in frames",
      ),
    };
    let tip = format!(
      "{title}   {} – {}\n{format_hint}\n+ or − for an offset   ·   ⌘C / ⌘V   ·   Enter to seek   ·   Esc to cancel",
      position.scale.display(position.first),
      position.scale.display(position.last)
    );
    let valid = target.is_some();
    let clock = div()
      .id(id)
      .role(gpui::Role::TextInput)
      .aria_label(format!("{title}  {value}"))
      .aria_description(tip.clone())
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
      .child(
        timecode(value)
          .text_size(px(if self.files.active() { 12. } else { 14. }))
          .max_w(px(154.))
          .truncate()
          .text_ellipsis_start(),
      )
      .tooltip(hint(tip))
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(|v, _, w, cx| {
          if !v.notes.composing() && !v.tape.dragging() && v.scrub.is_none() {
            if v.transport_rate() != 0. {
              v.transport(transport::Transport::Stop, w, cx);
            }
            v.clock.clear();
            v.clock.focus.focus(w, cx);
            cx.notify();
          }
        }),
      )
      .on_key_down(cx.listener(Self::clock_key))
      .when(editing, |clock| {
        clock.on_mouse_down_out(cx.listener(|v, _, w, cx| {
          v.clock.clear();
          v.focus_player(w, cx);
          cx.notify();
        }))
      });
    #[cfg(feature = "visual-tests")]
    let clock = clock.when(self.offscreen, |d| d.child(self.measure_monitor(id)));
    clock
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
