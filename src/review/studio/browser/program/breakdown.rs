//! Follow one shot in the same window. The time bars show when each
//! input is enabled, independent of the sample used for its thumbnail.
use super::*;
use crate::project::guide::{Attachment, Role};

// V1 has a single inspector, but it can have two rows during a transition.
// Keep the choice local to this shot, instant and revision.
pub(super) struct Primary {
  outline: std::rc::Weak<Outline>,
  row: usize,
  slot: usize,
  at: u64,
}

#[derive(Clone, Copy)]
enum Visit {
  Input,
  Picture,
  Check,
  Cue(u64),
  Animation,
}

impl Kind {
  fn color(self) -> u32 {
    match self {
      Self::Video => 0x8abaed,
      Self::Animation => 0xc4a2f8,
      Self::Light | Self::Text | Self::Solid => GOLD,
      Self::Missing => PLAYHEAD,
      _ => ACCENT,
    }
  }
}

impl Input {
  fn title<'a>(&'a self, shot: &Shot) -> &'a str {
    let mut label = self.label.as_str();
    for context in [&shot.chapter, &shot.title] {
      if !context.is_empty()
        && let Some(rest) = label.strip_prefix(context)
        && let Some(rest) = rest.trim_start().strip_prefix('·')
        && !rest.trim().is_empty()
      {
        label = rest.trim_start();
      }
    }
    label
  }

  pub(super) fn can_check(&self, row: usize) -> bool {
    // The isolated V1 picture is the blend before layers. Never offer
    // that as a view of only the non-dominant side of a transition.
    if let Some(primary) = self.primary_row {
      return primary == row;
    }
    match self.kind {
      Kind::Video | Kind::Sequence => true,
      Kind::Animation | Kind::Frames => self.frames.is_some_and(|n| n > 1),
      _ => false,
    }
  }

  fn summary(&self) -> String {
    let kind = self.kind.label();
    let detail = if let Some(count) = self.parts {
      format!("{kind}  ·  {count} parts")
    } else if let Some(file) = &self.source_file {
      format!("{kind}  ·  {file}")
    } else if let Some(n) = self.frames.filter(|&n| n > 1) {
      format!("{n} frames")
    } else {
      kind.to_owned()
    };
    if let Some(model) = self.files.iter().find(|f| f.role == Role::Model)
      && let Some(name) = model.path.file_name()
    {
      format!("{} · {detail}", name.to_string_lossy())
    } else if self.world {
      format!("3D  ·  {detail}")
    } else {
      detail
    }
  }

  fn timing(&self, shot: &Shot, at: u64) -> Div {
    let unit = |t: u64| gpui::relative((t as f32) / (shot.end_ms - shot.start_ms).max(1) as f32);
    let x = |t: u64| unit(t.clamp(shot.start_ms, shot.end_ms) - shot.start_ms);
    div()
      .h(px(3.))
      .w_full()
      .relative()
      .overflow_hidden()
      .bg(rgb(BASE))
      .children(self.visible.iter().map(|r| {
        div()
          .absolute()
          .h_full()
          .left(x(r.start))
          .w(unit(r.end - r.start))
          .min_w(px(1.))
          .bg(rgb(self.kind.color()))
      }))
      .child(
        div()
          .absolute()
          .h_full()
          .left(x(at))
          .w(px(2.))
          .bg(rgb(TEXT)),
      )
  }
}

impl Review {
  fn selected_input(&self, outline: &Rc<Outline>, shot: &Shot) -> Option<usize> {
    let target = self.scene_target();
    if let Some(id) = target
      && id != "primary"
    {
      return shot
        .inputs
        .iter()
        .position(|i| i.placement_id.as_deref() == Some(id));
    }
    if let Some(pick) = &self.studio.board.primary
      && pick.row == shot.number - 1
      && pick.at == self.scene_time()
      && pick.outline.ptr_eq(&Rc::downgrade(outline))
    {
      return Some(pick.slot);
    }
    (target == Some("primary")).then_some(0)
  }

