use super::*;
use crate::review::scene::view::{info, line};
use crate::review::tape::number;
use gpui::KeyDownEvent;

pub(in crate::review) struct Entry {
  sequence: Option<String>,
  id: String,
  at: u64,
  field: Field,
  original: Sample,
  focus: FocusHandle,
  number: number::Number,
}

struct Control {
  label: &'static str,
  id: &'static str,
  step: f32,
  min: f32,
  max: f32,
}

impl Field {
  pub(in crate::review) fn title(self) -> String {
    let label = self.control().label;
    match self {
      RotationX | RotationY | RotationZ => format!("Rotation {label}"),
      CropLeft | CropTop | CropRight | CropBottom => format!("Crop {}", label.to_lowercase()),
      _ => label.to_string(),
    }
  }

  fn control(self) -> Control {
    let (label, id, step) = match self {
      X => ("X", "scene-x", 0.01),
      Y => ("Y", "scene-y", 0.01),
      Z => ("Z", "scene-z", 0.05),
      Width => ("Width", "scene-width", 0.05),
      Height => ("Height", "scene-height", 0.05),
      RotationX => ("X °", "scene-rotation-x", 1.),
      RotationY => ("Y °", "scene-rotation-y", 1.),
      RotationZ => ("Z °", "scene-rotation-z", 1.),
      Zoom => ("Zoom", "scene-zoom", 0.05),
      FocusZ => ("Focus Z", "scene-focus-z", 0.05),
      Aperture => ("Aperture", "scene-aperture", 1.),
      Opacity => ("Opacity", "scene-opacity", 0.05),
      Exposure => ("Exposure", "scene-exposure", 0.1),
      Saturation => ("Saturation", "scene-saturation", 0.05),
      Glow => ("Glow", "scene-glow", 0.05),
      Blur => ("Blur", "scene-blur", 1.),
      CropLeft => ("Left", "scene-crop-left", 0.01),
      CropTop => ("Top", "scene-crop-top", 0.01),
      CropRight => ("Right", "scene-crop-right", 0.01),
      CropBottom => ("Bottom", "scene-crop-bottom", 0.01),
    };
    let (min, max) = match self {
      X | Y | Z | FocusZ => (-1000., 1000.),
      Width | Height => (0.0001, 100.),
      RotationX | RotationY | RotationZ => (-36000., 36000.),
      Zoom => (0.01, 100.),
      Aperture | Blur => (0., 64.),
      Opacity | CropLeft | CropTop | CropRight | CropBottom => (0., 1.),
      Exposure => (-8., 8.),
      Saturation | Glow => (0., 4.),
    };
    Control {
      label,
      id,
      step,
      min,
      max,
    }
  }

  fn step(self, value: f32, up: bool, large: bool) -> f32 {
    let c = self.control();
    let delta = if large { c.step } else { c.step / 10. };
    (value + if up { delta } else { -delta }).clamp(c.min, c.max)
  }
}

impl Sample {
  fn at(stage: &Stage, id: &str, at: u64) -> Option<Self> {
    Some(match id {
      "camera" => Self::Camera(stage.camera_at(at)),
      "primary" => Self::Pose(stage.primary.pose_at(at)),
      _ => {
        let p = stage
          .entries()
          .find(|p| p.id == id && (p.start_ms..=p.end_ms).contains(&at))?;
        Self::Pose(p.surface.pose_at(at - p.start_ms))
      }
    })
  }

  fn value(mut self, field: Field) -> f32 {
    *self
      .slot(field)
      .expect("field belongs to this control group")
  }

  fn accepts(mut self, field: Field, value: f32) -> bool {
    let Some(slot) = self.slot(field) else {
      return false;
    };
    *slot = value;
    self.valid()
  }
}

fn display(value: f32) -> String {
  let mut s = format!("{value:.5}");
  while s.ends_with('0') && s.len() - s.find('.').unwrap() > 3 {
    s.pop();
  }
  s
}

