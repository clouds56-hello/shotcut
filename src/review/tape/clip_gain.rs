//! A1 gain belongs to a placement, even when several shots use the same
//! recording. The temporary fader value stays out of the saved recipe.
mod view;
pub(super) use view::db;
mod entry;
mod fades;
mod inspector;
pub(in crate::review) use entry::Entry;

use super::*;
use crate::effects::{AudioGain, ClipAudio};
use crate::fades::{FadeCurve, FadeEdge, FadeEnvelope};
use gpui::MouseDownEvent;
use serde_json::{Value, json};

#[derive(Clone, Copy)]
pub(in crate::review) struct Drag {
  key: usize,
  control: Control,
  origin: Pixels,
  last_position: Pixels,
  original: ClipAudio,
  preview: ClipAudio,
}

#[derive(Clone, Copy)]
enum Control {
  GainLine(f32),
  Slider(Rail, f32),
  Fade(fades::Movement),
}

#[derive(Clone, Copy, PartialEq)]
enum Rail {
  Volume,
  Balance,
}

impl Rail {
  fn field(self) -> Field {
    match self {
      Self::Volume => Field::GainDb,
      Self::Balance => Field::Balance,
    }
  }

  fn position(self, audio: ClipAudio) -> f32 {
    match self {
      Self::Volume => position(audio.gain_db),
      Self::Balance => 0.5 + f32::from(audio.balance) / 200.,
    }
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum Field {
  GainDb,
  Balance,
  FadeInMs,
  FadeOutMs,
  FadeInMidpointPct,
  FadeOutMidpointPct,
}

impl Field {
  fn fade(edge: FadeEdge) -> Self {
    match edge {
      FadeEdge::In => Self::FadeInMs,
      FadeEdge::Out => Self::FadeOutMs,
    }
  }

  fn midpoint(edge: FadeEdge) -> Self {
    match edge {
      FadeEdge::In => Self::FadeInMidpointPct,
      FadeEdge::Out => Self::FadeOutMidpointPct,
    }
  }

  fn curve_edge(self) -> Option<FadeEdge> {
    match self {
      Self::FadeInMidpointPct => Some(FadeEdge::In),
      Self::FadeOutMidpointPct => Some(FadeEdge::Out),
      _ => None,
    }
  }

  fn edge(self) -> Option<FadeEdge> {
    match self {
      Self::FadeInMs => Some(FadeEdge::In),
      Self::FadeOutMs => Some(FadeEdge::Out),
      _ => None,
    }
  }

  fn slider(self) -> &'static str {
    match self {
      Self::GainDb => "audio-gain",
      Self::Balance => "audio-balance",
      Self::FadeInMs => "clip-fade-in",
      Self::FadeOutMs => "clip-fade-out",
      Self::FadeInMidpointPct => "clip-curve-in",
      Self::FadeOutMidpointPct => "clip-curve-out",
    }
  }

  fn set(self, settings: &mut ClipAudio, value: f64) {
    match self {
      Self::GainDb => settings.gain_db = value,
      Self::Balance => settings.balance = value as i16,
      Self::FadeInMs => settings.fade_in_ms = value as u64,
      Self::FadeOutMs => settings.fade_out_ms = value as u64,
      Self::FadeInMidpointPct | Self::FadeOutMidpointPct => {
        let curve = FadeCurve::try_from(value as u8).expect("Validated midpoint");
        if self == Self::FadeInMidpointPct {
          settings.fade_in_midpoint_pct = curve;
        } else {
          settings.fade_out_midpoint_pct = curve;
        }
      }
    }
  }
}

// Give the +/-12 dB range most of the travel, with a longer tail for
// reducing loud background sound. Keep unity at 65% of the lane.
pub(in crate::review) fn position(db: f64) -> f32 {
  if db < -12. {
    (0.30 * (db - AudioGain::MIN_DB) / (-12. - AudioGain::MIN_DB)) as f32
  } else {
    (0.30 + 0.70 * (db + 12.) / (AudioGain::MAX_DB + 12.)) as f32
  }
}

pub(in crate::review) fn gain_at(fraction: f32) -> f64 {
  let f = f64::from(fraction.clamp(0., 1.));
  let db = if f < 0.30 {
    AudioGain::MIN_DB + f / 0.30 * (-12. - AudioGain::MIN_DB)
  } else {
    -12. + (f - 0.30) / 0.70 * (AudioGain::MAX_DB + 12.)
  };
  (db * 10.).round() / 10.
}

impl Drag {
  fn field(self) -> Field {
    match self.control {
      Control::GainLine(_) => Field::GainDb,
      Control::Slider(rail, _) => rail.field(),
      Control::Fade(movement) if movement.curve.is_some() => Field::midpoint(movement.edge),
      Control::Fade(movement) => Field::fade(movement.edge),
    }
  }

