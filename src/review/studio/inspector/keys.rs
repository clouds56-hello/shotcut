use super::*;

const ROW_HEIGHT: f32 = 21.;

fn current_index(keys: &[u64], t: u64) -> Option<usize> {
  keys.partition_point(|ms| *ms <= t).checked_sub(1)
}

fn adjacent(keys: &[u64], time: u64, forward: bool) -> Option<u64> {
  let index = if forward {
    keys.partition_point(|&key| key <= time)
  } else {
    keys.partition_point(|&key| key < time).checked_sub(1)?
  };
  keys.get(index).copied()
}

impl Module {
  // A key at the exclusive shot end belongs to the outgoing picture.
  // Transition edges and global grades can cross that boundary.
  fn seek_times(&self, end: u64, duration: u64) -> Vec<u64> {
    let limit = match self.section {
      Section::Transition | Section::Look => duration,
      _ => end,
    }
    .saturating_sub(1);
    self.keys_ms.iter().map(|&ms| ms.min(limit)).collect()
  }
}

#[derive(Serialize)]
pub(super) struct KeyNavigation {
  current_index: Option<usize>,
  previous_ms: Option<u64>,
  next_ms: Option<u64>,
  seek_ms: Vec<u64>,
}

impl KeyNavigation {
  fn new(module: &Module, t: u64, end: u64, duration: u64) -> Self {
    let seek_ms = module.seek_times(end, duration);
    Self {
      current_index: current_index(&seek_ms, t).map(|i| i + 1),
      previous_ms: adjacent(&seek_ms, t, false),
      next_ms: adjacent(&seek_ms, t, true),
      seek_ms,
    }
  }
}

impl Inspector<'_> {
  pub(super) fn key_navigation(&self, section: Section, duration: u64) -> Option<KeyNavigation> {
    let module = self
      .modules
      .iter()
      .find(|m| m.section == section && !m.keys_ms.is_empty())?;
    Some(KeyNavigation::new(
      module,
      self.time_ms,
      self.output.end,
      duration,
    ))
  }
}

impl Review {
  pub(in crate::review) fn step_inspector_key(
    &mut self,
    forward: bool,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let info = self.shot_readout().ok_or("Open a sequence first.")?;
    let nav = info
      .key_navigation(self.studio.section, self.tape_duration())
      .ok_or("Choose an Inspector section with keys.")?;
    let time = if forward {
      nav.next_ms
    } else {
      nav.previous_ms
    }
    .ok_or("No key in that direction in the selected section.")?;
    // A jump can land on the active key after the user browsed away.
    self.studio.parameter_focus.set(None);
    self.studio.key_focus.set(None);
    self.seek_tape(time, 0., cx);
    self.focus_player(window, cx);
    Ok(())
  }

  pub(in crate::review) fn validate_key(
    &self,
    section: Section,
    index: usize,
  ) -> Result<(), String> {
    let info = self.shot_readout().ok_or("Open a sequence first.")?;
    if info
      .modules
      .iter()
      .any(|m| m.section == section && index > 0 && index <= m.keys_ms.len())
    {
      Ok(())
    } else {
      Err("Choose a one-based key index in the selected Inspector section.".into())
    }
  }

  pub(in crate::review) fn browse_key(&self, index: usize) {
    self.studio.requested_key.set(Some(index - 1));
  }

  pub(in crate::review) fn first_visible_key(&self, visible: bool) -> Option<usize> {
    if !visible || self.preview.is_none() || self.studio.key_focus.get()?.1 != self.studio.section {
      return None;
    }
    let state = self.studio.key_list.0.borrow();
    let list = state.base_handle.bounds();
    let panel = self.studio.parameters.bounds();
    if list.top() >= panel.bottom() || list.bottom() <= panel.top() {
      return None;
    }
    let clipped = (panel.top() - list.top()).max(px(0.));
    let offset = clipped - state.base_handle.offset().y;
    Some((f32::from(offset).max(0.) / ROW_HEIGHT) as usize + 1)
  }

