//! Every button describes one transaction on the displayed pass. A rail
//! commits on release, so a gesture adds a single undo entry.
use super::*;
use crate::review::color::{ColorFrame, GradeDrag, GradePage};
use review_core::{Edit, Effect, GradeProperty as Prop, Lookup};
use std::{cell::Cell, rc::Rc};

struct Controls<'a> {
  view: &'a Review,
  frame: ColorFrame,
  owner: &'a Id,
  pass: &'a Id,
  authored: &'a Grade,
  at: Time,
  enabled: bool,
}

struct RailHint;

impl Render for RailHint {
  fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
    // GPUI flips a tip to the left when it would cross the window edge.
    // Fit on either side of the midpoint, including the pointer gap.
    icons::tip_frame()
      .w(px(MIN_INSPECTOR_WIDTH / 2. - 2.))
      .px(px(6.))
      .flex()
      .flex_col()
      .child(strong("Drag to preview", MINT, 11.))
      .child(txt("Release to apply", TEXT, 11.))
      .child(txt("Esc to cancel", SOFT, 11.))
  }
}

#[derive(Clone, Copy)]
struct Setting {
  name: &'static str,
  property: Option<Prop>,
  value: f64,
  default: f64,
  step: f64,
}

impl Setting {
  fn new(name: &'static str, property: Prop, value: f64) -> Self {
    let (default, step) = match property {
      Prop::Exposure => (0., 0.10),
      Prop::Pivot => (0.18, 0.01),
      Prop::Amount | Prop::Contrast | Prop::Saturation => (1., 0.05),
      _ => (0., 0.05),
    };
    Self {
      name,
      property: Some(property),
      value,
      default,
      step,
    }
  }

  fn label(self) -> String {
    match self.property {
      Some(Prop::Exposure) => format!("{:+.2}", self.value),
      Some(Prop::Pivot) => format!("{:.2}", self.value),
      Some(Prop::Temperature | Prop::Tint | Prop::Shadows | Prop::Highlights) => {
        format!("{:+.0}", self.value * 100.)
      }
      _ => format!("{:.0}%", self.value * 100.),
    }
  }

  fn range(self) -> std::ops::RangeInclusive<f64> {
    self.property.map_or(0.0..=1.0, Prop::range)
  }

  // Keep normal corrections easy to reach. The steppers still cover
  // the entire validated range, including authored values outside it.
  fn rail(self) -> (f64, f64) {
    match self.property {
      Some(Prop::Exposure) => (-3., 3.),
      Some(Prop::Contrast | Prop::Saturation) => (0., 2.),
      _ => (*self.range().start(), *self.range().end()),
    }
  }
}

fn effect_label(effect: &Effect) -> String {
  match effect {
    Effect::Grade { id, .. } => id.to_string(),
    Effect::Overlay { layer } => format!("overlay {}", layer.id),
    Effect::Blur { .. } => "blur".into(),
    Effect::Contrast { .. } => "contrast".into(),
    Effect::Exposure { .. } => "exposure".into(),
    Effect::Saturation { .. } => "saturation".into(),
  }
}