  fn horizontal(self) -> bool {
    match self.control {
      Control::GainLine(_) => false,
      Control::Fade(m) => m.curve.is_none(),
      Control::Slider(..) => true,
    }
  }

  #[cfg(feature = "visual-tests")]
  pub(in crate::review) fn control(self) -> &'static str {
    if matches!(self.control, Control::GainLine(_)) {
      "clip-gain-line"
    } else {
      self.field().slider()
    }
  }

  fn update(&mut self, coordinate: Pixels, free: bool) {
    self.last_position = coordinate;
    let delta = f32::from(coordinate - self.origin);
    self.preview = self.original;
    match &mut self.control {
      Control::Fade(movement) => self.preview = movement.update(self.original, delta, free),
      Control::GainLine(height) => {
        if delta.abs() >= 1. {
          let db = gain_at(position(self.original.gain_db) - delta / *height);
          self.preview.gain_db = if !free && db.abs() <= 1. { 0. } else { db };
        }
      }
      Control::Slider(rail, width) => {
        let fraction = (delta / *width).clamp(0., 1.);
        if (fraction - rail.position(self.original)).abs() * *width < 0.5 {
          return;
        }
        let (value, snap) = match rail {
          Rail::Volume => (gain_at(fraction), 0.5),
          Rail::Balance => (f64::from((fraction * 200. - 100.).round()), 3.),
        };
        rail.field().set(
          &mut self.preview,
          if !free && value.abs() <= snap {
            0.
          } else {
            value
          },
        );
      }
    }
  }
}

impl Review {
  fn current_audio_key(&self) -> Option<usize> {
    self.preview.as_ref()?;
    let key = *self.visible.get(self.monitor_point()?.1.row)?;
    self.clip_at(key).image_sha256.is_none().then_some(key)
  }

  fn fade_span(&self, key: usize, audio: ClipAudio) -> FadeEnvelope {
    let row = self
      .tape
      .map
      .row(key)
      .expect("A1 placement on the timeline");
    audio.fades(self.tape.timing(), row)
  }

  fn fitted_audio(&self, key: usize, audio: ClipAudio) -> ClipAudio {
    let fades = self.fade_span(key, audio);
    ClipAudio {
      fade_in_ms: fades.fade_in_ms,
      fade_out_ms: fades.fade_out_ms,
      ..audio
    }
  }

  pub(in crate::review) fn clip_audio_state(&self) -> Value {
    let Some(key) = self.current_audio_key() else {
      return Value::Null;
    };
    let id = self.shot_id(key);
    let audio = self.tape.recipe.audio(id);
    let span = self.fade_span(key, audio);
    json!({"shot_id":id,"gain_db":audio.gain_db,"muted":audio.muted,"balance":audio.balance,
      "fade_in_ms":span.fade_in_ms,"fade_out_ms":span.fade_out_ms,
      "fade_in_midpoint_pct":span.fade_in_midpoint_pct,"fade_out_midpoint_pct":span.fade_out_midpoint_pct})
  }

  pub(in crate::review) fn clip_gain_drag_state(&self) -> Value {
    let Some(drag) = self.tape.gain_drag else {
      return Value::Null;
    };
    json!({"shot_id":self.shot_id(drag.key),"gain_db":drag.preview.gain_db,"muted":drag.preview.muted,
      "balance":drag.preview.balance,"field":drag.field(),
      "fade_in_ms":drag.preview.fade_in_ms,"fade_out_ms":drag.preview.fade_out_ms,
      "fade_in_midpoint_pct":drag.preview.fade_in_midpoint_pct,"fade_out_midpoint_pct":drag.preview.fade_out_midpoint_pct,
      "fade":drag.fade_state(),"inspector":matches!(drag.control,Control::Slider(..))})
  }

  fn preview_audio(&self) -> Option<(usize, ClipAudio)> {
    self
      .tape
      .gain_drag
      .map(|d| (d.key, d.preview))
      .or_else(|| self.audio_entry.as_ref()?.preview())
  }

