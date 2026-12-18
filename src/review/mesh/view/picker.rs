//! Browse a large motion study without changing the placed animation or edit.
use super::*;

const ROW: f32 = 43.;
const VISIBLE_ROWS: usize = 8;

pub(in crate::review::mesh) struct Picker {
  search: Entity<SearchInput>,
  _subscription: Subscription,
  hits: Vec<usize>,
  row: usize,
  scroll: UniformListScrollHandle,
}

impl Panel {
  pub(super) fn can_browse(&self) -> bool {
    self.origin.is_none() && self.book.shots.len() > 1
  }

  fn filter_motions(&mut self, query: &str) {
    let Some(m) = &mut self.picker else { return };
    let lower = query.to_lowercase();
    let words: Vec<_> = lower.split_whitespace().collect();
    m.hits = self
      .book
      .shots
      .iter()
      .enumerate()
      .filter_map(|(i, s)| {
        if words.is_empty() {
          return Some(i);
        }
        let text = format!("{} {}", s.label, s.id).to_lowercase();
        words.iter().all(|word| text.contains(word)).then_some(i)
      })
      .collect();
    m.row = m
      .hits
      .iter()
      .position(|&i| i == self.draw.shot)
      .unwrap_or(0);
    if !m.hits.is_empty() {
      m.scroll
        .scroll_to_item_strict(m.row, ScrollStrategy::Center);
    }
  }
}

impl Review {
  #[cfg(feature = "visual-tests")]
  pub(in crate::review) fn motion_search(&self) -> Option<&Entity<SearchInput>> {
    Some(&self.mesh.as_ref()?.picker.as_ref()?.search)
  }

  pub(super) fn adjacent_motion(&mut self, offset: isize, w: &mut Window, cx: &mut Context<Self>) {
    let Some(p) = &self.mesh else { return };
    let Some(i) = p.draw.shot.checked_add_signed(offset) else {
      return;
    };
    if p.can_browse()
      && let Some(shot) = p.book.shots.get(i)
    {
      self.apply_mesh(
        Action::Shot {
          id: shot.id.clone(),
        },
        w,
        cx,
      );
    }
  }

  pub(super) fn open_motion_picker(&mut self, w: &mut Window, cx: &mut Context<Self>) {
    let Some(p) = self.mesh.as_mut().filter(|p| p.can_browse()) else {
      return;
    };
    let search = cx.new(SearchInput::for_motions);
    let subscription = cx.subscribe(&search, |v, input, _: &SearchChanged, cx| {
      if let Some(p) = &mut v.mesh {
        p.filter_motions(input.read(cx).query());
        cx.notify();
      }
    });
    cx.focus_view(&search, w);
    p.picker = Some(Picker {
      search,
      _subscription: subscription,
      hits: Vec::new(),
      row: 0,
      scroll: Default::default(),
    });
    p.filter_motions("");
    cx.notify();
  }

  fn dismiss_motion_picker(&mut self, w: &mut Window, cx: &mut Context<Self>) {
    if let Some(p) = &mut self.mesh {
      p.picker = None;
      self.focus_player(w, cx);
      cx.notify();
    }
  }

  pub(super) fn motion_picker_key(
    &mut self,
    e: &gpui::KeyDownEvent,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let Some(p) = &mut self.mesh else { return };
    let Some(m) = &mut p.picker else { return };
    let k = &e.keystroke;
    if m.search.read(cx).is_composing() || k.modifiers.modified() {
      return;
    }
    match k.key.as_str() {
      "escape" => self.dismiss_motion_picker(w, cx),
      "up" | "down" if !m.hits.is_empty() => {
        let step = if k.key == "down" { 1 } else { -1 };
        m.row = m.row.saturating_add_signed(step).min(m.hits.len() - 1);
        m.scroll.scroll_to_item(m.row, ScrollStrategy::Nearest);
        cx.notify();
      }
      "enter" => {
        if let Some(&i) = m.hits.get(m.row) {
          let id = p.book.shots[i].id.clone();
          self.apply_mesh(Action::Shot { id }, w, cx);
        }
      }
      _ => return,
    }
    cx.stop_propagation();
  }