impl Entry {
  fn shown(&self) -> String {
    if self.number.bad_paste {
      "—".into()
    } else if self.number.text.is_empty() {
      self.original.value(self.field).to_string()
    } else {
      self.number.text.clone()
    }
  }
  fn parsed(&self) -> Option<f32> {
    let value = self.shown().parse::<f32>().ok()?;
    self.original.accepts(self.field, value).then_some(value)
  }
}

impl Review {
  pub(in crate::review) fn scene_trial(&self) -> Option<Trial> {
    if let Some(drag) = &self.viewer.slide {
      return drag.trial();
    }
    let e = self.scene_entry.as_ref()?;
    let value = e.parsed()?;
    if value == e.original.value(e.field) || self.tape.layers.pin_preview.is_some() {
      return None;
    }
    Some(Trial {
      generation: self.media_generation,
      id: e.id.clone(),
      time_ms: e.at,
      frame_ms: self.scene_time(),
      values: Fields::from([(e.field, value)]),
    })
  }

  pub(in crate::review) fn scene_input_state(&self) -> Value {
    let Some(e) = self.scene_entry.as_ref() else {
      return Value::Null;
    };
    json!({"id":e.id,"time_ms":e.at,"field":e.field,"text":e.shown(),"valid":e.parsed().is_some(),"preview":self.scene_preview_state()})
  }

  fn current_sample(&self, id: &str, at: u64) -> Option<Sample> {
    let empty = Stage::default();
    Sample::at(self.tape.recipe.scene.as_deref().unwrap_or(&empty), id, at)
  }

  pub(in crate::review) fn check_scene_entry(&mut self, w: &Window) {
    if self.scene_entry.as_ref().is_some_and(|e| {
      !e.focus.is_focused(w)
        || !self.offscreen && !w.is_window_active()
        || self.panel_layout(w.viewport_size().width).inspector == 0
        || self.tape.sequence_id != e.sequence
        || self.scene_target() != Some(e.id.as_str())
        || self.scene_edit_time(&e.id) != e.at
        || self.current_sample(&e.id, e.at) != Some(e.original)
    }) {
      self.scene_entry = None;
    }
  }

  fn adjust_scene_value(&mut self, field: Field, value: f32, cx: &mut Context<Self>) {
    let Some(id) = self.scene_target() else {
      return;
    };
    let time_ms = self.scene_edit_time(id);
    if !self.can_trim()
      || !self
        .current_sample(id, time_ms)
        .is_some_and(|sample| sample.accepts(field, value) && sample.value(field) != value)
    {
      return;
    }
    self.scene_change(
      Change::Adjust {
        id: id.to_string(),
        time_ms,
        values: Fields::from([(field, value)]),
        key: false,
      },
      cx,
    )
  }