impl Controls<'_> {
  fn edit(&self, grade: Grade) -> Edit {
    Edit::SetGrade {
      id: self.owner.clone(),
      pass: self.pass.clone(),
      grade: Box::new(grade),
    }
  }

  fn change(&self, setting: Setting, value: f64) -> Edit {
    if let Some(property) = setting.property {
      let keyed = self
        .authored
        .curves
        .iter()
        .any(|curve| curve.property == property);
      Edit::SetGradeValue {
        id: self.owner.clone(),
        pass: self.pass.clone(),
        property,
        value,
        at: keyed.then_some(self.at),
      }
    } else {
      let mut grade = self.authored.clone();
      grade.lut.as_mut().unwrap().amount = value;
      self.edit(grade)
    }
  }

  fn change_button(
    &self,
    key: impl Into<String>,
    control: Stateful<Div>,
    edits: Vec<Edit>,
    cx: &mut Context<Review>,
  ) -> Div {
    let frame = self.frame.clone();
    let enabled = self.enabled && !edits.is_empty();
    let button = control
      .when(!enabled, |b| b.opacity(0.43).cursor_default())
      .when(enabled, |b| {
        b.on_click(cx.listener(move |v, _, _, c| {
          v.edit_color(&frame, edits.clone(), None, c);
        }))
      });
    self
      .view
      .trace_control(key, div().flex_none().child(button))
  }

  fn stack(&self, cx: &mut Context<Review>) -> Div {
    let Ok(entry) = self.view.model.project.get(self.owner) else {
      return div();
    };
    let post = entry.object.post();
    let Some(index) = post
      .iter()
      .position(|e| e.grade().is_some_and(|(id, _)| id == self.pass))
    else {
      return div();
    };
    let mut line = row()
      .h(px(25.))
      .gap_1()
      .flex_none()
      .child(txt(
        format!("Pass {} / {}", index + 1, post.len()),
        SOFT,
        11.,
      ))
      .child(space());
    for (key, glyph, side, next) in [
      ("earlier", Icon::StepBack, "before", index.checked_sub(1)),
      (
        "later",
        Icon::StepForward,
        "after",
        (index + 1 < post.len()).then_some(index + 1),
      ),
    ] {
      let hint = match next {
        Some(i) => format!("Move {} {side} {}", self.pass, effect_label(&post[i])),
        None => format!("No {key} pass"),
      };
      let controls = next
        .map(|to| Edit::MovePost {
          id: self.owner.clone(),
          from: index,
          to,
        })
        .into_iter()
        .collect();
      let button = icon(
        SharedString::from(format!("grade-{key}")),
        glyph,
        hint,
        false,
      )
      .size(px(23.));
      line = line.child(self.change_button(format!("grade-{key}"), button, controls, cx));
    }
    let remove = icon(
      "grade-remove",
      Icon::Trash,
      format!(
        "Remove {} from {}",
        self.pass,
        self.view.model.label(self.owner)
      ),
      false,
    )
    .size(px(23.));
    line.child(self.change_button(
      "grade-remove",
      remove,
      vec![Edit::RemovePost {
        id: self.owner.clone(),
        index,
      }],
      cx,
    ))
  }

  fn tabs(&self, cx: &mut Context<Review>) -> Div {
    let mut tabs = row().w_full().gap(px(2.)).h(px(26.)).flex_none();
    for (key, page) in [
      ("Tone", GradePage::Tone),
      ("Filters", GradePage::Filters),
      ("LUT", GradePage::Table),
    ] {
      let active = page == self.view.grade_page;
      let button = clickable(key, format!("Show {key} controls for {}", self.pass))
        .w_full()
        .h(px(24.))
        .rounded(px(4.))
        .justify_center()
        .bg(rgb(if active { SELECTED } else { RAISED }))
        .when(!active, |b| b.hover(|s| s.bg(rgb(HOVER))))
        .child(strong(key, if active { MINT } else { SOFT }, 11.))
        .on_click(cx.listener(move |v, _, _, c| {
          v.grade_page = page;
          v.detail_scroll().reveal_section("grade-values".into());
          c.notify();
        }));
      tabs = tabs.child(self.view.trace_control(
        format!("grade-{}", key.to_lowercase()),
        div().flex_1().child(button),
      ));
    }
    tabs
  }

  fn key_button(&self, setting: Setting, property: Prop, cx: &mut Context<Review>) -> Div {
    let curve = self
      .authored
      .curves
      .iter()
      .find(|curve| curve.property == property);
    let exact = curve.is_some_and(|c| c.keys.iter().any(|k| k.at == self.at));
    let mut change = Edit::SetGradeValue {
      id: self.owner.clone(),
      pass: self.pass.clone(),
      property,
      value: setting.value,
      at: Some(self.at),
    };
    let edits = if exact {
      let mut grade = self.authored.clone();
      let c = grade
        .curves
        .iter_mut()
        .find(|c| c.property == property)
        .unwrap();
      if c.keys.len() == 1 {
        grade.curves.retain(|c| c.property != property);
        if let Edit::SetGradeValue { at, .. } = &mut change {
          *at = None;
        }
        vec![self.edit(grade), change]
      } else {
        c.keys = c.keys.iter().copied().filter(|k| k.at != self.at).collect();
        vec![self.edit(grade)]
      }
    } else {
      vec![change]
    };
    let key = format!("grade-{}-key", setting.name.to_lowercase());
    let verb = if exact { "Remove" } else { "Add" };
    let glyph = if curve.is_some() && !exact {
      Icon::Curves
    } else {
      Icon::Animation
    };
    let button = icon(
      SharedString::from(key.clone()),
      glyph,
      format!(
        "{verb} {} key at {} · Local time",
        setting.name,
        seconds(self.at)
      ),
      exact,
    )
    .size(px(21.));
    self.change_button(key, button, edits, cx)
  }

  fn setting(&self, mut setting: Setting, cx: &mut Context<Review>) -> Div {
    if let Some(drag) = self
      .view
      .grade_drag()
      .filter(|drag| drag.name == setting.name)
    {
      setting.value = drag.value;
    }
    let name = setting.name;
    let field = name.to_lowercase();
    let id = |key: &str| SharedString::from(format!("grade-{field}-{key}"));
    let step = |up: bool, cx: &mut Context<Review>| {
      let (key, verb, icon_name, amount) = if up {
        ("plus", "Increase", Icon::Plus, setting.step)
      } else {
        ("minus", "Decrease", Icon::Minus, -setting.step)
      };
      let range = setting.range();
      let value =
        (((setting.value + amount) * 1e6).round() / 1e6).clamp(*range.start(), *range.end());
      let edits = (value != setting.value)
        .then(|| self.change(setting, value))
        .into_iter()
        .collect();
      let button = icon(id(key), icon_name, format!("{verb} {name}"), false).size(px(20.));
      self.change_button(id(key).to_string(), button, edits, cx)
    };
    let reset = clickable(
      id("reset"),
      format!(
        "Reset {name} to {}",
        Setting {
          value: setting.default,
          ..setting
        }
        .label()
      ),
    )
    .h(px(22.))
    .w(px(44.))
    .justify_center()
    .rounded(px(3.))
    .hover(|s| s.bg(rgb(HOVER)))
    .child(mono(setting.label(), TEXT, 11.));
    let reset_edits = (setting.value != setting.default)
      .then(|| self.change(setting, setting.default))
      .into_iter()
      .collect();
    let mut line = row()
      .h(px(23.))
      .flex_none()
      .child(txt(name, SOFT, 11.).flex_1())
      .child(step(false, cx))
      .child(self.change_button(id("reset").to_string(), reset, reset_edits, cx))
      .child(step(true, cx));
    if let Some(property) = setting.property {
      line = line.child(self.key_button(setting, property, cx));
    }
    column()
      .w_full()
      .flex_none()
      .child(line)
      .child(self.rail(setting, cx))
  }

  fn rail(&self, setting: Setting, cx: &mut Context<Review>) -> Div {
    let frame = self.frame.clone();
    let key = format!("grade-{}-rail", setting.name.to_lowercase());
    let (min, max) = setting.rail();
    let position = |v: f64| gpui::relative(((v - min) / (max - min)).clamp(0., 1.) as f32);
    let bounds = Rc::new(Cell::new(None::<(f32, f32)>));
    let measure = bounds.clone();
    let track = div()
      .relative()
      .w_full()
      .h(px(3.))
      .rounded(px(2.))
      .bg(rgb(EDGE))
      .child(
        div()
          .absolute()
          .h_full()
          .w(position(setting.value))
          .bg(rgb(SELECTED)),
      )
      .child(
        div()
          .absolute()
          .h(px(7.))
          .w(px(2.))
          .top(px(-2.))
          .left(position(setting.default))
          .bg(rgb(DIM)),
      )
      .child(
        div()
          .absolute()
          .size(px(7.))
          .rounded_full()
          .bg(rgb(MINT))
          .left(position(setting.value))
          .ml(px(-3.))
          .top(px(-2.)),
      );
    let edit = self.change(setting, setting.value);
    let rail = div()
      .id(SharedString::from(key.clone()))
      .role(gpui::Role::Slider)
      .aria_label(format!("{} {}", setting.name, setting.label()))
      .aria_description("Drag to preview. Release to apply. Press Esc to cancel.")
      .cursor(gpui::CursorStyle::ResizeLeftRight)
      .flex()
      .items_center()
      .w_full()
      .h(px(12.))
      .px(px(4.))
      .child(track)
      .when(!self.enabled, |b| b.opacity(0.55).cursor_default())
      .when(self.enabled, |b| {
        b.tooltip(|_, cx| cx.new(|_| RailHint).into())
          .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |v, event: &gpui::MouseDownEvent, window, c| {
              let Some(bounds) = bounds.get() else { return };
              let drag = GradeDrag::new(
                frame.clone(),
                edit.clone(),
                setting.name,
                setting.value,
                (min, max),
                bounds,
              );
              if let Some(focus) = v.focus.as_ref() {
                window.focus(focus, c);
              }
              v.start_grade_drag(drag, f32::from(event.position.x), c);
            }),
          )
      });
    let rail = div()
      .w_full()
      .flex_none()
      .child(rail)
      .on_children_prepainted(move |rows, _, _| {
        if let Some(frame) = rows.first() {
          measure.set(Some((
            f32::from(frame.left()) + 4.,
            (f32::from(frame.size.width) - 8.).max(1.),
          )));
        }
      });
    self
      .view
      .trace_control(key, div().w_full().flex_none().child(rail))
  }

  fn table(&self, cx: &mut Context<Review>) -> Div {
    let mut body = column().flex_none().gap_1();
    if let Some(table) = &self.authored.lut {
      body = body.child(self.setting(
        Setting {
          name: "Strength",
          property: None,
          value: table.amount,
          default: 1.,
          step: 0.05,
        },
        cx,
      ));
      let mut row = row().gap_1().flex_none();
      for (key, space) in [("sRGB", TableSpace::Srgb), ("Linear", TableSpace::Linear)] {
        let active = table.space == space;
        let mut grade = self.authored.clone();
        grade.lut.as_mut().unwrap().space = space;
        let button = clickable(key, format!("Apply LUT in {key}"))
          .rounded(px(4.))
          .h(px(24.))
          .px_2()
          .bg(rgb(if active { SELECTED } else { RAISED }))
          .child(strong(key, if active { MINT } else { TEXT }, 11.));
        row = row.child(self.change_button(
          format!("lut-{key}"),
          button,
          if active {
            vec![]
          } else {
            vec![self.edit(grade)]
          },
          cx,
        ));
      }
      let mut grade = self.authored.clone();
      grade.lut = None;
      body = body.child(
        row.child(space()).child(
          self.change_button(
            "lut-clear",
            icon(
              "lut-clear",
              Icon::Unlink,
              "Remove this LUT from the grade",
              false,
            )
            .size(px(23.)),
            vec![self.edit(grade)],
            cx,
          ),
        ),
      );
    }
    let mut tables = self.view.grade_tables().peekable();
    if tables.peek().is_none() {
      return body.child(detail(
        "Import a .cube file from Media files to use it here.",
      ));
    }
    body = body.child(strong("Imported LUTs", SOFT, 11.));
    for (id, name) in tables {
      let mut grade = self.authored.clone();
      let selected = grade.lut.as_ref().is_some_and(|l| l.source == *id);
      let lut = grade.lut.get_or_insert_with(|| Lookup {
        source: id.clone(),
        space: TableSpace::Srgb,
        amount: 1.,
      });
      lut.source = id.clone();
      let key = format!("lut-{id}");
      let button = clickable(
        SharedString::from(key.clone()),
        format!("Apply {name} · {id}"),
      )
      .h(px(24.))
      .gap_1()
      .child(if selected { Icon::Check } else { Icon::Color }.draw(MINT, 14.))
      .child(txt(name.to_owned(), TEXT, 11.));
      let edits = if selected {
        vec![]
      } else {
        vec![self.edit(grade)]
      };
      body = body.child(self.change_button(key, button, edits, cx));
    }
    body
  }
}

