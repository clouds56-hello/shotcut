//! A browsable row of Program posters. Cards stay legible for a one-frame
//! insert as well as a long take. The timing strip below is proportional.
use super::*;
use gpui::{ClickEvent, ScrollEvent, rgba};

fn first_card(anchor: usize, total: usize, count: usize) -> usize {
  anchor
    .saturating_sub(count / 2)
    .min(total.saturating_sub(count))
}

impl Navigation {
  fn strip_start(&self, active: usize, total: usize, count: usize, playing: bool) -> usize {
    if let Some((row, first)) = self.browse
      && active == row
      && (!playing || self.clicked.is_some() && (first..first + count).contains(&active))
    {
      return first.min(total - count);
    }
    first_card(active, total, count)
  }

  fn card_id<'a>(&'a self, slot: usize, displayed: &'a str, double: bool) -> &'a str {
    if double
      && let Some((i, id)) = &self.clicked
      && *i == slot
    {
      return id;
    }
    displayed
  }
}

impl Review {
  pub(super) fn shot_strip(
    &self,
    f: &Focus,
    width: f32,
    compact: bool,
    window: &Window,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let outline = self.program_outline();
    let shots = &outline.shots;
    let total = shots.len();
    let natural = if compact { 114. } else { 146. };
    let count = ((width / natural).round() as usize).max(1).min(total);
    let gap = 4.;
    let card = ((width + gap) / count as f32 - gap).min(if compact { 148. } else { 196. });
    let height = if compact { 54. } else { 74. };
    let at = f.row;
    let start =
      self
        .tape
        .shot_navigation
        .strip_start(at, total, count, self.transport_rate() != 0.);
    let visible = start..start + count;
    let priority = at.clamp(visible.start, visible.end - 1);
    self.prioritize_shot(self.program_time(priority), window, cx);
    let layout = Layout {
      start,
      card,
      height,
      active: at,
    };
    let items = visible.map(|row| self.timeline_card(row, layout, cx));
    div()
      .id("shot-strip")
      .flex()
      .flex_none()
      .overflow_hidden()
      .gap(px(gap))
      .pb(px(4.))
      .aria_label("Shot overview")
      .on_scroll(cx.listener(move |v, e: &ScrollEvent, _, cx| {
        if v.transport_rate() != 0. {
          return;
        }
        let delta = e.delta.pixel_delta(px(42.));
        let d = f32::from(if delta.x.abs() > delta.y.abs() {
          delta.x
        } else {
          delta.y
        });
        let nav = &mut v.tape.shot_navigation;
        nav.scroll -= d;
        let steps = (nav.scroll / 35.).trunc() as isize;
        if steps != 0 {
          nav.scroll -= steps as f32 * 35.;
          let prev = nav
            .browse
            .filter(|(r, _)| *r == at)
            .map_or(start, |(_, p)| p);
          let next = prev.saturating_add_signed(steps).min(total - count);
          nav.browse = Some((at, next));
          nav.clicked = None;
          cx.notify();
        }
        cx.stop_propagation();
      }))
      .children(items)
  }

