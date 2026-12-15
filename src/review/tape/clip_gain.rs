//! A1 gain belongs to a placement, even when several shots use the same
//! recording. The temporary fader value stays out of the saved recipe.
mod view;

use super::*;
use crate::effects::AudioGain;
use gpui::MouseDownEvent;
use serde_json::{Value, json};

#[derive(Clone, Copy)]
pub(in crate::review) struct Drag {
  key: usize,
  origin_y: Pixels,
  span: f32,
  original: AudioGain,
  preview: AudioGain,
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
  fn update(&mut self, y: Pixels, free: bool) {
    let delta = f32::from(self.origin_y - y);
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
    let key = *self.visible.get(self.active_shot()?)?;
    self.clip_at(key).image_sha256.is_none().then_some(key)
  }

  pub(in crate::review) fn clip_audio_state(&self) -> Value {
    let Some(key) = self.current_audio_key() else {
      return Value::Null;
    };
    let id = self.shot_id(key);
    let audio = self.tape.recipe.audio(id);
    json!({"shot_id":id,"gain_db":audio.gain_db,"muted":audio.muted})
  }

  pub(in crate::review) fn clip_gain_drag_state(&self) -> Value {
    let Some(drag) = self.tape.gain_drag else {
      return Value::Null;
    };
    json!({"shot_id":self.shot_id(drag.key),"gain_db":drag.preview.gain_db,"muted":drag.preview.muted})
  }

  pub(in crate::review) fn displayed_audio(&self, key: usize) -> AudioGain {
    self
      .tape
      .gain_drag
      .filter(|d| d.key == key)
      .map_or_else(|| self.tape.recipe.audio(self.shot_id(key)), |d| d.preview)
  }

  pub(in crate::review) fn can_edit_clip_gain(&self) -> bool {
    self.can_trim() && !self.comparison.active() && !self.assets.pending()
  }

  fn commit_audio(&mut self, key: usize, settings: AudioGain, cx: &mut Context<Self>) {
    if !self.can_edit_clip_gain() || !self.visible.contains(&key) {
      return;
    }
    let id = self.shot_id(key);
    if self.tape.recipe.audio(id) == settings {
      return;
    }
    // Route human and agent edits through the same validation and history.
    let request = json!({"op":"shot","action":"patch","shot_id":id,"patch":{"audio":settings}});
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
        AudioGain {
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
      origin_y: e.position.y,
      span,
      original,
      preview: original,
    });
    cx.notify();
  }

  pub(super) fn adjust_clip_gain(
    &mut self,
    y: Pixels,
    free: bool,
    release: bool,
    cx: &mut Context<Self>,
  ) {
    let Some(mut drag) = self.tape.gain_drag.take() else {
      return;
    };
    drag.update(y, free);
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
    let original = AudioGain {
      gain_db: -2.01,
      muted: true,
    };
    let mut drag = Drag {
      key: 12,
      origin_y: px(90.),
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
