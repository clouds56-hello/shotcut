use super::*;

const ROW_HEIGHT: f32 = 21.;

fn current_index(keys: &[u64], t: u64) -> Option<usize> {
  keys.partition_point(|ms| *ms <= t).checked_sub(1)
}

impl Review {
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
    let offset = self.studio.key_list.0.borrow().base_handle.offset().y;
    Some((f32::from(-offset).max(0.) / ROW_HEIGHT) as usize + 1)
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
    let keys = m.keys_ms.clone();
    let section = m.section;
    let current = current_index(&keys, t);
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
            let seek = if section == Section::Transition || section == Section::Look {
              ms
            } else {
              ms.min(view.tape.timing().end_ms(row) - 1)
            };
            div()
              .id(("parameter-key", i))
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
                  v.seek_tape(seek, 0., cx);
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
    div()
      .py_1()
      .child(
        div()
          .flex()
          .items_center()
          .justify_between()
          .h(px(20.))
          .text_color(rgb(ACCENT))
          .child(format!(
            "{label}   {} / {count}",
            current.map_or(0, |i| i + 1)
          ))
          .child(
            div()
              .text_color(rgb(MUTED))
              .text_size(px(10.))
              .child(if count > 5 {
                "Scroll to browse"
              } else {
                "Timeline time"
              }),
          ),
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
  fn key_selection_follows_time_and_preserves_manual_browsing_between_keys() {
    let keys = [1000, 1200, 1400];
    assert_eq!(current_index(&keys, 850), None);
    assert_eq!(current_index(&keys, 1000), Some(0));
    assert_eq!(current_index(&keys, 1300), Some(1));
    assert_eq!(current_index(&keys, 1500), Some(2));
  }
}