  fn visit_input(
    &mut self,
    row: usize,
    slot: usize,
    visit: Visit,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_sequence_seek()?;
    let summary = self.program_outline();
    let shot = summary.shots.get(row).ok_or("Shot unavailable.")?;
    let input = shot.inputs.get(slot).ok_or("Input unavailable.")?;
    if matches!(visit, Visit::Check | Visit::Cue(_)) {
      if !input.can_check(row) {
        return Err("Choose a moving input in this shot.".into());
      }
      if self.checking_input(input.placement_id.as_deref()) {
        self.close_input_comparison(cx);
        return Ok(());
      }
    }
    let at = match visit {
      Visit::Picture => input.poster_ms(),
      Visit::Cue(at) => at,
      Visit::Check if (input.start_ms..input.end_ms).contains(&self.scene_time()) => {
        self.scene_time()
      }
      _ => input.sample(self.scene_time()),
    };
    // Re-selecting the same placement would clear the Program pick before
    // motion can use it. Leave the underlying picture and inspector intact.
    if matches!(visit, Visit::Animation)
      && at == self.scene_time()
      && let Some(id) = &input.placement_id
      && self.picked_input_point(id).is_some()
    {
      return self.inspect_animation(id, w, cx);
    }
    self.studio.board.primary = input.primary_row.map(|_| Primary {
      outline: Rc::downgrade(&summary),
      row,
      slot,
      at,
    });
    if matches!(visit, Visit::Check | Visit::Cue(_)) {
      return self.check_shot_input(input.placement_id.as_deref(), at, cx);
    }
    self.clear_skim(cx);
    self.select_timeline(cx);
    self.prepare_monitor_view(View::Program);
    self.seek_tape(at, 0., cx);
    if let Some(id) = &input.placement_id {
      self.select_layer(id.clone(), w, cx);
      if matches!(visit, Visit::Animation) {
        self.inspect_animation(id, w, cx)?;
      }
    } else if self.tape.recipe.scene.is_some() {
      self.select_layer("primary".into(), w, cx);
    } else {
      self.set_panels(None, Some(true));
      self.inspect_shot_section(Section::Overview, cx);
    }
    Ok(())
  }

  fn input_jump(
    &self,
    row: usize,
    slot: usize,
    action: Visit,
    element: Stateful<Div>,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let token = self.tape.picture_token().clone();
    let el = element.on_click(cx.listener(move |v, event: &gpui::ClickEvent, w, cx| {
      if !v.showing_storyboard()
        || !Arc::ptr_eq(&token, v.tape.picture_token())
        || v.current_row() != Some(row)
      {
        return;
      }
      let visit = match action {
        Visit::Check => v
          .tape
          .checks()
          .input(row, slot)
          .and_then(|s| s.cues.first().map(|c| Visit::Cue(c.start_ms)))
          .unwrap_or(Visit::Check),
        Visit::Input if event.modifiers().alt => Visit::Picture,
        Visit::Input
          if event.modifiers().shift
            && v
              .program_outline()
              .shots
              .get(row)
              .and_then(|s| s.inputs.get(slot))
              .is_some_and(|i| i.can_check(row)) =>
        {
          Visit::Check
        }
        _ => action,
      };
      match v.visit_input(row, slot, visit, w, cx) {
        Ok(()) if !matches!(visit, Visit::Animation) => v.focus_player(w, cx),
        Ok(()) => {}
        Err(error) => v.studio.error = Some(error),
      }
      cx.notify()
    }));
    #[cfg(feature = "visual-tests")]
    let el = el.child(self.measure_monitor(&format!(
      "shots-{}-{slot}",
      match action {
        Visit::Animation => "mesh",
        Visit::Check => "check",
        _ => "jump",
      }
    )));
    el
  }

