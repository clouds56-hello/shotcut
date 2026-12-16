//! Edits to picture opacity and fade boundaries belong to the placement.
//! Only a release, reset or accepted number publishes a recipe change.
mod inspector;
mod lane;
use super::*;
use crate::{
  effects::ClipVideo,
  fades::{FadeEdge, FadeEnvelope},
};
use gpui::{MouseDownEvent, MouseMoveEvent, MouseUpEvent};
pub(in crate::review) use inspector::Entry;
use serde_json::{Value, json};

const VIDEO: u32 = 0x9acbff;

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum Field {
  OpacityPct,
  FadeInMs,
  FadeOutMs,
}

impl Field {
  fn for_edge(edge: FadeEdge) -> Self {
    match edge {
      FadeEdge::In => Self::FadeInMs,
      FadeEdge::Out => Self::FadeOutMs,
    }
  }

  fn edge(self) -> Option<FadeEdge> {
    match self {
      Self::OpacityPct => None,
      Self::FadeInMs => Some(FadeEdge::In),
      Self::FadeOutMs => Some(FadeEdge::Out),
    }
  }

  fn label(self) -> &'static str {
    match self {
      Self::OpacityPct => "Opacity",
      Self::FadeInMs => "Fade in",
      Self::FadeOutMs => "Fade out",
    }
  }

  fn control(self) -> &'static str {
    match self {
      Self::OpacityPct => "video-opacity",
      Self::FadeInMs => "video-fade-in",
      Self::FadeOutMs => "video-fade-out",
    }
  }

  fn value(self, video: ClipVideo, span: FadeEnvelope) -> u64 {
    self
      .edge()
      .map_or(u64::from(video.opacity_pct), |edge| span.duration(edge))
  }

  fn set(self, original: ClipVideo, span: FadeEnvelope, value: u64) -> ClipVideo {
    if let Some(edge) = self.edge() {
      original.with_fade(span, edge, value)
    } else {
      ClipVideo {
        opacity_pct: value.min(100) as u8,
        ..original
      }
    }
  }

  fn reset(self, video: ClipVideo, span: FadeEnvelope) -> ClipVideo {
    self.set(video, span, if self == Self::OpacityPct { 100 } else { 0 })
  }
}

#[derive(Clone, Copy)]
pub(in crate::review) struct Drag {
  key: usize,
  field: Field,
  span: FadeEnvelope,
  original: ClipVideo,
  preview: ClipVideo,
  origin: Pixels,
  last_x: Pixels,
  units_per_pixel: f64,
  playhead: Option<u64>,
  snapped: bool,
}

impl Drag {
  #[cfg(feature = "visual-tests")]
  pub(in crate::review) fn control(self) -> &'static str {
    self.field.control()
  }

  fn update(&mut self, x: Pixels, free: bool) {
    self.last_x = x;
    let dx = f32::from(x - self.origin);
    let (value, snapped) = match self.field.edge() {
      Some(edge) => fades::slide(
        self.span,
        edge,
        self.playhead,
        self.units_per_pixel,
        dx,
        free,
      ),
      None => (
        (f64::from(dx) * self.units_per_pixel)
          .round()
          .clamp(0., 100.) as u64,
        false,
      ),
    };
    self.snapped = snapped;
    self.preview = self.field.set(self.original, self.span, value);
  }
}

impl Review {
  fn video_key(&self) -> Option<usize> {
    self.preview.as_ref()?;
    let (_, point) = self.monitor_point()?;
    Some(self.tape.shot_key(point.row))
  }

  fn video_span(&self, key: usize, settings: ClipVideo) -> FadeEnvelope {
    let row = self.tape.map.row(key).expect("Visible V1 placement");
    settings.fades(self.tape.timing(), row)
  }

  pub(in crate::review) fn proposed_video(&self) -> Option<(usize, ClipVideo)> {
    self
      .tape
      .video_drag
      .map(|d| (d.key, d.preview))
      .or_else(|| self.video_entry.as_ref()?.preview())
  }

  fn displayed_video(&self, key: usize) -> ClipVideo {
    self
      .proposed_video()
      .filter(|(k, _)| *k == key)
      .map_or_else(|| self.tape.recipe.video(self.shot_id(key)), |(_, p)| p)
  }

