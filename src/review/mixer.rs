//! Sequence mixer. The panel and peak memory are local to the window. Faders
//! belong to the sequence, using the existing effects and music commands.
mod meters;
mod view;

use super::*;
use crate::{
  effects::TrackMix,
  render::{MeterPreview, MeterWindow, Peaks},
};
use gpui::{MouseDownEvent, MouseMoveEvent, MouseUpEvent};
pub(super) use meters::Panel;
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Channel {
  A1,
  A2,
  Main,
}

impl Channel {
  fn span(self) -> f32 {
    // A2 is the native 0–100% music level. Its highest setting is unity.
    if self == Self::A2 {
      tape::gain_position(0.)
    } else {
      1.
    }
  }

  fn position(self, db: f64) -> f32 {
    (tape::gain_position(db) / self.span()).clamp(0., 1.)
  }

  fn id(self) -> &'static str {
    match self {
      Self::A1 => "mixer-a1",
      Self::A2 => "mixer-a2",
      Self::Main => "mixer-main",
    }
  }

  fn key(self) -> &'static str {
    match self {
      Self::A1 => "a1",
      Self::A2 => "a2",
      Self::Main => "main",
    }
  }

  fn peaks(self, p: Peaks) -> [f32; 2] {
    match self {
      Self::A1 => p.a1,
      Self::A2 => p.a2,
      Self::Main => p.main,
    }
  }
}

#[derive(Clone, Copy, Serialize, PartialEq)]
pub(super) struct MusicFader {
  pub level: u8,
  pub enabled: bool,
  pub solo: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct Faders {
  tracks: TrackMix,
  music: Option<MusicFader>,
  preview: Option<MeterPreview>,
}

impl Faders {
  fn level(self) -> u8 {
    self.music.map_or(0, |m| m.level)
  }

  fn muted(self, ch: Channel) -> bool {
    match ch {
      Channel::A1 => self.tracks.a1.muted,
      Channel::A2 => self.music.is_some_and(|m| !m.enabled),
      Channel::Main => self.tracks.main.muted,
    }
  }

  fn db(self, ch: Channel) -> f64 {
    match ch {
      Channel::A1 => self.tracks.a1.gain_db,
      Channel::A2 => 20. * (f64::from(self.level()) / 100.).log10(),
      Channel::Main => self.tracks.main.gain_db,
    }
  }

  fn set_db(&mut self, ch: Channel, db: f64) {
    match ch {
      Channel::A1 => self.tracks.a1.gain_db = db,
      Channel::A2 => {
        if let Some(music) = &mut self.music {
          music.level = (100. * 10_f64.powf(db / 20.)).round().clamp(0., 100.) as u8;
        }
      }
      Channel::Main => self.tracks.main.gain_db = db,
    }
  }
}

#[derive(Clone, Copy)]
pub(super) struct Drag {
  channel: Channel,
  origin: Pixels,
  travel: f32,
  original: Faders,
  preview: Faders,
}

impl Drag {
  #[cfg(feature = "visual-tests")]
  pub(super) fn control(self) -> &'static str {
    self.channel.id()
  }

  fn update(&mut self, y: Pixels, free: bool) {
    let delta = f32::from(self.origin - y);
    self.preview = self.original;
    if delta.abs() < 1. {
      return;
    }
    let start = self.channel.position(self.original.db(self.channel));
    let db = tape::gain_at((start + delta / self.travel).clamp(0., 1.) * self.channel.span());
    self
      .preview
      .set_db(self.channel, if !free && db.abs() <= 0.7 { 0. } else { db });
  }
}

fn dbfs(value: f32) -> Option<f64> {
  (value > 0.).then(|| (200. * f64::from(value).log10()).round() / 10.)
}

fn values(p: Peaks) -> Value {
  json!({"a1":p.a1.map(dbfs),"a2":p.a2.map(dbfs),"main":p.main.map(dbfs),
    "before_limiter":p.before_limiter.map(dbfs),
    "over":p.before_limiter.map(|value| value > 1.)})
}

impl Review {
  pub(super) fn mixer_visible(&self) -> bool {
    self.studio.mixer.open
      && !self.timeline_collapsed()
      && self.preview.is_some()
      && self.tape.enabled
      && self.tape_duration() > 0
      && !self.active_panels().cinema
      && !self.comparison.active()
      && (!self.assets.open() || self.assets.docked())
  }

  fn meter_time(&self) -> u64 {
    self
      .tape_position()
      .min(self.tape_duration().saturating_sub(1))
  }

