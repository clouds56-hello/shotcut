//! A focused number belongs to one placement. Only Enter publishes it.
use super::*;
use gpui::KeyDownEvent;

pub(in crate::review) struct Entry {
  pub(super) key: usize,
  pub(super) field: Field,
  pub(super) focus: FocusHandle,
  original: ClipAudio,
  span: FadeEnvelope,
  text: String,
  bad_paste: bool,
}

impl Field {
  fn parse(self, text: &str) -> Option<f64> {
    if !text
      .bytes()
      .all(|b| b.is_ascii_digit() || b"+-.".contains(&b))
    {
      return None;
    }
    match self {
      Self::GainDb => {
        if text
          .split_once('.')
          .is_some_and(|(_, decimal)| decimal.len() > 2)
        {
          return None;
        }
        let value = text.parse().ok()?;
        (AudioGain::MIN_DB..=AudioGain::MAX_DB)
          .contains(&value)
          .then_some(value)
      }
      Self::FadeInMs | Self::FadeOutMs => text.parse::<u32>().ok().map(f64::from),
      Self::FadeInMidpointPct | Self::FadeOutMidpointPct => {
        FadeCurve::try_from(text.parse::<u8>().ok()?)
          .ok()
          .map(|c| f64::from(c.percent()))
      }
      Self::Balance => {
        let value: i16 = text.parse().ok()?;
        (-ClipAudio::MAX_BALANCE..=ClipAudio::MAX_BALANCE)
          .contains(&value)
          .then_some(f64::from(value))
      }
    }
  }

  fn get(self, audio: ClipAudio) -> f64 {
    match self {
      Self::GainDb => audio.gain_db,
      Self::Balance => f64::from(audio.balance),
      Self::FadeInMs => audio.fade_in_ms as f64,
      Self::FadeOutMs => audio.fade_out_ms as f64,
      Self::FadeInMidpointPct => f64::from(audio.fade_in_midpoint_pct.percent()),
      Self::FadeOutMidpointPct => f64::from(audio.fade_out_midpoint_pct.percent()),
    }
  }

  pub(super) fn format(self, value: f64) -> String {
    match self {
      Self::GainDb if (value * 10. - (value * 10.).round()).abs() > 0.0001 => format!("{value:.2}"),
      Self::GainDb => format!("{value:.1}"),
      _ => format!("{value:.0}"),
    }
  }

  pub(super) fn label(self, audio: ClipAudio) -> String {
    self.format(self.get(audio))
  }

  pub(super) fn entry(self) -> &'static str {
    match self {
      Self::GainDb => "audio-gain-value",
      Self::Balance => "audio-balance-value",
      Self::FadeInMs => "audio-fade-in-value",
      Self::FadeOutMs => "audio-fade-out-value",
      Self::FadeInMidpointPct => "audio-curve-in-value",
      Self::FadeOutMidpointPct => "audio-curve-out-value",
    }
  }

  pub(super) fn range(self, span: FadeEnvelope) -> String {
    match self.edge() {
      Some(edge) => format!("0 to {} ms", span.max_duration(edge)),
      None if self.curve_edge().is_some() => "10 to 90% at halfway · 50% is linear".into(),
      None if self == Field::GainDb => "−60 to +12 dB".into(),
      None => "−100 left to +100 right".into(),
    }
  }

  fn step(self, value: f64, up: bool, large: bool) -> String {
    let sign = if up { 1. } else { -1. };
    let delta = sign * if large { 10. } else { 1. };
    self.format(match self {
      Self::GainDb => (value + delta * 0.1).clamp(AudioGain::MIN_DB, AudioGain::MAX_DB),
      Self::Balance => (value + delta).clamp(-100., 100.),
      Self::FadeInMidpointPct | Self::FadeOutMidpointPct => {
        (value + delta).clamp(f64::from(FadeCurve::MIN), f64::from(FadeCurve::MAX))
      }
      Self::FadeInMs | Self::FadeOutMs => (value + delta).max(0.),
    })
  }
}

impl Entry {
  pub(super) fn preview(&self) -> Option<(usize, ClipAudio)> {
    if self.bad_paste {
      return None;
    }
    let mut proposal = self.original;
    if !self.text.is_empty() {
      let value = self.field.parse(&self.text)?;
      if let Some(edge) = self.field.edge() {
        let ms = value as u64;
        if ms > self.span.max_duration(edge) {
          return None;
        }
        proposal = proposal.with_fade(self.span, edge, ms);
      } else {
        self.field.set(&mut proposal, value);
      }
    }
    Some((self.key, proposal))
  }