  fn video_info(&self, key: usize, video: ClipVideo) -> Value {
    let span = self.video_span(key, video);
    let time = self
      .tape_position()
      .min(self.tape.duration().saturating_sub(1));
    json!({"shot_id":self.shot_id(key),"opacity_pct":video.opacity_pct,
      "fade_in_ms":span.fade_in_ms,"fade_out_ms":span.fade_out_ms,
      "opacity":video.opacity(span,time)})
  }

  pub(in crate::review) fn clip_video_state(&self) -> Value {
    self.video_key().map_or(Value::Null, |key| {
      self.video_info(key, self.tape.recipe.video(self.shot_id(key)))
    })
  }

  pub(in crate::review) fn inspected_video(&self) -> Value {
    let Some(key) = self.video_key() else {
      return Value::Null;
    };
    let mut data = self.video_info(key, self.displayed_video(key));
    data["preview"] = json!(self.proposed_video().is_some_and(|(k, _)| k == key));
    data["read_only"] = json!(!self.can_edit_video() && self.tape.video_drag.is_none());
    data
  }

  pub(in crate::review) fn video_drag_state(&self) -> Value {
    let Some(drag) = self.tape.video_drag else {
      return Value::Null;
    };
    let mut data = self.video_info(drag.key, drag.preview);
    data["field"] = json!(drag.field);
    if let Some(edge) = drag.field.edge() {
      let span = self.video_span(drag.key, drag.preview);
      data["fade"] = json!({"edge":edge,"tape_ms":span.time(edge),
        "duration_ms":span.duration(edge),"snapped_to_playhead":drag.snapped});
    }
    data
  }

  fn can_edit_video(&self) -> bool {
    self.can_trim() && !self.comparison.active() && !self.assets.pending()
  }

  fn commit_video(&mut self, key: usize, video: ClipVideo, cx: &mut Context<Self>) {
    if !self.can_edit_video() || !self.visible.contains(&key) {
      return;
    }
    let id = self.shot_id(key);
    if self.tape.recipe.video(id) == video {
      return;
    }
    let request = json!({"op":"shot","action":"patch","shot_id":id,"patch":{"video":video}});
    match self.agent_effects(None, request, cx) {
      Ok(_) => self.flush_history(cx),
      Err(err) => self.status = Some(err),
    }
    cx.notify();
  }

  fn start_video_drag(
    &mut self,
    key: usize,
    field: Field,
    scale: (Pixels, f64),
    e: &MouseDownEvent,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if !self.can_edit_video() {
      return;
    }
    self.select_timeline(cx);
    self.focus_player(w, cx);
    self.pause_for_input(cx);
    self.clear_skim(cx);
    self.tape.hover = None;
    let original = self.tape.recipe.video(self.shot_id(key));
    let span = self.video_span(key, original);
    if e.click_count == 2 {
      self.commit_video(key, field.reset(original, span), cx);
    } else {
      let mut drag = Drag {
        key,
        field,
        span,
        original,
        preview: original,
        origin: scale.0,
        last_x: e.position.x,
        units_per_pixel: scale.1,
        playhead: self.snapping().then(|| self.tape_position()),
        snapped: false,
      };
      drag.update(e.position.x, e.modifiers.alt);
      self.tape.video_drag = Some(drag);
    }
    cx.notify();
  }

  pub(in crate::review) fn video_drag_layer(&self, cx: &Context<Self>) -> Stateful<Div> {
    div()
      .id("video-drag")
      .absolute()
      .inset_0()
      .occlude()
      .cursor_col_resize()
      .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| {
        if e.pressed_button == Some(MouseButton::Left) {
          if let Some(drag) = &mut v.tape.video_drag {
            drag.update(e.position.x, e.modifiers.alt);
          }
        } else {
          v.tape.video_drag = None;
        }
        cx.notify();
        cx.stop_propagation();
      }))
  }

  pub(in crate::review) fn finish_video_drag(
    &mut self,
    e: &MouseUpEvent,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if e.button != MouseButton::Left {
      return;
    }
    let Some(mut drag) = self.tape.video_drag.take() else {
      return;
    };
    // Releasing Option before the mouse must not change a stationary preview.
    if drag.last_x != e.position.x {
      drag.update(e.position.x, e.modifiers.alt);
    }
    if self.tape.recipe.video(self.shot_id(drag.key)) == drag.original {
      self.commit_video(drag.key, drag.preview, cx);
    }
    cx.notify();
    cx.stop_propagation();
  }
}
