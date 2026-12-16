use super::*;
use gpui::KeyDownEvent;

pub(in crate::review) struct Entry {
  key: usize,
  field: Field,
  original: ClipVideo,
  span: FadeEnvelope,
  focus: FocusHandle,
  number: number::Number,
}

impl Field {
  fn limit(self, span: FadeEnvelope) -> u64 {
    self.edge().map_or(100, |edge| span.max_duration(edge))
  }

  fn input_id(self) -> &'static str {
    match self {
      Self::OpacityPct => "video-opacity-value",
      Self::FadeInMs => "video-fade-in-value",
      Self::FadeOutMs => "video-fade-out-value",
    }
  }
}

impl Entry {
  fn initial(&self) -> u64 {
    self.field.value(self.original, self.span)
  }

  fn shown(&self) -> String {
    if self.number.bad_paste {
      return "—".into();
    }
    if self.number.text.is_empty() {
      self.initial().to_string()
    } else {
      self.number.text.clone()
    }
  }

  pub(in crate::review::tape::video) fn preview(&self) -> Option<(usize, ClipVideo)> {
    let value = self.shown().parse::<u64>().ok()?;
    (value <= self.field.limit(self.span))
      .then(|| (self.key, self.field.set(self.original, self.span, value)))
  }
}

impl Review {
  pub(in crate::review) fn video_input_state(&self) -> Value {
    let Some(entry) = self.video_entry.as_ref() else {
      return Value::Null;
    };
    json!({"shot_id":self.shot_id(entry.key),"field":entry.field,
      "text":entry.shown(),"valid":entry.preview().is_some()})
  }

  pub(in crate::review) fn check_video_entry(&mut self, w: &Window) {
    if self.video_entry.as_ref().is_some_and(|e| {
      !e.focus.is_focused(w)
        || !self.offscreen && !w.is_window_active()
        || self.studio.section != studio::Section::Video
        || self.panel_layout(w.viewport_size().width).inspector == 0
        || self.video_key() != Some(e.key)
        || self.tape.recipe.video(self.shot_id(e.key)) != e.original
    }) {
      self.video_entry = None;
    }
  }

  fn video_entry_key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
    let Some(entry) = self.video_entry.as_mut() else {
      return;
    };
    let initial = entry.initial();
    let limit = entry.field.limit(entry.span);
    let step = |text: &str, up: bool, large: bool| {
      let n = text.parse::<u64>().unwrap_or(initial);
      let d = if large { 10 } else { 1 };
      (if up {
        n.saturating_add(d)
      } else {
        n.saturating_sub(d)
      })
      .min(limit)
      .to_string()
    };
    match entry.number.edit(event, entry.shown(), step, cx) {
      number::Action::Edit => {}
      number::Action::Cancel => {
        self.video_entry = None;
        self.focus_player(w, cx);
      }
      number::Action::Commit => {
        if let Some((key, video)) = entry.preview() {
          let original = entry.original;
          self.video_entry = None;
          self.focus_player(w, cx);
          if self.video_key() == Some(key) && self.tape.recipe.video(self.shot_id(key)) == original
          {
            self.commit_video(key, video, cx);
          }
        }
      }
    }
    cx.notify();
  }

  pub(super) fn video_number(
    &self,
    key: usize,
    field: Field,
    video: ClipVideo,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let entry = self
      .video_entry
      .as_ref()
      .filter(|e| e.key == key && e.field == field);
    let span = self.video_span(key, video);
    let text = entry.map_or_else(|| field.value(video, span).to_string(), Entry::shown);
    let enabled = self.can_edit_video();
    let range = format!("0 to {} {}", field.limit(span), field.unit());
    let input = self.clip_number(
      field.input_id(),
      field.label(),
      range,
      text,
      entry.map(|e| e.preview().is_some()),
      enabled || self.tape.video_drag.is_some(),
    );
    if !enabled {
      return input;
    }
    input
      .when_some(entry, |b, entry| {
        b.track_focus(&entry.focus)
          .on_key_down(cx.listener(Self::video_entry_key))
          .on_mouse_down_out(cx.listener(move |v, _, w, cx| {
            if v.video_entry.as_ref().is_some_and(|e| e.field == field) {
              v.video_entry = None;
              v.focus_player(w, cx);
              cx.notify();
            }
          }))
      })
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, _, w, cx| {
          cx.stop_propagation();
          if !v.can_edit_video() || v.video_key() != Some(key) {
            return;
          }
          v.pause_for_input(cx);
          v.clear_skim(cx);
          let focus = cx.focus_handle();
          focus.focus(w, cx);
          let original = v.tape.recipe.video(v.shot_id(key));
          v.video_entry = Some(Entry {
            key,
            field,
            original,
            span: v.video_span(key, original),
            focus,
            number: Default::default(),
          });
          cx.notify();
        }),
      )
  }
}