  fn timeline_card(&self, row: usize, layout: Layout, cx: &Context<Self>) -> Stateful<Div> {
    let outline = self.program_outline();
    let s = &outline.shots[row];
    let Layout {
      start,
      card,
      height,
      active,
    } = layout;
    let duration = s.end_ms.saturating_sub(s.start_ms);
    let live = row == active;
    let pos = self
      .tape_position()
      .saturating_sub(s.start_ms)
      .min(duration) as f32
      / duration.max(1) as f32;
    let (poster, error) = if live && let Some(frame) = self.playing_shot_picture(row) {
      (frame, None)
    } else {
      self.shot_poster(self.program_time(row), View::Program, &cx.entity())
    };
    let title = if s.title.is_empty() {
      s.shot_id.clone()
    } else {
      s.title.clone()
    };
    let keys = s.camera_keys + self.shot_key_times(row, studio::Section::Camera).len();
    let seconds = format!("{:.2}s", duration as f64 * 0.001);
    let count = s.inputs.len();
    let inputs = if count == 1 { "input" } else { "inputs" };
    let key = if keys == 1 { "key" } else { "keys" };
    let tip = error.unwrap_or_else(|| {
      format!(
        "{:02}  {title}\n{}  –  {}   ·   {count} {inputs}   ·   {keys} camera {key}\nClick to visit. Double-click to follow this shot.",
        s.number,playhead::format(s.start_ms),playhead::format(s.end_ms)
      )
    });
    let tile = div()
      .relative()
      .h(px(height))
      .bg(rgb(0x090b0e))
      .overflow_hidden()
      .child(poster.absolute().inset_0())
      .child(
        badge()
          .left(px(4.))
          .child(format!("{:02}", s.number))
          .when(live, |d| d.bg(rgb(ACCENT)).text_color(rgb(BASE))),
      )
      .child(badge().right(px(4.)).child(seconds))
      .when(live, |d| {
        d.child(
          div()
            .absolute()
            .bottom_0()
            .left_0()
            .h(px(3.))
            .w(relative(pos))
            .bg(rgb(ACCENT)),
        )
      });
    let footer = div()
      .flex()
      .items_center()
      .h(px(22.))
      .px(px(5.))
      .gap(px(4.))
      .child(
        div()
          .flex_1()
          .min_w(px(0.))
          .truncate()
          .text_size(px(11.))
          .text_color(rgb(if live { ACCENT } else { TEXT }))
          .child(title),
      )
      .when(keys > 0 && card > 116., |d| {
        d.child(Icon::Camera.glyph(GOLD).size(px(12.)))
      })
      .when(card >= 100., |d| {
        d.child(Icon::Layers.glyph(MUTED).size(px(12.))).child(
          timecode(count.to_string())
            .text_size(px(10.))
            .text_color(rgb(MUTED)),
        )
      });
    let slot = row - start;
    let shot_id = s.shot_id.clone();
    let button = div()
      .id(("shot-card", row))
      .relative()
      .cursor_pointer()
      .flex_col()
      .flex()
      .flex_none()
      .w(px(card))
      .rounded(px(4.))
      .border_1()
      .overflow_hidden()
      .role(gpui::Role::Button)
      .aria_label(tip.clone())
      .tooltip(hint(tip))
      .border_color(rgb(if live { ACCENT } else { BORDER }))
      .bg(rgb(if live { SELECTED } else { RAISED }))
      .hover(|d| d.border_color(rgb(TEXT)))
      .child(tile)
      .child(footer)
      .on_click(cx.listener(move |v, e: &ClickEvent, w, cx| {
        let enter = e.click_count() > 1;
        let id = v.tape.shot_navigation.card_id(slot, &shot_id, enter);
        let Ok(row) = v.agent_row(None, Some(id)) else {
          return;
        };
        v.visit_shot(row, enter, w, cx);
        // The first click must leave the same card under the pointer.
        if !enter {
          v.tape.shot_navigation.browse = Some((row, start));
          v.tape.shot_navigation.clicked = Some((slot, shot_id.clone()));
        }
      }));
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor(&format!("shot-card-{}", s.number)));
    button
  }
}

#[derive(Clone, Copy)]
struct Layout {
  start: usize,
  active: usize,
  card: f32,
  height: f32,
}

fn badge() -> Div {
  div()
    .absolute()
    .top(px(4.))
    .h(px(16.))
    .flex()
    .items_center()
    .px(px(4.))
    .rounded(px(3.))
    .bg(rgba(0x0c1218e0))
    .text_color(rgb(TEXT))
    .text_size(px(10.))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn double_click_follows_the_first_card_even_if_playback_crosses_an_insert() {
    let mut nav = Navigation {
      browse: Some((8, 2)),
      clicked: Some((6, "insert".into())),
      ..Default::default()
    };
    assert_eq!(nav.strip_start(8, 28, 9, true), 2);
    assert_eq!(nav.strip_start(9, 28, 9, true), 5);
    assert_eq!(nav.card_id(6, "later", true), "insert");
    assert_eq!(nav.card_id(5, "other", true), "other");
    assert_eq!(nav.card_id(6, "later", false), "later");
    nav.clicked = None;
    assert_eq!(nav.strip_start(8, 28, 9, false), 2);
    assert_eq!(nav.strip_start(8, 28, 9, true), 4);
  }

  #[test]
  fn following_keeps_the_active_card_between_the_first_and_last_shots() {
    for total in 1..25 {
      for count in 1..=total {
        for current in 0..total {
          let first = first_card(current, total, count);
          assert!((first..first + count).contains(&current));
          assert!(first + count <= total);
        }
      }
    }
  }
}