  fn key_value(&self, row: usize, section: Section, t: u64, index: usize) -> String {
    let timing = self.tape.timing();
    let source = timing.source_at(row, t as f64).unwrap_or_default();
    let local = t.saturating_sub(timing.start_ms(row));
    let id = self.shot_id(self.visible[row]);
    let recipe = &self.tape.recipe;
    let shot = recipe.shots.get(id);
    match section {
      Section::Camera => {
        let pose = shot
          .and_then(|s| s.camera.as_ref())
          .map(|c| c.at(source, local as f64))
          .unwrap_or_default();
        format!("{:.2}×   {:+.1}°", pose.zoom, pose.roll_deg)
      }
      Section::Speed => {
        let rate = shot.map_or(1., |s| s.speed.rate_at(source.round() as u64));
        if timing.rate_at(row, t as f64) == 0. {
          format!("Hold   {rate:.2}×")
        } else {
          format!("{rate:.2}×")
        }
      }
      Section::Color => color_summary(recipe.layer(id, source, local as f64).grade.color),
      Section::Filters => filter_summary(&recipe.layer(id, source, local as f64).grade.filters),
      Section::Look => color_summary(recipe.grade(t as f64).color),
      Section::Transition => ["Join", "Middle", "End"][index].to_owned(),
      _ => String::new(),
    }
  }

