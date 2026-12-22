//! Keep the destination visible next to the component scope. A reviewer
//! can start on an unrelated frame and find the affected picture.
use super::*;
use crate::library::ShotSide;

impl Review {
  pub(in crate::ui::panels) fn changed_shot_link(
    &self,
    key: impl Into<ElementId>,
    tip: String,
    placement: &Id,
    side: ShotSide,
    cx: &mut Context<Self>,
  ) -> Stateful<Div> {
    let sequence = self.model.sequence.clone();
    let placement = placement.clone();
    clickable(key, tip).on_click(cx.listener(move |v, _, w, c| {
      // An edit can arrive between painting the button and releasing it.
      if let Some(sequence) = &sequence
        && v
          .versions
          .shot_target(&v.model, sequence, &placement, Some(side))
          .is_ok()
      {
        v.apply(
          Action::VisitChangedShot {
            sequence: sequence.clone(),
            placement: placement.clone(),
            side: Some(side),
          },
          w,
          c,
        )
      }
    }))
  }

  fn shot_link(
    &self,
    link: &versions::ShotLink<'_>,
    key: &'static str,
    step: Option<(Icon, &'static str)>,
    cx: &mut Context<Self>,
  ) -> Div {
    let m = &self.model;
    let source = link.source;
    let earlier = source == ShotSide::A;
    let project = if earlier {
      m.reference.as_ref().map(|a| &a.project)
    } else {
      Some(&m.project)
    };
    let title = project
      .and_then(|p| p.get(&link.side.shot).ok())
      .map_or(link.side.shot.as_str(), |e| e.name.as_str());
    let number = link.side.number;
    let name = timeline::shot_caption(title, m.sequence.as_ref(), number);
    let label = step.map_or("Go to affected shot", |(_, name)| name);
    let tip = format!(
      "{label}    {} {number:02} · {name}    {} · {}",
      source.named(),
      elapsed(link.at),
      count_label(link.row.components.len(), "change")
    );
    let target = self
      .changed_shot_link(key, tip, &link.row.placement, source, cx)
      .h(px(26.))
      .w_full()
      .rounded(px(5.))
      .gap_1()
      .hover(|v| v.bg(rgb(HOVER)));
    let slot = if let Some((icon, _)) = step {
      let color = match icon {
        Icon::Locate if !link.active => AMBER,
        Icon::Locate if earlier => BLUE,
        Icon::Locate => MINT,
        _ => SOFT,
      };
      div()
        .flex_none()
        .w(px(23.))
        .child(target.justify_center().child(icon.draw(color, 14.)))
    } else {
      let tint = if earlier { BLUE } else { MINT };
      div().min_w_0().flex_1().child(
        target
          .px(px(5.))
          .when(link.active, |el| el.bg(rgb(SELECTED)))
          .child(mono(format!("{} {number:02}", source.named()), tint, 11.).flex_none())
          .child(strong(name.to_owned(), TEXT, 11.).flex_1())
          .child(Icon::Locate.draw(if link.active { tint } else { AMBER }, 14.)),
      )
    };
    self.trace_control(key, slot)
  }

  pub(super) fn pinned_shot_button(&self, cx: &mut Context<Self>) -> Option<Div> {
    let m = &self.model;
    let pin = self.versions.filtered_placement(m)?;
    let target = self.versions.shot_cursor(m)?.target;
    if &target.row.placement != pin {
      return None;
    }
    Some(self.shot_link(
      &target,
      "changed-shot",
      Some((Icon::Locate, "Return to pinned shot")),
      cx,
    ))
  }

  pub(super) fn shot_filter_button(&self, cx: &mut Context<Self>) -> Option<Div> {
    let m = &self.model;
    let sequence = m.sequence.clone()?;
    let pin = self.versions.filtered_placement(m);
    let link = self.versions.shot_cursor(m)?.target;
    let key = "filter-shot-changes";
    let count = link.row.components.len();
    let number = link.side.number;
    let who = format!("{} {number:02}", link.source.named());
    let narrowed = pin.is_some();
    let title = if narrowed {
      format!("Clear picture filter for shot {who}")
    } else {
      format!(
        "Only show picture changes for shot {who}    {}",
        count_label(count, "change")
      )
    };
    let placement = (!narrowed).then(|| link.row.placement.clone());
    let target = clickable(key, title)
      .h(px(24.))
      .px(px(5.))
      .rounded(px(5.))
      .gap_1()
      .when(narrowed, |b| b.bg(rgb(SELECTED)))
      .hover(|b| b.bg(rgb(HOVER)))
      .child(Icon::Filter.draw(if narrowed { MINT } else { SOFT }, 14.))
      .child(mono(
        if narrowed { count.to_string() } else { who },
        if narrowed { MINT } else { SOFT },
        10.5,
      ))
      .on_click(cx.listener(move |v, _, w, c| {
        if Some(&sequence) != v.model.sequence.as_ref()
          || placement.as_ref().is_some_and(|id| {
            v.versions
              .shot_target(&v.model, &sequence, id, None)
              .is_err()
          })
        {
          return;
        }
        v.apply(
          Action::FilterShotChanges {
            sequence: sequence.clone(),
            placement: placement.clone(),
          },
          w,
          c,
        )
      }));
    Some(self.trace_control(key, div().flex_none().child(target)))
  }

  pub(super) fn compared_shots(&self, cx: &mut Context<Self>) -> Option<Div> {
    let m = &self.model;
    self.versions.available_sequence(m)?;
    if m.preview_pair() || self.versions.sequence_count(m) == 0 {
      return None;
    }
    let bar = row()
      .w_full()
      .h(px(32.))
      .flex_none()
      .px(px(8.))
      .gap(px(3.))
      .border_b_1()
      .border_color(rgb(EDGE))
      .child(Icon::Shot.draw(AMBER, 14.));
    let Some(cursor) = self.versions.shot_cursor(m) else {
      if let Some(error) = self.versions.shot_error(m) {
        return Some(bar.child(icons::hinted(
          txt("Shot list unavailable", AMBER, 11.),
          "shot-list-error",
          error.to_owned(),
        )));
      }
      let label = if self.versions.finding_shots() {
        "Finding shots…"
      } else {
        "No picture edits in shots"
      };
      return Some(bar.child(txt(label, SOFT, 11.)));
    };
    Some(
      bar
        .child(icons::hinted(
          strong(count_label(cursor.count, "shot"), AMBER, 11.).flex_none(),
          "changed-shot-count",
          "Shots with picture edits in this sequence. Names, notes and sound stay in the list below.".to_owned()
        ))
        .when_some(cursor.previous.as_ref(), |row, link| {
          row.child(self.shot_link(
            link,
            "previous-changed-shot",
            Some((Icon::Prev, "Previous affected shot")),
            cx,
          ))
        })
        .child(self.shot_link(&cursor.target, "changed-shot", None, cx))
        .when_some(cursor.next.as_ref(), |row, link| {
          row.child(self.shot_link(
            link,
            "next-changed-shot",
            Some((Icon::Next, "Next affected shot")),
            cx,
          ))
        }),
    )
  }
}