  pub(super) fn motion_identity(&self, p: &Panel, cx: &Context<Self>) -> Div {
    let s = p.shot();
    let description = format!("{} · {} · {} frames", s.label, s.id, s.frames);
    let name = div()
      .min_w(px(0.))
      .text_ellipsis_middle()
      .child(s.label.clone());
    let slot = div().flex_1().min_w(px(0.)).flex().gap_1().items_center();
    if !p.can_browse() {
      return slot.child(
        div()
          .id("mesh-source-name")
          .min_w(px(0.))
          .tooltip(hint(description))
          .child(name),
      );
    }
    let adjacent = |prev| {
      let (id, icon, tip, delta, active) = if prev {
        (
          "mesh-source-prev",
          Icon::Previous,
          "Previous animation    [",
          -1,
          p.draw.shot > 0,
        )
      } else {
        (
          "mesh-source-next",
          Icon::Next,
          "Next animation    ]",
          1,
          p.draw.shot + 1 < p.book.shots.len(),
        )
      };
      action_button(self, id, icon, false, tip)
        .when(!active, |b| b.opacity(0.35).cursor_default())
        .when(active, |b| {
          b.on_click(cx.listener(move |v, _, w, cx| v.adjacent_motion(delta, w, cx)))
        })
    };
    let count = format!("{} / {}", p.draw.shot + 1, p.book.shots.len());
    let tip = format!("Find animation    ⌘F\n{description}");
    let button = div()
      .id("mesh-sources")
      .role(gpui::Role::Button)
      .aria_label(format!("Find animation, {}, {count}", s.label))
      .aria_description(tip.clone())
      .tooltip(hint(tip))
      .relative()
      .cursor_pointer()
      .flex()
      .flex_1()
      .min_w(px(0.))
      .max_w(px(405.))
      .items_center()
      .gap_2()
      .px_2()
      .h(px(28.))
      .rounded(px(4.))
      .bg(rgb(if p.picker.is_some() { SELECTED } else { RAISED }))
      .hover(|b| b.bg(rgb(0x315054)))
      .child(Icon::List.glyph(ACCENT).flex_none())
      .child(name.flex_1())
      .child(
        div()
          .flex_none()
          .text_size(px(11.))
          .text_color(rgb(ACCENT))
          .child(count),
      )
      .on_click(cx.listener(|v, _, w, cx| v.open_motion_picker(w, cx)));
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor("mesh-sources"));
    slot
      .child(adjacent(true))
      .child(button)
      .child(adjacent(false))
  }

  fn motion_row(&self, row: usize, entity: &Entity<Self>) -> Option<Stateful<Div>> {
    let p = self.mesh.as_ref()?;
    let picker = p.picker.as_ref()?;
    let index = *picker.hits.get(row)?;
    let shot = &p.book.shots[index];
    let current = index == p.draw.shot;
    let selected = row == picker.row;
    let id = shot.id.clone();
    let weak = entity.downgrade();
    let start = format_time((shot.start_frame as u64).saturating_mul(1000) / shot.rate as u64);
    let description = format!("{} · {} · {start} · {} frames", shot.label, id, shot.frames);
    let item = div()
      .id(("motion-row", index))
      .role(gpui::Role::Button)
      .aria_label(description.clone())
      .tooltip(hint(description))
      .relative()
      .w_full()
      .h(px(ROW))
      .flex()
      .items_center()
      .gap_2()
      .px_2()
      .rounded(px(3.))
      .cursor_pointer()
      .when(selected, |b| b.bg(rgb(SELECTED)))
      .hover(|b| b.bg(rgb(0x315054)))
      .child(
        div()
          .w(px(32.))
          .flex_none()
          .text_right()
          .text_color(rgb(MUTED))
          .child((index + 1).to_string()),
      )
      .child(
        div()
          .w(px(16.))
          .flex_none()
          .when(current, |b| b.child(Icon::Check.glyph(ACCENT))),
      )
      .child(
        div()
          .flex_1()
          .min_w(px(0.))
          .flex()
          .flex_col()
          .child(
            div()
              .text_ellipsis_middle()
              .when(current, |b| b.text_color(rgb(ACCENT)))
              .child(shot.label.clone()),
          )
          .child(
            div()
              .text_ellipsis_middle()
              .text_color(rgb(MUTED))
              .text_size(px(11.))
              .child(id.clone()),
          ),
      )
      .child(
        div()
          .flex_none()
          .text_right()
          .text_color(rgb(MUTED))
          .text_size(px(11.))
          .mr_2()
          .child(div().child(start))
          .child(div().child(format!("{} frames", shot.frames))),
      )
      .on_click(move |_, w, cx| {
        let _ = weak.update(cx, |v, cx| {
          v.apply_mesh(Action::Shot { id: id.clone() }, w, cx)
        });
      });
    #[cfg(feature = "visual-tests")]
    let item = item.when(selected, |b| {
      b.child(self.measure_monitor("mesh-source-choice"))
    });
    Some(item)
  }

  pub(super) fn motion_picker(&self, p: &Panel, w: &Window, cx: &Context<Self>) -> Option<Div> {
    let picker = p.picker.as_ref()?;
    let count = picker.hits.len();
    let entity = cx.entity();
    let list = uniform_list("motion-source-list", count, move |range, _, cx| {
      let v = entity.read(cx);
      range.filter_map(|row| v.motion_row(row, &entity)).collect()
    })
    .track_scroll(&picker.scroll)
    .flex_1()
    .min_h(px(0.));
    let size = w.viewport_size();
    let width = px(467.).min(size.width - px(16.));
    let left = px(188.).min(size.width - width - px(8.));
    let rows = count.clamp(1, VISIBLE_ROWS);
    let height = px(rows as f32 * ROW + 71.).min(size.height - px(50.));
    let panel = div()
      .id("motion-sources")
      .absolute()
      .occlude()
      .top(px(40.))
      .left(left)
      .w(width)
      .h(height)
      .rounded(px(5.))
      .bg(rgb(RAISED))
      .border_1()
      .border_color(rgb(BORDER))
      .shadow_md()
      .p_1()
      .flex()
      .flex_col()
      .child(picker.search.clone())
      .child(
        div()
          .h(px(30.))
          .flex_none()
          .flex()
          .items_center()
          .justify_between()
          .px_2()
          .border_b_1()
          .border_color(rgb(BORDER))
          .text_size(px(11.))
          .text_color(rgb(MUTED))
          .child(format!("Animations   {count}"))
          .child("Source time   /   Length"),
      )
      .when(count == 0, |b| {
        b.child(
          div()
            .p_3()
            .text_color(rgb(MUTED))
            .child("No matching animations"),
        )
      })
      .when(count > 0, |b| {
        b.child(list).child(workspace::scroll_indicator(
          &picker.scroll.0.borrow().base_handle,
        ))
      });
    let dismiss = div()
      .id("dismiss-motion-sources")
      .absolute()
      .inset_0()
      .occlude()
      .on_any_mouse_down(cx.listener(|v, _, w, cx| {
        cx.stop_propagation();
        v.dismiss_motion_picker(w, cx);
      }));
    Some(div().absolute().inset_0().child(dismiss).child(panel))
  }
}