  fn faders(&self) -> Faders {
    self.tape.mixer_drag.map_or_else(
      || Faders {
        tracks: self.tape.recipe.mixer,
        music: self.music.fader(),
        preview: self
          .preview_clip_audio()
          .map(|(row, a)| MeterPreview::Clip(row, a))
          .or_else(|| {
            self
              .tape
              .music_drag
              .as_ref()?
              .fade_preview()
              .map(MeterPreview::MusicFades)
          }),
      },
      |drag| drag.preview,
    )
  }

  fn can_mix(&self, ch: Channel) -> bool {
    self.mixer_visible()
      && self.can_edit_clip_gain()
      && (ch != Channel::A2 || self.music.attached())
  }

  pub(super) fn mixer_state(&self) -> Value {
    if self.preview.is_none() {
      return Value::Null;
    }
    let (peak, held, error) = self.readings();
    let state = if !self.mixer_visible() {
      "hidden"
    } else if error.is_some() {
      "failed"
    } else if peak.is_some() {
      "ready"
    } else {
      "loading"
    };
    let settings = self.faders();
    json!({
      "status":state,"error":error,"read_only":self.comparing_versions(),
      "a1":settings.tracks.a1,"a2":settings.music,"main":settings.tracks.main,
      "drag":self.tape.mixer_drag.map(|d|d.channel),
      "tape_ms":peak.map(|_|self.meter_time()),
      "peak_dbfs":peak.map(values),"held_dbfs":peak.map(|_|values(held))
    })
  }

  pub(super) fn mixer_capabilities() -> Value {
    json!({"view":"mixer","reset":"reset_mixer_peaks","meter_ms":MeterWindow::PEAK_MS,
      "channels":["left","right"],"silence":null,"sample_rate":48000,
      "tracks":{"op":"effects","action":"patch","field":"mixer","channels":["a1","main"],
        "gain_db":[crate::effects::AudioGain::MIN_DB,crate::effects::AudioGain::MAX_DB],"muted":true},
      "music":{"op":"music","action":"set","level":[0,100],"enabled":true,"solo":true}})
  }

  fn apply_fader(&mut self, ch: Channel, patch: Value, w: &mut Window, cx: &mut Context<Self>) {
    if !self.can_mix(ch) {
      return;
    }
    self.pause_for_input(cx);
    let result = if ch == Channel::A2 {
      let mut request = patch;
      request["op"] = json!("music");
      request["action"] = json!("set");
      self.agent_music(None, request, w, cx)
    } else {
      let request = json!({"op":"effects","action":"patch","patch":{"mixer":{(ch.key()):patch}}});
      self.agent_effects(None, request, cx)
    };
    match result {
      Ok(_) => self.flush_history(cx),
      Err(error) => self.status = Some(error),
    }
    self.focus_player(w, cx);
    cx.notify();
  }

  fn set_fader(&mut self, ch: Channel, values: Faders, w: &mut Window, cx: &mut Context<Self>) {
    if self.faders() == values {
      return;
    }
    let patch = if ch == Channel::A2 {
      json!({"level":values.level()})
    } else {
      json!({"gain_db":values.db(ch)})
    };
    self.apply_fader(ch, patch, w, cx);
  }

  fn begin_fader(
    &mut self,
    ch: Channel,
    travel: f32,
    e: &MouseDownEvent,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if !self.can_mix(ch) {
      return;
    }
    self.focus_player(w, cx);
    let original = self.faders();
    if e.click_count == 2 {
      let mut reset = original;
      reset.set_db(ch, 0.);
      self.set_fader(ch, reset, w, cx);
      return;
    }
    self.pause_for_input(cx);
    self.clear_skim(cx);
    self.tape.mixer_drag = Some(Drag {
      channel: ch,
      origin: e.position.y,
      travel: travel.max(1.),
      original,
      preview: original,
    });
    cx.notify();
  }

  pub(super) fn finish_fader(&mut self, e: &MouseUpEvent, w: &mut Window, cx: &mut Context<Self>) {
    if e.button == MouseButton::Left
      && let Some(mut drag) = self.tape.mixer_drag.take()
    {
      drag.update(e.position.y, e.modifiers.alt);
      if drag.original == self.faders() {
        self.set_fader(drag.channel, drag.preview, w, cx);
      }
      cx.stop_propagation();
      cx.notify();
    }
  }

  pub(super) fn fader_layer(&self, cx: &Context<Self>) -> Stateful<Div> {
    div()
      .id("fader-drag")
      .absolute()
      .inset_0()
      .occlude()
      .cursor_grabbing()
      .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| {
        if e.pressed_button == Some(MouseButton::Left)
          && let Some(drag) = &mut v.tape.mixer_drag
        {
          drag.update(e.position.y, e.modifiers.alt);
        } else {
          v.tape.mixer_drag = None;
        }
        cx.notify();
        cx.stop_propagation();
      }))
  }
}
