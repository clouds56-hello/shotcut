use super::*;
use crate::review::studio::Section;

fn change_count(count: usize) -> String {
  if count == 1 {
    "1 change".into()
  } else {
    format!("{count} changes")
  }
}

struct AtPlayhead {
  a: Vec<usize>,
  b: Vec<usize>,
}

impl AtPlayhead {
  fn new(view: &Review, session: &Session, changes: &Changes) -> Self {
    let active = view.version_frame();
    let indices = |side| {
      changes
        .here(view, session, side, active)
        .unwrap_or_default()
    };
    Self {
      a: indices(Side::A),
      b: indices(Side::B),
    }
  }

  fn first(&self, changes: &Changes, active: Side) -> Option<usize> {
    let (primary, other) = match active {
      Side::A => (&self.a, &self.b),
      Side::B => (&self.b, &self.a),
    };
    primary.iter().chain(other).copied().min_by_key(|&i| {
      (
        changes.groups[i].key.is_none(),
        match changes.groups[i].subject {
          Subject::Placement { .. } | Subject::Track { .. } => 0,
          Subject::Transition { .. } => 1,
          Subject::Shot { .. } => 2,
          _ => 3,
        },
      )
    })
  }

  fn includes(&self, index: usize, side: Side) -> bool {
    match side {
      Side::A => self.a.contains(&index),
      Side::B => self.b.contains(&index),
    }
  }
}

impl Changes {
  pub(in crate::review::drafts::versions) fn open_list(
    &self,
    top: ListPosition,
  ) -> Option<gpui::ListState> {
    if self.groups.is_empty() {
      return None;
    }
    let state = gpui::ListState::new(self.groups.len(), gpui::ListAlignment::Top, px(140.));
    state.scroll_to(gpui::ListOffset {
      item_ix: top.row.min(self.groups.len() - 1),
      offset_in_item: px(f32::from(top.offset_px)),
    });
    Some(state)
  }
}

impl Review {
  fn show_comparison_list(&mut self, open: bool, w: &mut Window, cx: &mut Context<Self>) {
    let Some(session) = &self.versions else {
      return;
    };
    let Some(changes) = &session.changes else {
      return;
    };
    if self.notes.composing() || self.notes.saving() {
      return;
    }
    let list = if open {
      let current = AtPlayhead::new(self, session, changes).first(changes, session.active);
      let top = current
        .filter(|&i| changes.groups[i].subject != Subject::Music)
        .and_then(|index| changes.order.iter().position(|&i| i == index))
        .unwrap_or(0);
      changes.open_list(ListPosition {
        row: top,
        offset_px: 0,
      })
    } else {
      None
    };
    self.versions.as_mut().expect("comparison").change_list = list;
    self.set_panels(None, Some(true));
    self.inspect_shot_section(Section::History, cx);
    self.focus_player(w, cx);
    cx.notify();
  }

  pub(in crate::review::drafts::versions) fn pair_changes_button(
    &self,
    inspector: bool,
    cx: &Context<Self>,
  ) -> Option<Stateful<Div>> {
    let session = self.versions.as_ref()?;
    let changes = session.changes.as_ref().filter(|c| !c.groups.is_empty())?;
    let open =
      inspector && self.studio.section == Section::History && session.change_list.is_some();
    let label = if open {
      "Return to frame values"
    } else {
      "Show all changes from A to B"
    };
    let tip = format!("{label}\n{}", changes.summary);
    let count = changes.groups.len();
    let button = icon_button("pair-list", Icon::List, open, tip)
      .w(px(if count < 10 { 39. } else { 48. }))
      .gap_1()
      .text_size(px(11.))
      .child(if count > 99 {
        "99+".into()
      } else {
        count.to_string()
      });
    #[cfg(feature = "visual-tests")]
    let button = button.relative().child(self.measure_monitor("pair-list"));
    Some(button.when_else(
      self.notes.composing() || self.notes.saving(),
      |b| b.opacity(0.45).cursor_default(),
      |b| b.on_click(cx.listener(move |v, _, w, cx| v.show_comparison_list(!open, w, cx))),
    ))
  }

