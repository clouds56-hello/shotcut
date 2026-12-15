//! A1 gain belongs to a placement, even when several shots use the same
//! recording. The temporary fader value stays out of the saved recipe.
mod view;
pub(super) use view::db;
mod entry;
mod inspector;
pub(in crate::review) use entry::Entry;

use super::*;
use crate::effects::{AudioGain, ClipAudio};
use gpui::MouseDownEvent;
use serde_json::{Value, json};

#[derive(Clone, Copy)]
pub(in crate::review) struct Drag {
  key: usize,
  field: Option<Field>,
  origin: Pixels,
  span: f32,
  original: ClipAudio,
  preview: ClipAudio,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum Field {
  GainDb,
  Balance,
}

impl Field {
  fn slider(self) -> &'static str {
    match self {
      Self::GainDb => "audio-gain",
      Self::Balance => "audio-balance",
    }
  }

  fn position(self, audio: ClipAudio) -> f32 {
    match self {
      Self::GainDb => position(audio.gain_db),
      Self::Balance => 0.5 + f32::from(audio.balance) / 200.,
    }
  }

  fn set(self, settings: &mut ClipAudio, value: f64) {
    match self {
      Self::GainDb => settings.gain_db = value,
      Self::Balance => settings.balance = value as i16,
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
  pub(in crate::review) fn inspector(self) -> bool {
    self.field.is_some()
  }

  #[cfg(feature = "visual-tests")]
  pub(in crate::review) fn control(self) -> &'static str {
    self.field.map_or("clip-gain-line", Field::slider)
  }

  fn update(&mut self, coordinate: Pixels, free: bool) {
    if let Some(field) = self.field {
      let fraction = (f32::from(coordinate - self.origin) / self.span).clamp(0., 1.);
      if (fraction - field.position(self.original)).abs() * self.span < 0.5 {
        self.preview = self.original;
        return;
      }
      let value = match field {
        Field::GainDb => gain_at(fraction),
        Field::Balance => f64::from((fraction * 200. - 100.).round()),
      };
      let snap = if field == Field::GainDb { 0.5 } else { 3. };
      field.set(
        &mut self.preview,
        if !free && value.abs() <= snap {
          0.
        } else {
          value
        },
      );
      return;
    }
    let delta = f32::from(self.origin - coordinate);
    let db = gain_at(position(self.original.gain_db) + delta / self.span);
    self.preview.gain_db = if delta.abs() < 1. {
      self.original.gain_db
    } else if !free && db.abs() <= 1. {
      0.
    } else {
      db
    };
  }
}

impl Review {
  fn current_audio_key(&self) -> Option<usize> {
    self.preview.as_ref()?;
    let key = *self.visible.get(self.monitor_point()?.1.row)?;
    self.clip_at(key).image_sha256.is_none().then_some(key)
  }

  pub(in crate::review) fn clip_audio_state(&self) -> Value {
    let Some(key) = self.current_audio_key() else {
      return Value::Null;
    };
    let id = self.shot_id(key);
    let audio = self.tape.recipe.audio(id);
    json!({"shot_id":id,"gain_db":audio.gain_db,"muted":audio.muted,"balance":audio.balance})
  }

  pub(in crate::review) fn clip_gain_drag_state(&self) -> Value {
    let Some(drag) = self.tape.gain_drag else {
      return Value::Null;
    };
    json!({"shot_id":self.shot_id(drag.key),"gain_db":drag.preview.gain_db,"muted":drag.preview.muted,
      "balance":drag.preview.balance,"field":drag.field.unwrap_or(Field::GainDb),
      "inspector":drag.inspector()})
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
    // The file format omits centered balance. A patch must explicitly reset it.
    let request = json!({"op":"shot","action":"patch","shot_id":id,"patch":{
      "audio":{"muted":settings.muted,"gain_db":settings.gain_db,"balance":settings.balance}
    }});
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
      field: None,
      origin: e.position.y,
      span,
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
    drag.update(coordinate, free);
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
    };
    let mut drag = Drag {
      key: 12,
      field: None,
      origin: px(90.),
      span: 52.,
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
