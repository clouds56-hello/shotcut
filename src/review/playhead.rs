//! Output timecode uses the same integer frame starts as the renderer.
//! Source timestamps have their own time base and stay in milliseconds.
use super::*;
use crate::render::{
  FPS,
  clock::{frame_at, frame_start},
};
use gpui::KeyDownEvent;
use source_viewer::{Pane, Request};
mod input;
mod jog;
use input::Scale;
pub(super) use jog::Jog;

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

// The primary clock belongs to Files, Clips or the sequence. Only the
// independent player on the left can own the second focus handle.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
  Primary,
  SourceViewer,
}

pub(super) struct Clock {
  primary: FocusHandle,
  source: FocusHandle,
  text: String,
  bad_paste: bool,
}

impl Clock {
  pub(super) fn new(cx: &App) -> Self {
    Self {
      primary: cx.focus_handle(),
      source: cx.focus_handle(),
      text: String::new(),
      bad_paste: false,
    }
  }

  pub(super) fn editing(&self, window: &Window) -> bool {
    self.focused(window).is_some()
  }

  fn focused(&self, window: &Window) -> Option<Target> {
    [Target::Primary, Target::SourceViewer]
      .into_iter()
      .find(|&target| self.handle(target).is_focused(window))
  }

  fn handle(&self, target: Target) -> &FocusHandle {
    match target {
      Target::Primary => &self.primary,
      Target::SourceViewer => &self.source,
    }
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
pub(super) struct Position {
  scale: Scale,
  at: u64,
  first: u64,
  last: u64,
}

impl Position {
  pub(super) fn source(at: u64, first: u64, last: u64) -> Self {
    Self {
      scale: Scale::Source,
      at,
      first,
      last,
    }
  }

  pub(super) fn entered(self, text: &str) -> Option<u64> {
    self.target(&self.scale.expand(text))
  }

  pub(super) fn checked(self, ms: u64) -> Option<u64> {
    (self.first..=self.last).contains(&ms).then_some(ms)
  }

  fn target(self, value: &str) -> Option<u64> {
    self.checked(self.scale.resolve(value, self.at)?)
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
  fn clock_position(&self, target: Target) -> Option<Position> {
    if target == Target::SourceViewer {
      if !self.source_viewer_visible() || self.source_viewer_skim().is_some() {
        return None;
      }
      return self.source_viewer.as_ref()?.clock_position();
    }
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
    Some(Position::source(at, self.snapshot.start_ms, last))
  }

  fn active_clock(&self, window: &Window) -> Option<(Target, Position)> {
    let id = self.clock.focused(window)?;
    Some((id, self.clock_position(id)?))
  }

  pub(super) fn clock_input(&self, window: &Window) -> Option<serde_json::Value> {
    let (_, position) = self.active_clock(window)?;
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
      .clock_position(Target::Primary)
      .filter(|p| p.scale == Scale::Source)
      .ok_or("Open a playable recording or clip first.")?;
    let at = position
      .entered(value)
      .ok_or("Use a source timestamp within the current recording or clip.")?;
    self.seek_primary_source(at, cx)
  }

  fn seek_primary_source(&mut self, at: u64, cx: &mut Context<Self>) -> Result<(), String> {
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
      .clock_position(Target::Primary)
      .filter(|p| p.scale == Scale::Output)?
      .entered(value)
  }

  fn submit_clock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some((id, position)) = self.active_clock(window) else {
      return;
    };
    let (_, Some(ms)) = position.input(&self.clock) else {
      return;
    };
    if !self.clock.text.is_empty() && self.seek_clock(id, position.scale, ms, window, cx).is_err() {
      return;
    }
    self.clock.clear();
    self.focus_player(window, cx);
  }

  fn seek_clock(
    &mut self,
    id: Target,
    scale: Scale,
    ms: u64,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    match (id, scale) {
      (Target::SourceViewer, _) => self.source_viewer_action(Request::seek(ms), window, cx),
      (Target::Primary, Scale::Source) => self.seek_primary_source(ms, cx),
      (Target::Primary, Scale::Output) => {
        self.seek_tape(ms, 0., cx);
        Ok(())
      }
    }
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
          if let Some((_, position)) = self.active_clock(window)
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
        "enter" if !event.is_held => self.submit_clock(window, cx),
        "=" if key.modifiers.shift => self.clock.key("+"),
        ";" if key.modifiers.shift => self.clock.key(":"),
        value => self.clock.key(value),
      }
    }
    cx.notify();
  }