  fn scene_entry_key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
    self.check_scene_entry(w);
    let Some(e) = self.scene_entry.as_mut() else {
      return;
    };
    let field = e.field;
    let initial = e.original.value(field);
    let step = |text: &str, up, large| {
      field
        .step(text.parse().unwrap_or(initial), up, large)
        .to_string()
    };
    match e.number.edit(event, e.shown(), step, cx) {
      number::Action::Edit => {}
      number::Action::Cancel => {
        self.scene_entry = None;
        self.focus_player(w, cx);
      }
      number::Action::Commit => {
        if let Some(value) = e.parsed()
          && self.can_trim()
        {
          self.scene_entry = None;
          self.focus_player(w, cx);
          self.adjust_scene_value(field, value, cx);
        }
      }
    }
    cx.notify();
  }

  fn scene_value_row(&self, sample: Sample, field: Field, cx: &Context<Self>) -> Div {
    let c = field.control();
    let value = sample.value(field);
    let entry = self.scene_entry.as_ref().filter(|e| e.field == field);
    let enabled = self.can_trim();
    let text = entry.map_or_else(|| display(value), Entry::shown);
    let name = field.title();
    let range = format!("{} to {}", c.min, c.max);
    let mut input = self
      .clip_number(
        c.id,
        &name,
        range,
        text,
        entry.map(|e| e.parsed().is_some()),
        enabled,
      )
      .w(px(91.));
    if enabled {
      input = input
        .when_some(entry, |b, e| {
          b.track_focus(&e.focus)
            .on_key_down(cx.listener(Self::scene_entry_key))
            .on_mouse_down_out(cx.listener(move |v, _, w, cx| {
              if v.scene_entry.as_ref().is_some_and(|e| e.field == field) {
                v.scene_entry = None;
                v.focus_player(w, cx);
                cx.notify();
              }
            }))
        })
        .on_mouse_down(
          MouseButton::Left,
          cx.listener(move |v, _, w, cx| {
            cx.stop_propagation();
            if !v.can_trim() {
              return;
            }
            v.pause_for_input(cx);
            v.clear_skim(cx);
            let Some(id) = v.scene_target() else { return };
            let at = v.scene_edit_time(id);
            let Some(mut original) = v.current_sample(id, at) else {
              return;
            };
            if original.slot(field).is_none() {
              return;
            }
            let focus = cx.focus_handle();
            focus.focus(w, cx);
            v.scene_entry = Some(Entry {
              sequence: v.tape.sequence_id.clone(),
              id: id.into(),
              at,
              field,
              original,
              focus,
              number: Default::default(),
            });
            v.tape.layers.move_id = None;
            cx.notify();
          }),
        );
    }
    let button = |up: bool| {
      let next = field.step(value, up, true);
      let on = enabled && value != next && sample.accepts(field, next);
      let verb = if up { "Increase" } else { "Decrease" };
      icon_button(
        SharedString::from(format!("{}-{verb}", c.id)),
        if up { Icon::Add } else { Icon::Minus },
        false,
        format!("{verb} {name} by {}", c.step),
      )
      .w(px(22.))
      .h(px(22.))
      .when(!on, |b| b.opacity(0.4).cursor_default())
      .when(on, |b| {
        b.on_click(cx.listener(move |v, _, _, cx| {
          v.pause_for_input(cx);
          v.clear_skim(cx);
          if let Some(id) = v.scene_target()
            && let Some(mut current) = v.current_sample(id, v.scene_edit_time(id))
            && let Some(value) = current.slot(field)
          {
            v.adjust_scene_value(field, field.step(*value, up, true), cx);
          }
        }))
      })
    };
    line()
      .child(info(c.label))
      .child(button(false))
      .child(input)
      .child(button(true))
  }

  pub(in crate::review::scene) fn scene_value_rows(
    &self,
    selected: &str,
    stage: &Stage,
    world: bool,
    cx: &Context<Self>,
  ) -> Vec<Div> {
    let Some(sample) = Sample::at(stage, selected, self.scene_edit_time(selected)) else {
      return vec![];
    };
    let sample = self
      .viewer
      .slide
      .as_ref()
      .map_or(sample, |drag| drag.sample());
    let camera = selected == "camera";
    let fields = if camera { CAMERA } else { POSE };
    let mut rows = Vec::new();
    for &field in fields {
      if !world && !camera && field == Z {
        continue;
      }
      let group = match field {
        X => Some(if camera || world {
          "World position"
        } else {
          "Screen position"
        }),
        Zoom => Some("Lens"),
        RotationX => Some("Rotation"),
        Opacity => Some("Appearance"),
        CropLeft => Some("Crop · source bounds"),
        _ => None,
      };
      if let Some(group) = group {
        rows.push(
          line()
            .h(px(23.))
            .text_color(rgb(MUTED))
            .text_size(px(11.))
            .child(group),
        );
      }
      rows.push(self.scene_value_row(sample, field, cx))
    }
    rows
  }
}