  pub(in crate::review::drafts::versions) fn comparison_summary(
    &self,
    cx: &Context<Self>,
  ) -> Option<Div> {
    let session = self.versions.as_ref()?;
    let changes = session.changes.as_ref()?;
    let panel = div().py_1().border_t_1().border_color(rgb(BORDER));
    let count = changes.groups.len();
    if count == 0 {
      return Some(panel.text_color(rgb(MUTED)).child(changes.summary.clone()));
    }
    let at = AtPlayhead::new(self, session, changes);
    let current = at.first(changes, session.active);
    let (label, detail) = match current {
      Some(i) => {
        let group = &changes.groups[i];
        let text = &changes.lines[group.lines.clone()];
        let offset = usize::from(group.key.is_some() && text.len() > 1);
        let mut first = text[offset].clone();
        let more = text.len() - offset - 1;
        if more > 0 {
          first.push_str(&format!("  +{more}"))
        }
        (first, text.join("\n"))
      }
      None => (
        changes.summary.clone(),
        format!("Changes elsewhere in this cut\n{}", changes.summary),
      ),
    };
    let title = current.map_or_else(
      || "Elsewhere".to_owned(),
      |i| {
        changes.groups[i]
          .key_title()
          .unwrap_or_else(|| "At playhead".into())
      },
    );
    let tip = format!("Show all changes from A to B\n{detail}");
    let (prev, next) = changes.neighbors(session, self.version_frame());
    let step = |forward: bool, jump: Option<Jump>| {
      let (key, icon, action) = if forward {
        ("pair-next", Icon::Next, "Next change")
      } else {
        ("pair-previous", Icon::Previous, "Previous change")
      };
      let tip = jump.map_or_else(
        || action.to_owned(),
        |j| {
          let line = &changes.lines[changes.groups[j.index].lines.start];
          format!(
            "{action} on {} at {}\n{line}",
            j.side.label(),
            format_time(j.tape_ms)
          )
        },
      );
      let b = icon_button(key, icon, false, tip).w(px(22.)).h(px(21.));
      let Some(j) = jump else {
        return b.opacity(0.4).cursor_default();
      };
      let id = changes.id.clone();
      #[cfg(feature = "visual-tests")]
      let b = b.relative().child(self.measure_monitor(key));
      b.on_click(cx.listener(move |v, _, w, cx| {
        v.drafts.error = v.locate_change(&id, j.index, j.side, false, cx).err();
        v.focus_player(w, cx);
        cx.notify();
      }))
    };
    let list = icon_button("pair-changes", Icon::List, false, tip)
      .w(px(24.))
      .h(px(21.));
    #[cfg(feature = "visual-tests")]
    let list = list.relative().child(self.measure_monitor("pair-changes"));
    let open = cx
      .listener(|v: &mut Review, _: &gpui::ClickEvent, w, cx| v.show_comparison_list(true, w, cx));
    Some(
      panel
        .child(
          div()
            .flex()
            .items_center()
            .gap_1()
            .child(
              div()
                .min_w(px(0.))
                .flex_1()
                .truncate()
                .text_color(rgb(MUTED))
                .child(title),
            )
            .when(!changes.jumps.is_empty() && count > 1, |d| {
              d.child(step(false, prev)).child(step(true, next))
            })
            .child(div().text_color(rgb(ACCENT)).child(change_count(count)))
            .child(list.on_click(open)),
        )
        .child(
          div()
            .id("pair-change-label")
            .truncate()
            .text_color(rgb(TEXT))
            .tooltip(hint(detail))
            .child(label),
        )
        .when_some(current.or_else(|| (count == 1).then_some(0)), |panel, i| {
          panel.child(self.change_times(i, &at, false, cx.entity().downgrade()))
        }),
    )
  }

  pub(in crate::review) fn comparison_list(&self, cx: &Context<Self>) -> Option<Div> {
    let session = self.versions.as_ref()?;
    let list = session.change_list.as_ref()?;
    let changes = session.changes.as_ref()?;
    if self.studio.section != Section::History {
      return None;
    }
    let mut back = icon_button("pair-frames", Icon::Back, false, "Return to frame values");
    #[cfg(feature = "visual-tests")]
    {
      back = back.relative().child(self.measure_monitor("pair-frames"));
    }
    back = back.on_click(cx.listener(|v, _, w, cx| {
      if let Some(session) = &mut v.versions {
        session.change_list = None;
        v.focus_player(w, cx);
        cx.notify();
      }
    }));
    let labels = |side| session.pair.label(&self.drafts, side, true);
    let header = div()
      .h(px(34.))
      .px_1()
      .bg(rgb(RAISED))
      .flex_none()
      .flex()
      .items_center()
      .gap_1()
      .child(back)
      .child(
        div()
          .text_color(rgb(Side::A.color()))
          .child(format!("A  {}", labels(Side::A))),
      )
      .child("→")
      .child(
        div()
          .text_color(rgb(Side::B.color()))
          .child(format!("B  {}", labels(Side::B))),
      )
      .child(div().flex_1())
      .child(
        div()
          .text_color(rgb(MUTED))
          .child(change_count(changes.groups.len())),
      );
    let entity = cx.entity();
    let at = AtPlayhead::new(self, session, changes);
    let body = gpui::list(list.clone(), move |i, _, cx| {
      let v = entity.read(cx);
      v.comparison_row(i, &at, entity.downgrade())
        .unwrap_or_else(div)
        .into_any_element()
    });
    #[cfg(feature = "visual-tests")]
    let target = Some(self.measure_monitor("pair-list-viewport"));
    #[cfg(not(feature = "visual-tests"))]
    let target = None::<Div>;
    Some(
      div()
        .size_full()
        .min_h(px(0.))
        .flex()
        .flex_col()
        .text_size(px(11.))
        .child(header)
        .child(
          div()
            .relative()
            .flex_1()
            .min_h(px(0.))
            .overflow_hidden()
            .child(body.size_full())
            .children(target)
            .child(workspace::list_indicator(list)),
        ),
    )
  }