  fn initial(&self) -> f64 {
    self.field.edge().map_or_else(
      || self.field.get(self.original),
      |e| self.span.duration(e) as f64,
    )
  }

  pub(super) fn range(&self) -> String {
    self.field.range(self.span)
  }

  pub(super) fn shown(&self) -> String {
    if self.bad_paste {
      "—".into()
    } else if self.text.is_empty() {
      self.field.format(self.initial())
    } else {
      self.text.clone()
    }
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

  fn key(&mut self, key: &str, shift: bool) {
    self.bad_paste = false;
    match key {
      "backspace" | "delete" => {
        self.text.pop();
      }
      "up" | "down" => {
        let current = self
          .field
          .parse(&self.text)
          .unwrap_or_else(|| self.initial());
        self.text = self.field.step(current, key == "up", shift);
        if let Some(edge) = self.field.edge() {
          let limit = self.span.max_duration(edge);
          if self.text.parse::<u64>().is_ok_and(|n| n > limit) {
            self.text = limit.to_string();
          }
        }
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
  pub(in crate::review) fn audio_input_state(&self) -> Value {
    let Some(input) = &self.audio_entry else {
      return Value::Null;
    };
    json!({"shot_id":self.shot_id(input.key),"field":input.field,
      "text":input.shown(),"valid":input.preview().is_some()})
  }

  pub(in crate::review) fn check_audio_entry(&mut self, w: &Window) {
    if self.audio_entry.as_ref().is_some_and(|input| {
      !input.focus.is_focused(w)
        || !self.offscreen && !w.is_window_active()
        || self.studio.section != studio::Section::Audio
        || self.panel_layout(w.viewport_size().width).inspector == 0
        || Some(input.key) != self.current_audio_key()
        || self.clip_without_audio(input.key)
        || self.tape.recipe.audio(self.shot_id(input.key)) != input.original
    }) {
      self.audio_entry = None;
    }
  }

  pub(super) fn start_audio_entry(
    &mut self,
    key: usize,
    field: Field,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if !self.can_adjust_audio(key) || self.current_audio_key() != Some(key) {
      return;
    }
    self.pause_for_input(cx);
    self.clear_skim(cx);
    let focus = cx.focus_handle();
    focus.focus(w, cx);
    let original = self.tape.recipe.audio(self.shot_id(key));
    self.audio_entry = Some(Entry {
      focus,
      key,
      field,
      original,
      span: self.fade_span(key, original),
      text: String::new(),
      bad_paste: false,
    });
    cx.notify();
  }

  pub(super) fn audio_entry_key(
    &mut self,
    event: &KeyDownEvent,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let Some(input) = self.audio_entry.as_mut() else {
      return;
    };
    cx.stop_propagation();
    let stroke = &event.keystroke;
    let key = stroke.key.as_str();
    if stroke.modifiers.platform {
      match key {
        "v" if !event.is_held => {
          if let Some(text) = cx.read_from_clipboard().and_then(|v| v.text()) {
            input.paste(&text);
          }
        }
        "c" if !input.bad_paste => cx.write_to_clipboard(ClipboardItem::new_string(input.shown())),
        "a" => {
          input.text.clear();
          input.bad_paste = false;
        }
        _ => return,
      }
    } else if key == "escape" {
      self.audio_entry = None;
      self.focus_player(w, cx);
    } else if key == "enter" && !event.is_held {
      if let Some((key, proposal)) = input.preview() {
        let original = input.original;
        self.audio_entry = None;
        self.focus_player(w, cx);
        if self.current_audio_key() == Some(key)
          && self.tape.recipe.audio(self.shot_id(key)) == original
        {
          self.commit_audio(key, proposal, cx);
        }
      }
    } else if !stroke.modifiers.alt && !stroke.modifiers.control {
      input.key(key, stroke.modifiers.shift);
    }
    cx.notify();
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn audio_inspector_validates_decimals_bounds_and_direction() {
    for text in ["12.01", "-60.01", "1.2.3", "-", "1e1", "NaN", ".123"] {
      assert_eq!(Field::GainDb.parse(text), None);
    }
    assert_eq!(Field::GainDb.parse("-6.25"), Some(-6.25));
    assert_eq!(Field::GainDb.parse("+12"), Some(12.));
    assert_eq!(Field::Balance.parse("2.7"), None);
    assert_eq!(Field::Balance.parse("-101"), None);
    assert_eq!(Field::Balance.parse("+100"), Some(100.));
    assert_eq!(Field::GainDb.step(-6.25, true, false), "-6.15");
    assert_eq!(Field::GainDb.step(-60., false, true), "-60.0");
    assert_eq!(Field::Balance.step(92., true, true), "100");
  }
}