  pub(in crate::review) fn preview_clip_audio(&self) -> Option<(usize, ClipAudio)> {
    let (key, value) = self.preview_audio()?;
    Some((self.tape.map.row(key)?, value))
  }

  pub(in crate::review) fn displayed_audio(&self, key: usize) -> ClipAudio {
    self.preview_audio().filter(|&(k, _)| k == key).map_or_else(
      || self.tape.recipe.audio(self.shot_id(key)),
      |(_, value)| value,
    )
  }

  pub(in crate::review) fn can_edit_clip_gain(&self) -> bool {
    self.can_trim() && !self.comparison.active() && !self.assets.pending()
  }

  fn commit_audio(&mut self, key: usize, settings: ClipAudio, cx: &mut Context<Self>) {
    if !self.can_edit_clip_gain() || !self.visible.contains(&key) {
      return;
    }
    let id = self.shot_id(key);
    if self.tape.recipe.audio(id) == settings {
      return;
    }
    // Route human and agent edits through the same validation and history.
    // The file format omits centered balance, zero fades and linear curves. Explicitly
    // include them when resetting an existing override.
    let request = json!({"op":"shot","action":"patch","shot_id":id,"patch":{
      "audio":{"muted":settings.muted,"gain_db":settings.gain_db,"balance":settings.balance,
        "fade_in_ms":settings.fade_in_ms,"fade_out_ms":settings.fade_out_ms,
        "fade_in_midpoint_pct":settings.fade_in_midpoint_pct,"fade_out_midpoint_pct":settings.fade_out_midpoint_pct}
    }});
    self.apply_audio_request(request, cx);
  }

  fn apply_audio_request(&mut self, request: Value, cx: &mut Context<Self>) {
    match self.agent_effects(None, request, cx) {
      Ok(_) => self.flush_history(cx),
      Err(err) => self.status = Some(err),
    }
    cx.notify();
  }

  fn begin_clip_gain(
    &mut self,
    key: usize,
    span: f32,
    e: &MouseDownEvent,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if !self.can_edit_clip_gain() {
      return;
    }
    self.select_timeline(cx);
    self.focus_player(w, cx);
    let original = self.tape.recipe.audio(self.shot_id(key));
    if e.click_count == 2 {
      self.commit_audio(
        key,
        ClipAudio {
          gain_db: 0.,
          ..original
        },
        cx,
      );
      return;
    }
    self.pause_for_input(cx);
    self.clear_skim(cx);
    self.tape.hover = None;
    self.tape.gain_drag = Some(Drag {
      key,
      control: Control::GainLine(span),
      origin: e.position.y,
      last_position: e.position.y,
      original,
      preview: original,
    });
    cx.notify();
  }

  pub(super) fn adjust_clip_gain(
    &mut self,
    coordinate: Pixels,
    free: bool,
    release: bool,
    cx: &mut Context<Self>,
  ) {
    let Some(mut drag) = self.tape.gain_drag.take() else {
      return;
    };
    // Keep the preview if only the modifier changed before mouse-up.
    if !release || drag.last_position != coordinate {
      drag.update(coordinate, free);
    }
    if !release {
      self.tape.gain_drag = Some(drag);
    } else if self.tape.recipe.audio(self.shot_id(drag.key)) == drag.original {
      self.commit_audio(drag.key, drag.preview, cx);
    }
    cx.notify();
  }

  pub(in crate::review) fn cancel_clip_gain(&mut self, cx: &mut Context<Self>) {
    self.tape.gain_drag = None;
    cx.notify();
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn clip_gain_scale_round_trips_and_drag_clamps_without_accumulating() {
    for tenth in -600..=120 {
      let db = f64::from(tenth) / 10.;
      assert_eq!(gain_at(position(db)), db);
    }
    let original = ClipAudio {
      gain_db: -2.01,
      muted: true,
      balance: -64,
      ..ClipAudio::default()
    };
    let mut drag = Drag {
      key: 12,
      control: Control::GainLine(52.),
      origin: px(90.),
      last_position: px(90.),
      original,
      preview: original,
    };
    drag.update(px(0.), false);
    assert_eq!(drag.preview.gain_db, 12.);
    drag.update(px(200.), false);
    assert_eq!(drag.preview.gain_db, -60.);
    drag.update(px(88.), false);
    assert_eq!(drag.preview.gain_db, 0.);
    drag.update(px(88.), true);
    assert!(drag.preview.gain_db < 0.);
    drag.update(px(90.), false);
    assert_eq!(drag.preview, original);
  }
}