  fn input_link(
    &self,
    slot: usize,
    index: usize,
    link: &Attachment,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let (icon, role) = match link.role {
      Role::Model => (Icon::Folder, "Model"),
      Role::Artwork => (Icon::Folder, "Artwork"),
      Role::Notes => (Icon::Notes, "Notes"),
      Role::Alternate => (Icon::History, "Alternate"),
    };
    let title = format!(
      "Show in Finder  ·  {role}  ·  {}\n{}",
      link.label,
      link.path.display()
    );
    let link = link.clone();
    let token = self.tape.picture_token().clone();
    let button = icon_button(("shots-file", index), icon, false, title)
      .size(px(23.))
      .on_click(cx.listener(move |v, _, _, cx| {
        if let Some(project) = &v.project
          && v.showing_storyboard()
          && Arc::ptr_eq(&token, v.tape.picture_token())
        {
          match link.resolve(&project.path) {
            Ok(path) if !v.offscreen => cx.reveal_path(&path),
            Ok(_) => {}
            Err(e) => {
              v.studio.error = Some(e);
              cx.notify()
            }
          }
        }
      }));
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor(&format!("shots-link-{slot}-{index}")));
    let _ = slot;
    button
  }

  fn input_row(
    &self,
    shot: &Shot,
    slot: usize,
    input: &Input,
    selected: bool,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let at = self.scene_time();
    let active = input.visible.iter().any(|r| r.contains(&at));
    let outline = self.program_outline();
    let number = shot.number;
    let picture = InputPicture::new(
      input.poster_ms(),
      match input.primary_row {
        Some(row) => PictureSource::Primary(row),
        None => {
          PictureSource::Placement(input.number, input.placement_id.clone().unwrap_or_default())
        }
      },
      cx,
      move |v| {
        v.showing_storyboard()
          && v.current_row() == Some(number - 1)
          && Rc::ptr_eq(&outline, &v.program_outline())
      },
    );
    let number = format!("V{}", input.number);
    let title = if !input.active() {
      format!("Off  ·  {}", input.label)
    } else {
      input.label.clone()
    };
    let name = input.title(shot);
    let mut short = if let Some(row) = input.primary_row
      && shot.inputs.get(1).is_some_and(|i| i.primary_row.is_some())
    {
      format!("#{:03}  ·  {name}", row + 1)
    } else {
      name.to_owned()
    };
    if !input.active() {
      short.insert_str(0, "Off  ·  ");
    }
    let info = input.summary();
    let row = shot.number - 1;
    let check = input.can_check(row);
    let mut tip = format!(
      "{number}  ·  {}  ·  {}\n{title}\n{info}\n{} – {}\nInspect at {}\n⌥-click for the picture at {}",
      input.group,
      input
        .placement_id
        .as_deref()
        .or(input.shot_id.as_deref())
        .unwrap_or_default(),
      format_time(input.start_ms),
      format_time(input.end_ms),
      format_time(input.sample(at)),
      format_time(input.poster_ms())
    );
    if check {
      tip.push_str("\n⇧-click to check frame changes");
    }
    let mut actions = Vec::new();
    if check {
      let active = self.checking_input(input.placement_id.as_deref());
      let what = if input.primary_row.is_some() {
        "V1 before layers"
      } else {
        title.as_str()
      };
      let button = self.check_input_button(row, slot, active, what);
      actions.push(self.input_jump(row, slot, Visit::Check, button, cx));
    }
    if input.kind == Kind::Animation
      && let Some(id) = input.placement_id.as_deref()
    {
      let inspect = self
        .animation_inspection_button("inspect", id)
        .size(px(23.));
      actions.push(self.input_jump(row, slot, Visit::Animation, inspect, cx));
    }
    actions.extend(
      input
        .files
        .iter()
        .enumerate()
        .map(|(i, f)| self.input_link(slot, i, f, cx)),
    );
    // Give the input name a full line, even on the smallest board. Extra
    // attachment buttons flow below the picture instead of obscuring it.
    let inline = actions.len() <= 4;
    let reserved = if inline {
      actions.len() as f32 * 25.
    } else {
      0.
    };
    let subtitle = if reserved >= 50.
      && let Some(count) = input.parts
    {
      format!("{count} parts")
    } else {
      info
    };
    let buttons = div()
      .flex()
      .items_center()
      .gap(px(2.))
      .when(inline, |d| d.absolute().right_0().bottom_0())
      .when(!inline, |d| d.flex_wrap().justify_end())
      .children(actions.into_iter().map(|button| button.occlude()));
    let jump = div()
      .id("jump")
      .role(gpui::Role::Button)
      .aria_label(tip.clone())
      .tooltip(picture.hint(tip))
      .min_w(px(0.))
      .w_full()
      .cursor_pointer()
      .flex()
      .items_center()
      .gap(px(6.))
      .h(px(44.))
      .hover(|b| b.bg(rgb(RAISED)))
      .child(picture.numbered_tile(number, if active { input.kind.color() } else { MUTED }))
      .child(
        div()
          .flex_1()
          .flex()
          .flex_col()
          .min_w(px(0.))
          .child(
            labels::input_caption(short)
              .text_size(px(12.))
              .text_color(rgb(if active { TEXT } else { MUTED })),
          )
          .child(
            div()
              .mr(px(reserved))
              .truncate()
              .text_size(px(10.))
              .text_color(rgb(MUTED))
              .child(subtitle),
          ),
      );
    div()
      .id(("shot-input", slot))
      .px_2()
      .pb_1()
      .flex_none()
      .when(selected, |b| b.bg(rgb(SELECTED)))
      .child(
        div()
          .relative()
          .child(self.input_jump(row, slot, Visit::Input, jump, cx))
          .child(buttons),
      )
      .child(input.timing(shot, at))
  }

  pub(super) fn compare_reference(
    &self,
    id: &str,
    compact: bool,
    cx: &Context<Self>,
  ) -> Option<Stateful<Div>> {
    let seq = self.sequence(id).ok()?;
    let name = &seq.name;
    let active = self.can_compare_sequence(id);
    let tip = if active {
      format!("Compare with {name} at the current time")
    } else {
      format!("Return to the working cut to compare with {name}")
    };
    let id = id.to_owned();
    let button = icon_button("shots-compare", Icon::Compare, false, tip)
      .when(!compact, |b| {
        b.w_auto().gap_1().px_2().child(
          div()
            .max_w(px(100.))
            .truncate()
            .text_size(px(11.))
            .child(name.clone()),
        )
      })
      .when(!active, |b| b.opacity(0.4).cursor_default())
      .when(active, |b| {
        b.on_click(cx.listener(move |v, _, w, cx| v.compare_sequence_click(id.clone(), w, cx)))
      });
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor("shots-compare"));
    Some(button)
  }

  pub(in crate::review) fn shot_inputs(&self, width: u16, cx: &Context<Self>) -> Div {
    let panel = div()
      .flex_none()
      .w(px(width as f32))
      .flex()
      .flex_col()
      .bg(rgb(PANEL))
      .border_r_1()
      .border_color(rgb(BASE));
    let outline = self.program_outline();
    let Some(row) = self.current_row() else {
      return panel;
    };
    let Some(shot) = outline.shots.get(row) else {
      return panel;
    };
    let scroll = &self.studio.board.input_scroll;
    let focus = (shot.shot_id.clone(), self.tape.sequence_id.clone());
    if self.studio.board.input_focus.borrow().as_ref() != Some(&focus) {
      self.studio.board.input_focus.replace(Some(focus));
      self.studio.board.input_selected.set(None);
      scroll.set_offset(Default::default());
    }
    let selected = self.selected_input(&outline, shot);
    if self.studio.board.input_selected.replace(selected) != selected
      && let Some(index) = selected
    {
      scroll.scroll_to_item(index)
    }
    let title = if shot.chapter.is_empty() {
      shot.title.clone()
    } else {
      format!("{} · {}", shot.chapter, shot.title)
    };
    let tip = format!(
      "{}  ·  {} – {}\n{}\n{}",
      shot.shot_id,
      format_time(shot.start_ms),
      format_time(shot.end_ms),
      title,
      shot.keywords.join(" · ")
    );
    let n = shot.inputs.len();
    let duration = format!("{:.2} s", (shot.end_ms - shot.start_ms) as f64 / 1000.);
    let count = if n == 1 {
      "1 input".to_owned()
    } else {
      format!("{n} inputs")
    };
    let keys = shot.camera_keys + self.shot_key_times(row, Section::Camera).len();
    let camera = match keys {
      0 => String::new(),
      1 => "  ·  1 camera key".to_owned(),
      n => format!("  ·  {n} camera keys"),
    };
    let header = div()
      .flex_none()
      .px_2()
      .py_1()
      .border_b_1()
      .border_color(rgb(BORDER))
      .child(
        div()
          .flex()
          .items_center()
          .gap_2()
          .h(px(30.))
          .child(
            div()
              .flex_none()
              .text_color(rgb(ACCENT))
              .child(format!("#{:03}", row + 1)),
          )
          .child(
            div()
              .id("shots-title")
              .flex_1()
              .min_w(px(0.))
              .truncate()
              .text_color(rgb(TEXT))
              .text_size(px(12.))
              .tooltip(hint(tip))
              .child(shot.title.clone()),
          )
          .child(
            div()
              .text_color(rgb(MUTED))
              .text_size(px(10.))
              .max_w(px((width as f32 * 0.28).min(90.)))
              .truncate()
              .child(shot.chapter.clone()),
          )
          .when(self.following_shot_inputs(), |h| {
            h.child(self.shot_inputs_button(n, false, true, cx))
          }),
      )
      .child(
        div()
          .flex()
          .items_center()
          .gap(px(2.))
          .child(
            div()
              .flex_1()
              .min_w(px(0.))
              .truncate()
              .text_color(rgb(MUTED))
              .text_size(px(11.))
              .child(format!("{duration}  ·  {count}{camera}")),
          )
          .child(self.check_controls(Some(row), cx)),
      );
    let list = div()
      .id("shots-input-list")
      .flex_1()
      .min_h(px(0.))
      .overflow_y_scroll()
      .track_scroll(scroll)
      .children(
        shot
          .inputs
          .iter()
          .enumerate()
          .map(|(slot, input)| self.input_row(shot, slot, input, selected == Some(slot), cx)),
      );
    let list = div()
      .relative()
      .flex()
      .flex_col()
      .flex_1()
      .min_h(px(0.))
      .child(list)
      .child(workspace::scroll_indicator(scroll));
    #[cfg(feature = "visual-tests")]
    let list = list.child(self.measure_monitor("shots-input-viewport"));
    panel.child(header).child(list)
  }
}