impl Review {
  pub(super) fn grade_controls(
    &self,
    owner: &Id,
    pass: &Id,
    authored: &Grade,
    grade: &Grade,
    at: Time,
    cx: &mut Context<Self>,
  ) -> Div {
    let controls = Controls {
      view: self,
      frame: self.color_frame(),
      owner,
      pass,
      authored,
      at,
      enabled: self.color_wait().is_none(),
    };
    let mut body = column()
      .gap(px(3.))
      .w_full()
      .flex_none()
      .child(controls.tabs(cx))
      .child(controls.setting(Setting::new("Mix", Prop::Amount, grade.amount), cx));
    let with_stack = |values, cx: &mut Context<Self>| {
      column()
        .w_full()
        .flex_none()
        .child(controls.stack(cx))
        .child(self.detail_scroll().section("grade-values".into(), values))
    };
    let settings: &[_] = match self.grade_page {
      GradePage::Tone => &[
        ("Exposure", Prop::Exposure, grade.exposure),
        ("Contrast", Prop::Contrast, grade.contrast),
        ("Saturation", Prop::Saturation, grade.saturation),
        ("Temperature", Prop::Temperature, grade.temperature),
        ("Tint", Prop::Tint, grade.tint),
        ("Shadows", Prop::Shadows, grade.shadows),
        ("Highlights", Prop::Highlights, grade.highlights),
        ("Pivot", Prop::Pivot, grade.pivot),
      ],
      GradePage::Filters => &[
        ("Sharpen", Prop::Sharpen, grade.sharpen),
        ("Glow", Prop::Glow, grade.glow),
        ("Vignette", Prop::Vignette, grade.vignette),
        ("Grain", Prop::Grain, grade.grain),
      ],
      GradePage::Table => return with_stack(body.child(controls.table(cx)), cx),
    };
    for &(name, prop, value) in settings {
      body = body.child(controls.setting(Setting::new(name, prop, value), cx));
    }
    if self.grade_page == GradePage::Tone {
      let mut next = authored.clone();
      let label = if grade.space == GradeSpace::Linear {
        next.space = GradeSpace::Display;
        "Linear"
      } else {
        next.space = GradeSpace::Linear;
        "Display"
      };
      let button = clickable("grade-space", "Switch the working space for this grade")
        .gap_1()
        .rounded(px(4.))
        .px_2()
        .h(px(25.))
        .bg(rgb(RAISED))
        .child(txt("Working space", SOFT, 11.))
        .child(strong(label, MINT, 11.))
        .child(Icon::Refresh.draw(SOFT, 13.));
      body =
        body.child(controls.change_button("grade-space", button, vec![controls.edit(next)], cx));
    }
    with_stack(body, cx)
  }
}