  fn comparison_row(&self, i: usize, at: &AtPlayhead, weak: gpui::WeakEntity<Self>) -> Option<Div> {
    let changes = self.versions.as_ref()?.changes.as_ref()?;
    let i = *changes.order.get(i)?;
    let g = changes.groups.get(i)?;
    let timed = g.before_ms.is_some() || g.after_ms.is_some();
    let here = at.includes(i, Side::A) || at.includes(i, Side::B);
    Some(
      div()
        .p_2()
        .border_b_1()
        .border_color(rgb(BORDER))
        .when(here, |row| row.bg(rgb(SELECTED)))
        .when(timed, |row| {
          row.child(self.change_times(i, at, true, weak).mb_1())
        })
        .children(
          changes.lines[g.lines.clone()]
            .iter()
            .enumerate()
            .map(|(line, text)| {
              div()
                .text_color(rgb(if line == 0 { TEXT } else { MUTED }))
                .child(text.clone())
            }),
        ),
    )
  }

  fn change_times(
    &self,
    i: usize,
    at: &AtPlayhead,
    list: bool,
    weak: gpui::WeakEntity<Self>,
  ) -> Div {
    let session = self.versions.as_ref().expect("comparison");
    let changes = session.changes.as_ref().expect("comparison change");
    let group = &changes.groups[i];
    if group.before_ms.is_none() && group.after_ms.is_none() {
      return div();
    }
    let link = |side: Side| {
      let key = match (list, side) {
        (false, Side::A) => "pair-here-a",
        (false, Side::B) => "pair-here-b",
        (true, Side::A) => "pair-change-a",
        (true, Side::B) => "pair-change-b",
      };
      let (b, target, same_time) = if let Some(time) = position(group, side) {
        let label = side.label();
        let clock = format_time(time);
        let tip = if group.is_end_key(side == Side::A) {
          format!("View the last visible frame before the end key on {label} at {clock}")
        } else {
          format!("View change on {label} at {clock} in Program")
        };
        let b = button((key, i), format!("{label}  {clock}"), at.includes(i, side))
          .text_color(rgb(side.color()))
          .role(gpui::Role::Button)
          .aria_label(tip.clone())
          .tooltip(hint(tip));
        (b, side, false)
      } else {
        // There is no corresponding occurrence on this side. Offer an
        // explicit elapsed-time comparison where both cuts have a frame.
        let time = position(group, side.other()).expect("timed change");
        let label = side.label();
        if time >= session.version(side).timeline.duration() {
          return button((key, i), format!("{label}  —"), false)
            .flex_1()
            .h(px(22.))
            .tooltip(hint(format!("{label} ends before this change")))
            .opacity(0.46)
            .cursor_default();
        }
        let tip = format!(
          "No matching interval on {label}. Compare both cuts at {} by elapsed time",
          format_time(time)
        );
        let b = button((key, i), "By time", false)
          .gap_1()
          .child(Icon::Compare.glyph(TEXT).size(px(14.)))
          .role(gpui::Role::Button)
          .aria_label(tip.clone())
          .tooltip(hint(tip));
        (b, side.other(), true)
      };
      let b = b.h(px(22.)).flex_1().px_1().text_size(px(11.));
      #[cfg(feature = "visual-tests")]
      let b = b.when(!list || i == 0, |b| {
        let name = match (same_time, list) {
          (true, true) => "pair-change-time",
          (true, false) => "pair-here-time",
          _ => key,
        };
        b.relative().child(self.measure_monitor(name))
      });
      let id = changes.id.clone();
      let weak = weak.clone();
      b.on_click(move |_, w, cx| {
        let _ = weak.update(cx, |v, cx| {
          v.drafts.error = v.locate_change(&id, i, target, same_time, cx).err();
          v.focus_player(w, cx);
          cx.notify();
        });
      })
    };
    div()
      .mt_1()
      .flex()
      .items_center()
      .gap_1()
      .child(link(Side::A))
      .child(link(Side::B))
  }
}