  pub(super) fn clock_hint(&self, id: Target, window: &Window) -> Option<Div> {
    if let Some(jog) = self.jog.filter(|jog| jog.target == id) {
      return Some(jog.hint());
    }
    if self.clock.focused(window) != Some(id) {
      return None;
    }
    let position = self.clock_position(id)?;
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

  pub(super) fn edit_viewer_time(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let target = if self.source_has_keys() {
      Target::SourceViewer
    } else {
      Target::Primary
    };
    self.start_clock(target, window, cx);
  }

  fn start_clock(&mut self, id: Target, window: &mut Window, cx: &mut Context<Self>) {
    if !self.pause_clock(id, window, cx) {
      return;
    }
    self.clock.clear();
    self.clock.handle(id).focus(window, cx);
    cx.notify();
  }

  fn pause_clock(&mut self, id: Target, window: &mut Window, cx: &mut Context<Self>) -> bool {
    if self.notes.composing()
      || self.jog.is_some()
      || self.preview_drag.is_some()
      || self.tape.dragging()
      || self.scrub.is_some()
      || self.source_viewer_dragging()
      || self.clock_position(id).is_none()
    {
      return false;
    }
    match id {
      Target::SourceViewer => {
        if self
          .source_viewer_action(Request::Pause {}, window, cx)
          .is_err()
        {
          return false;
        }
        self.select_pane(Pane::Source, cx);
      }
      Target::Primary => {
        self.select_timeline(cx);
        if self.transport_rate() != 0. {
          self.transport(transport::Transport::Stop, window, cx);
        }
      }
    }
    true
  }

  pub(super) fn viewer_clock(
    &self,
    owner: Target,
    window: &Window,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let Some(position) = self.clock_position(owner) else {
      let time = match owner {
        Target::SourceViewer => "--:--.---".into(),
        Target::Primary => format_time(
          self
            .current()
            .map(|clip| self.source_position(clip))
            .unwrap_or_default(),
        ),
      };
      return timecode(time)
        .id("source-clock-offline")
        .text_color(rgb(MUTED));
    };
    let dual = self.dual_view();
    let editing = self.clock.focused(window) == Some(owner);
    let color = if owner == Target::SourceViewer {
      source_viewer::SOURCE
    } else {
      ACCENT
    };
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
      "{title}   {} – {}\n{format_hint}\n+ or − for an offset   ·   ⌘C / ⌘V\nEnter to edit or seek   ·   Esc to cancel",
      position.scale.display(position.first),
      position.scale.display(position.last)
    );
    let valid = target.is_some();
    let clock = div()
      .id(id)
      .role(gpui::Role::TextInput)
      .aria_label(format!("{title}  {value}"))
      .aria_description(tip.clone())
      .track_focus(self.clock.handle(owner))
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
        color
      } else {
        BASE
      }))
      .hover(|style| style.border_color(rgb(color)))
      .text_color(rgb(if valid { color } else { PLAYHEAD }))
      .child(
        timecode(value)
          .text_size(px(if dual || self.files.active() {
            12.
          } else {
            14.
          }))
          .when(dual, |label| {
            label
              .min_w(px(if owner == Target::Primary { 88. } else { 73. }))
              .text_right()
          })
          .max_w(px(if dual { 106. } else { 154. }))
          .truncate()
          .text_ellipsis_start(),
      )
      .tooltip(hint(tip))
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, _, w, cx| v.start_clock(owner, w, cx)),
      )
      .on_key_down(cx.listener(Self::clock_key))
      .when(editing, |clock| {
        clock.on_mouse_down_out(cx.listener(move |v, _, w, cx| {
          if v.clock.focused(w) == Some(owner) {
            v.clock.clear();
            v.focus_player(w, cx);
            cx.notify();
          }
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
