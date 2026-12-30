//! One pointer gesture proposes a value on the parked picture. A release
//! goes through the same token-checked write as the adjacent step buttons.
use super::*;
use crate::ui::Drag;

pub(crate) struct GradeDrag {
  frame: ColorFrame,
  edit: Edit,
  pub name: &'static str,
  pub value: f64,
  initial: f64,
  sent: f64,
  rail: (f64, f64),
  bounds: (f32, f32),
}

impl GradeDrag {
  pub fn new(
    frame: ColorFrame,
    edit: Edit,
    name: &'static str,
    initial: f64,
    rail: (f64, f64),
    bounds: (f32, f32),
  ) -> Self {
    Self {
      frame,
      edit,
      name,
      value: initial,
      initial,
      sent: initial,
      rail,
      bounds,
    }
  }

  pub fn move_to(&mut self, x: f32) -> bool {
    let (left, width) = self.bounds;
    let ratio = f64::from(((x - left) / width).clamp(0., 1.));
    let (min, max) = self.rail;
    let value = ((min + (max - min) * ratio) * 100.).round() / 100.;
    if value == self.value {
      return false;
    }
    match &mut self.edit {
      Edit::SetGradeValue { value: n, .. } => *n = value,
      Edit::SetGrade { grade, .. } => grade.lut.as_mut().unwrap().amount = value,
      _ => unreachable!("a rail edits a grade value or its table mix"),
    }
    self.value = value;
    true
  }

  pub fn pending(&self) -> bool {
    self.sent != self.value
  }
}

impl Review {
  pub(crate) fn grade_drag(&self) -> Option<&GradeDrag> {
    match &self.drag {
      Some(Drag::Grade(drag)) => Some(drag),
      _ => None,
    }
  }

  pub(crate) fn start_grade_drag(&mut self, mut drag: GradeDrag, x: f32, cx: &mut Context<Self>) {
    if self.drag.is_some() || self.color_wait().is_some() || self.color_frame() != drag.frame {
      return;
    }
    drag.move_to(x);
    self.drag = Some(Drag::Grade(Box::new(drag)));
    cx.notify();
  }

  fn restore_color(&mut self) {
    if self.preview.color_draft {
      self
        .preview
        .request(&self.model, FrameChange::Refresh, self.transport.playing());
    }
  }

  pub(crate) fn cancel_grade_drag(&mut self) -> bool {
    if self.grade_drag().is_none() {
      return false;
    }
    self.drag = None;
    self.restore_color();
    true
  }

  /// Do not cancel a pair at every pointer event. Once it arrives, paint
  /// the newest requested value and skip any intermediate positions.
  pub(crate) fn poll_grade_drag(&mut self, window: &Window) -> bool {
    let Some(drag) = self.grade_drag() else {
      if self.preview.color_draft && !self.versions.busy() {
        self.restore_color();
        return true;
      }
      return false;
    };
    if !self.coloring()
      || !self.offscreen && !window.is_window_active()
      || self.color_wait().is_some()
      || drag.frame != self.color_frame()
    {
      return self.cancel_grade_drag();
    }
    if !drag.pending() || !self.preview.time_ready(&self.model) {
      return false;
    }
    let Some(Drag::Grade(drag)) = &mut self.drag else {
      unreachable!()
    };
    drag.sent = drag.value;
    if drag.value == drag.initial {
      self.restore_color();
    } else if let Err(e) = self.preview.preview_color(&self.model, &drag.edit) {
      self.versions.error = Some(e.to_string());
      self.cancel_grade_drag();
    }
    true
  }

  pub(crate) fn commit_grade_drag(&mut self, cx: &mut Context<Self>) {
    let Some(drag) = self.grade_drag() else {
      return;
    };
    if drag.value != drag.initial {
      let (frame, edit) = (drag.frame.clone(), drag.edit.clone());
      self.edit_color(&frame, vec![edit], None, cx);
    }
    self.drag = None;
    // Keep the last complete pair during a successful asynchronous write.
    // A rejected or unchanged value must immediately show the saved graph.
    if !self.versions.busy() {
      self.restore_color();
    }
    cx.notify();
  }
}