  pub(super) fn key_list(&self, m: &Module, t: u64, cx: &Context<Self>) -> Div {
    let Some((_, point)) = self.monitor_point() else {
      return div();
    };
    let row = point.row;
    let navigation = KeyNavigation::new(m, t, self.tape.timing().end_ms(row), self.tape_duration());
    let back = navigation.previous_ms;
    let next = navigation.next_ms;
    let keys = navigation.seek_ms;
    let section = m.section;
    let current = navigation.current_index.map(|i| i - 1);
    let count = keys.len();
    let focus = (self.visible[row], section, current.unwrap_or_default());
    // Leave the wheel alone on redraw. Move the list only when playback
    // crosses a key, the shot changes or an explicit browse request arrives.
    let previous = self.studio.key_focus.replace(Some(focus));
    if let Some(requested) = self.studio.requested_key.take() {
      self
        .studio
        .key_list
        .scroll_to_item_strict(requested.min(count - 1), ScrollStrategy::Center);
    } else if previous != Some(focus) {
      self
        .studio
        .key_list
        .scroll_to_item_strict(focus.2, ScrollStrategy::Center);
    }
    let entity = cx.entity();
    let label = if section == Section::Transition {
      "Edges"
    } else {
      "Keys"
    };
    let list = uniform_list(
      ("parameter-keys", section as usize),
      count,
      move |rows, _, cx| {
        let view = entity.read(cx);
        rows
          .map(|i| {
            let ms = keys[i];
            let active = Some(i) == current;
            let value = view.key_value(row, section, ms, i);
            let weak = entity.downgrade();
            div()
              .id(("parameter-key", i))
              .role(gpui::Role::Button)
              .aria_label(format!(
                "Go to {} {} at {}, {value}",
                label,
                i + 1,
                format_time(ms)
              ))
              .h(px(ROW_HEIGHT))
              .w_full()
              .px_1()
              .flex()
              .gap_2()
              .items_center()
              .cursor_pointer()
              .bg(rgb(if active { SELECTED } else { BASE }))
              .text_color(rgb(if active { ACCENT } else { MUTED }))
              .hover(|s| s.bg(rgb(RAISED)).text_color(rgb(TEXT)))
              .child(
                div()
                  .w(px(23.))
                  .text_size(px(10.))
                  .child(format!("{:02}", i + 1)),
              )
              .child(timecode(format_time(ms)).text_size(px(10.)))
              .child(
                div()
                  .flex_1()
                  .min_w(px(0.))
                  .truncate()
                  .text_right()
                  .child(value),
              )
              .on_click(move |_, w, cx| {
                let _ = weak.update(cx, |v, cx| {
                  v.seek_tape(ms, 0., cx);
                  v.focus_player(w, cx);
                });
              })
          })
          .collect()
      },
    )
    .track_scroll(&self.studio.key_list)
    .h(px(ROW_HEIGHT * count.min(5) as f32))
    .w_full();
    let step = |forward: bool, target: Option<u64>| {
      let (id, icon, action, shortcut) = if forward {
        ("next-key", Icon::KeyNext, "Next", "⌥↓")
      } else {
        ("previous-key", Icon::KeyBack, "Previous", "⌥↑")
      };
      let kind = if section == Section::Transition {
        "transition edge"
      } else {
        "keyframe"
      };
      let at = target
        .map(format_time)
        .map(|time| format!("    {time}"))
        .unwrap_or_default();
      icon_button(
        id,
        icon,
        false,
        format!("{action} {kind}    {shortcut}{at}"),
      )
      .w(px(25.))
      .h(px(22.))
      .when_else(
        target.is_some(),
        |d| {
          d.on_click(cx.listener(move |v, _, w, cx| {
            let _ = v.step_inspector_key(forward, w, cx);
          }))
        },
        |d| d.opacity(0.33).cursor_default(),
      )
    };
    div()
      .py(px(2.))
      .child(
        div()
          .flex()
          .gap_1()
          .items_center()
          .h(px(24.))
          .text_color(rgb(ACCENT))
          .child(format!(
            "{label}   {} / {count}",
            current.map_or(0, |i| i + 1)
          ))
          .child(div().flex_1())
          .child(
            div()
              .text_color(rgb(MUTED))
              .text_size(px(10.))
              .child(if count > 5 {
                "Scroll to browse"
              } else {
                "Timeline time"
              }),
          )
          .child(step(false, back))
          .child(step(true, next)),
      )
      .child(
        div()
          .when(count > 5, |d| d.on_scroll(|_, _, cx| cx.stop_propagation()))
          .child(list),
      )
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn terminal_keys_seek_inside_the_shot_but_transition_edges_can_cross_it() {
    let mut module = Module {
      section: Section::Camera,
      label: "Camera",
      field: None,
      status: Status::Ready,
      summary: String::new(),
      values: vec![],
      keys_ms: vec![0, 480, 500],
    };
    let nav = KeyNavigation::new(&module, 499, 500, 900);
    assert_eq!(nav.seek_ms, [0, 480, 499]);
    assert_eq!(nav.current_index, Some(3));
    assert_eq!(nav.previous_ms, Some(480));
    assert_eq!(nav.next_ms, None);
    module.section = Section::Transition;
    assert_eq!(
      KeyNavigation::new(&module, 499, 500, 900).next_ms,
      Some(500)
    );
    module.section = Section::Look;
    assert_eq!(KeyNavigation::new(&module, 499, 500, 500).next_ms, None);
  }

  #[test]
  fn adjacent_keys_skip_equal_times_and_stop_at_the_edges() {
    let keys = [10, 14, 14, 20];
    assert_eq!(adjacent(&keys, 14, true), Some(20));
    assert_eq!(adjacent(&keys, 14, false), Some(10));
    assert_eq!(adjacent(&keys, 15, false), Some(14));
    assert_eq!(adjacent(&keys, 15, true), Some(20));
    assert_eq!(adjacent(&keys, 20, true), None);
    assert_eq!(adjacent(&keys, 10, false), None);
    assert_eq!(adjacent(&[], 0, true), None);
  }

  #[test]
  fn key_selection_follows_time_and_preserves_manual_browsing_between_keys() {
    let keys = [1000, 1200, 1400];
    assert_eq!(current_index(&keys, 850), None);
    assert_eq!(current_index(&keys, 1000), Some(0));
    assert_eq!(current_index(&keys, 1300), Some(1));
    assert_eq!(current_index(&keys, 1500), Some(2));
  }
}
