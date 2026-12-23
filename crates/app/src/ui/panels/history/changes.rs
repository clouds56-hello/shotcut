mod details;
mod locations;
mod optics;
mod shots;
use super::*;
use crate::versions::{self, Write};
use review_core::{Address, ChangeSource, ComponentChange, Part, Side};
use review_store::RebaseTarget;

fn item_label(at: &Address) -> String {
  if let Some(item) = &at.item {
    format!("{} · {item}", at.part.label())
  } else {
    at.part.label().to_owned()
  }
}

fn change_icon(part: Part) -> Icon {
  match part {
    Part::Camera | Part::SuggestedCamera | Part::Lens | Part::Tracking => Icon::Camera,
    Part::Sound
    | Part::SoundInput
    | Part::AudioOrder
    | Part::Gain
    | Part::Balance
    | Part::Envelope => Icon::Music,
    Part::Animation
    | Part::Rig
    | Part::LayerControls
    | Part::Mesh
    | Part::Motion
    | Part::Transform => Icon::Animation,
    Part::Environment | Part::Light | Part::LightOrder => Icon::Light,
    Part::Style | Part::TitleText => Icon::Title,
    Part::Layer
    | Part::LayerName
    | Part::LayerInput
    | Part::LayerOrder
    | Part::Material
    | Part::BlendSpace
    | Part::Blend
    | Part::Opacity
    | Part::Visibility => Icon::Layers,
    Part::Grade => Icon::Color,
    Part::Post | Part::Transition => Icon::Blend,
    Part::Media => Icon::Video,
    Part::TimeMap => Icon::Clock,
    Part::Geometry => Icon::Scene,
    _ => Icon::Shot,
  }
}

fn badge(c: &ComponentChange, updating: bool) -> (&'static str, u32, u32) {
  if !updating {
    return if c.working.is_none() {
      ("Removed", RED, 0x482c30)
    } else if c.base.is_none() {
      ("Added", MINT, SELECTED)
    } else {
      ("Changed", SOFT, RAISED)
    };
  }
  match (c.source, c.choice) {
    (ChangeSource::Conflict, None) => ("Choose", AMBER, 0x4a3521),
    (ChangeSource::Conflict, Some(Side::Working)) => ("Working ✓", MINT, SELECTED),
    (ChangeSource::Conflict, Some(Side::Published)) => ("Published ✓", BLUE, 0x283650),
    (ChangeSource::Working, _) => ("Working", MINT, SELECTED),
    (ChangeSource::Published, _) => ("Published", BLUE, 0x283650),
    (ChangeSource::Both, _) => ("Both", SOFT, RAISED),
  }
}

fn summary(value: Option<&String>) -> String {
  match value {
    None => "Absent".into(),
    Some(text) if text.trim().is_empty() => "Empty".into(),
    Some(text) => text.clone(),
  }
}

impl Review {
  pub(in crate::ui::panels) fn history_key(&self) -> SharedString {
    if let Some(at) = &self.versions.focus {
      return SharedString::from(format!("change-{}-{:?}-{:?}", at.object, at.item, at.part));
    }
    if self.versions.proposal.is_some() {
      "update-scroll".into()
    } else if let Some(id) = self.versions.filtered_placement(&self.model) {
      format!("compare-placement-{id}").into()
    } else if let Some(id) = self.versions.scoped_sequence(&self.model) {
      format!("compare-sequence-{id}").into()
    } else if self.model.reference.is_some() {
      "compare-scroll".into()
    } else {
      "history-scroll".into()
    }
  }

  pub(super) fn history_step(&self, op: Write, cx: &mut Context<Self>) -> Stateful<Div> {
    let status = &self.model.status;
    let (key, symbol, available, title) = match op {
      Write::Undo => (
        "history-undo",
        Icon::Undo,
        status.can_undo,
        "Undo last working change    ⌘Z",
      ),
      Write::Redo => (
        "history-redo",
        Icon::Redo,
        status.can_redo,
        "Redo working change    ⇧⌘Z",
      ),
      Write::Update => unreachable!(),
    };
    let token = status.token;
    let enabled = available && !self.versions.busy() && self.versions.proposal.is_none();
    clickable(key, title)
      .size(px(24.))
      .justify_center()
      .rounded(px(5.))
      .flex_none()
      .child(self.trace_control(
        key,
        row().child(symbol.draw(if available { TEXT } else { DIM }, 15.)),
      ))
      .when(!enabled, |el| el.opacity(0.42).cursor_default())
      .when(enabled, |el| {
        el.hover(|s| s.bg(rgb(HOVER)))
          .on_click(cx.listener(move |v, _, _, c| v.working_action(op, token, c)))
      })
  }

  pub(super) fn history_feedback(&self) -> Option<Div> {
    let v = &self.versions;
    let (text, color) = if let Some(error) = v.error.as_ref() {
      (error.clone(), AMBER)
    } else if v.busy() {
      (
        if v.writing.is_some() {
          "Saving working file…"
        } else {
          "Reading snapshots…"
        }
        .to_owned(),
        SOFT,
      )
    } else {
      (v.notice.clone()?, MINT)
    };
    Some(section().child(detail(text).text_color(rgb(color))))
  }

  pub(super) fn update_invites(&self, only_reference: bool, cx: &mut Context<Self>) -> Vec<Div> {
    let Some(info) = &self.model.info else {
      return vec![];
    };
    let status = &self.model.status;
    versions::updates(info, status.base)
      .into_iter()
      .enumerate()
      .filter_map(|(i, (branch, head, count))| {
        if only_reference && self.model.reference.as_ref().and_then(|r| r.revision()) != Some(head)
        {
          return None;
        }
        let hint = if count == 1 {
          "1 revision ahead".to_owned()
        } else {
          format!("{count} revisions ahead")
        };
        let name = branch.to_string();
        let action = Action::ReviewUpdate {
          target: RebaseTarget {
            token: status.token,
            branch,
            head,
          },
        };
        let label = strong("Review update", MINT, 12.);
        let label = if i == 0 {
          self.trace_control("review-update", label)
        } else {
          label
        };
        Some(
          section()
            .child(
              row()
                .gap_2()
                .child(txt(name.clone(), TEXT, 12.))
                .child(space())
                .child(txt(hint, SOFT, 11.)),
            )
            .child(
              clickable(
                ("review-update", i),
                format!("Compare working changes with {name} before updating"),
              )
              .w_full()
              .rounded(px(5.))
              .h(px(30.))
              .mt_1()
              .px_2()
              .gap_2()
              .bg(rgb(SELECTED))
              .child(Icon::Merge.draw(MINT, 16.))
              .child(label)
              .child(space())
              .child(Icon::Arrow.draw(MINT, 14.))
              .when(self.versions.busy(), |s| s.cursor_default().opacity(0.45))
              .when(!self.versions.busy(), |s| {
                s.hover(|b| b.bg(rgb(HOVER)))
                  .on_click(cx.listener(move |v, _, w, c| v.apply(action.clone(), w, c)))
              }),
            ),
        )
      })
      .collect()
  }

  fn comparison_header(&self, cx: &mut Context<Self>) -> Div {
    let v = &self.versions;
    let update = v.proposal.as_ref();
    let mut panel = section().gap_1().child(
      row()
        .gap_1()
        .child(
          button(
            cx,
            "return-history",
            Icon::Back,
            if update.is_some() {
              "Leave update review    Esc"
            } else {
              "End comparison    Esc"
            },
            false,
            Action::Compare { revision: None },
          )
          .size(px(24.)),
        )
        .child(strong(
          if let Some(u) = update {
            format!("Update · {}", u.target.branch)
          } else {
            "A/B changes".to_owned()
          },
          TEXT,
          13.,
        ))
        .child(space())
        .when(v.available_sequence(&self.model).is_none(), |head| {
          head.child(card(v.changes().len().to_string(), SOFT, RAISED))
        })
        .children(self.shot_filter_button(cx)),
    );
    let Some(u) = update else {
      if let Some(ReferenceSource::Delivery {
        sequence,
        base,
        created_ms,
        ..
      }) = self.model.reference.as_ref().map(|r| &r.source)
      {
        return panel.child(self.export_reference(sequence, *base, *created_ms, cx));
      }
      if let Some(ReferenceSource::Thread { id, point, .. }) =
        self.model.reference.as_ref().map(|r| &r.source)
      {
        let thread = *id;
        let target = clickable("history-thread", "Return to the discussion behind A")
          .h(px(29.))
          .w_full()
          .gap_1()
          .px_2()
          .rounded(px(5.))
          .bg(rgb(RAISED))
          .hover(|el| el.bg(rgb(HOVER)))
          .child(Icon::Comment.draw(MINT, 15.))
          .child(strong("View comment", TEXT, 12.))
          .child(space())
          .child(mono(elapsed(point.at), SOFT, 11.))
          .on_click(
            cx.listener(move |v, _, w, c| v.apply(Action::ShowThread { id: thread }, w, c)),
          );
        return panel
          .child(detail(
            "A is the saved cut from this discussion. B follows the working file.",
          ))
          .child(self.trace_control("history-thread", div().flex_none().child(target)));
      }
      if let Some(ReferenceSource::Working { status, .. }) =
        self.model.reference.as_ref().map(|r| &r.source)
        && !self
          .alternatives
          .files
          .iter()
          .any(|a| a.status.token == status.token)
        && !self.alternatives.busy()
      {
        panel = panel.child(
          detail("A is an earlier snapshot. B follows the live file.").text_color(rgb(BLUE)),
        );
      } else {
        panel = panel.child(detail("A is fixed. B follows the live file."));
      }
      return panel;
    };
    panel = panel.child(
      row()
        .gap_1()
        .child(txt(
          self.model.revision_name(self.model.status.base),
          SOFT,
          12.,
        ))
        .child(Icon::Arrow.draw(DIM, 13.))
        .child(strong(self.model.revision_name(u.target.head), TEXT, 12.)),
    );
    if let Some(stale) = v.stale(&self.model) {
      return panel.child(detail(stale).text_color(rgb(AMBER))).child(
        clickable(
          "reload-update",
          "Check the latest pair and clear previous choices",
        )
        .gap_2()
        .w_full()
        .h(px(28.))
        .px_2()
        .rounded(px(5.))
        .bg(rgb(RAISED))
        .child(Icon::Refresh.draw(MINT, 15.))
        .child(self.trace_control("reload-update", strong("Review latest", MINT, 12.)))
        .hover(|s| s.bg(rgb(HOVER)))
        .on_click(cx.listener(|v, _, w, c| v.apply(Action::ReloadUpdate {}, w, c))),
      );
    }
    if u.unresolved > 0 {
      return panel.child(
        detail(format!(
          "{} to resolve · Choose which edits to keep.",
          u.unresolved
        ))
        .text_color(rgb(AMBER)),
      );
    }
    if let Some(problem) = &u.problem {
      return panel
        .child(detail("Combined edit unavailable").text_color(rgb(RED)))
        .child(detail(problem.clone()))
        .child(detail(
          "Fix the dependency or publish this cut on a separate branch.",
        ));
    }
    let mut toggle = row().gap_1().child(strong("A", BLUE, 12.).mr_1());
    for (enabled, name) in [(false, "Published"), (true, "Combined")] {
      let active = u.show_combined == enabled;
      let label = strong(name, if active { BLUE } else { SOFT }, 11.);
      let id = if enabled {
        "show-combined"
      } else {
        "show-published"
      };
      toggle = toggle.child(
        clickable(id, format!("Show {name} on A"))
          .flex_1()
          .justify_center()
          .h(px(26.))
          .rounded(px(5.))
          .bg(rgb(if active { 0x283650 } else { RAISED }))
          .hover(|s| s.bg(rgb(HOVER)))
          .child(self.trace_control(id, label))
          .on_click(cx.listener(move |v, _, w, c| v.apply(Action::ShowCombined { enabled }, w, c))),
      );
    }
    let token = u.target.token;
    let ready = u.show_combined && !v.busy();
    let apply = clickable(
      "apply-update",
      "Update this working file without publishing. Undo is available.",
    )
    .h(px(30.))
    .gap_2()
    .justify_center()
    .w_full()
    .bg(rgb(SELECTED))
    .rounded(px(5.))
    .child(Icon::Check.draw(MINT, 16.))
    .child(self.trace_control("apply-update", strong("Update working file", MINT, 12.)))
    .when(!ready, |s| s.opacity(0.45).cursor_default())
    .when(ready, |s| {
      s.hover(|b| b.bg(rgb(HOVER)))
        .on_click(cx.listener(move |v, _, _, c| v.working_action(Write::Update, token, c)))
    });
    panel.child(toggle).child(apply).child(txt(
      if ready {
        "Undo available · Keeps the branch intact"
      } else {
        "Inspect Combined before updating"
      },
      SOFT,
      11.,
    ))
  }

  fn change_name(&self, at: &Address) -> String {
    let id = &at.object;
    let m = &self.model;
    m.project
      .get(id)
      .ok()
      .or_else(|| m.reference.as_ref()?.project.get(id).ok())
      .or_else(|| self.versions.proposal.as_ref()?.published.get(id).ok())
      .map_or_else(|| id.to_string(), |e| e.name.clone())
  }

  fn scope_picker(&self, cx: &mut Context<Self>) -> Option<Div> {
    use versions::ChangeScope;
    let state = &self.versions;
    let m = &self.model;
    let id = state.available_sequence(m)?;
    let name = m.sequence_project().get(id).ok()?.name.clone();
    let selected = state.scoped_sequence(m).is_some();
    let mut picker = row()
      .w_full()
      .px_2()
      .py_1()
      .gap_1()
      .flex_none()
      .border_b_1()
      .border_color(rgb(EDGE));
    for (scope, key, symbol, title, count, hint, on) in [
      (
        ChangeScope::Sequence,
        "changes-sequence",
        Icon::Video,
        name.clone(),
        state.sequence_count(m),
        format!("Changes to {name} and its inputs in either version"),
        selected,
      ),
      (
        ChangeScope::Project,
        "changes-project",
        Icon::Hierarchy,
        "All".to_owned(),
        state.changes().len(),
        "All project changes, including unused material".to_owned(),
        !selected,
      ),
    ] {
      let on = on && state.filtered_placement(m).is_none();
      let color = if on { MINT } else { SOFT };
      let cell = clickable(key, hint)
        .min_w_0()
        .w_full()
        .h(px(25.))
        .px(px(6.))
        .gap_1()
        .rounded(px(5.))
        .when(on, |b| b.bg(rgb(SELECTED)))
        .hover(|b| b.bg(rgb(HOVER)))
        .child(symbol.draw(color, 13.))
        .child(strong(title, color, 11.))
        .child(space())
        .child(mono(count.to_string(), color, 10.5).flex_none())
        .on_click(cx.listener(move |v, _, w, c| v.apply(Action::ChangeScope { scope }, w, c)));
      let slot = div()
        .min_w_0()
        .when(scope == ChangeScope::Sequence, |s| s.flex_1())
        .when(scope == ChangeScope::Project, |s| s.flex_none().w(px(79.)));
      picker = picker.child(self.trace_control(key, slot.child(cell)));
    }
    Some(picker)
  }

  /// Keep the selected placement's identity next to its cue. The change
  /// address itself still belongs to the sequence in both snapshots.
  fn placement_label(&self, at: &Address) -> Option<(String, String)> {
    if !matches!(
      at.part,
      Part::Placement | Part::PlacementSource | Part::Transition
    ) || self.versions.scoped_sequence(&self.model) != Some(&at.object)
    {
      return None;
    }
    let placement = at.item.as_ref()?;
    let earlier = self.model.reference.as_ref()?;
    for project in [&self.model.project, &earlier.project] {
      if let Ok(cut) = project.placement(&at.object, placement) {
        let name = project.get(&cut.shot).ok()?.name.clone();
        return Some((
          name,
          format!("{} · {}", elapsed(cut.span.start), at.part.label()),
        ));
      }
    }
    None
  }

  fn change_row(
    &self,
    index: usize,
    change: &ComponentChange,
    cx: &mut Context<Self>,
  ) -> Stateful<Div> {
    let at = change.at.clone();
    let (name, component) = self
      .placement_label(&at)
      .unwrap_or_else(|| (self.change_name(&at), item_label(&at)));
    let (text, color, bg) = badge(change, self.versions.proposal.is_some());
    let label = strong(name.clone(), TEXT, 12.);
    let label = if index == 0 {
      self.trace_control("first-change", label)
    } else {
      label
    };
    clickable(("change", index), format!("Inspect {name} · {component}"))
      .w_full()
      .px_3()
      .py_2()
      .gap_2()
      .border_b_1()
      .border_color(rgb(EDGE))
      .hover(|s| s.bg(rgb(HOVER)))
      .child(change_icon(at.part).draw(SOFT, 15.))
      .child(
        column()
          .flex_1()
          .gap_1()
          .child(label)
          .child(txt(component, SOFT, 11.)),
      )
      .child(card(text, color, bg))
      .on_click(cx.listener(move |v, _, w, c| {
        v.apply(
          Action::InspectChange {
            at: Some(at.clone()),
          },
          w,
          c,
        )
      }))
  }

  pub(in crate::ui::panels) fn changes_panel(&self, cx: &mut Context<Self>) -> Stateful<Div> {
    let state = &self.versions;
    let scroll = |body| {
      column()
        .flex_1()
        .id(self.history_key())
        .overflow_y_scroll()
        .child(body)
    };
    let rows = state.change_list(&self.model);
    if let Some(at) = &state.focus
      && let Some(index) = rows.iter().position(|c| c.at == *at)
    {
      return scroll(self.change_details(index, cx));
    }
    let mut body = column()
      .flex_none()
      .child(self.comparison_header(cx))
      .children(self.history_feedback());
    if state.proposal.is_none() {
      body = body.children(self.update_invites(true, cx));
    }
    if state.comparing() {
      return scroll(body.child(section().child(detail("Comparing snapshots…"))));
    }
    if state.changes().is_empty() {
      if state.error.is_none() {
        body = body.child(section().child(detail(if state.proposal.is_some() {
          "Identical content · Only the base will change."
        } else {
          "Both snapshots have identical content."
        })));
      }
      return scroll(body);
    }
    if state.proposal.is_some() {
      for (i, c) in rows.iter().enumerate() {
        body = body.child(self.change_row(i, c, cx));
      }
      return scroll(body);
    }
    // A live comparison may cover many films and hundreds of rows.
    // Keep the scope reachable and build only the visible part of the list.
    let panel = column()
      .id("comparison-panel")
      .flex_1()
      .child(
        column()
          .flex_none()
          .max_h(gpui::relative(0.54))
          .id("comparison-header")
          .overflow_y_scroll()
          .child(body),
      )
      .children(self.scope_picker(cx))
      .children(self.compared_shots(cx));
    if rows.len() == 0 {
      if state.finding_shots() && state.filtered_placement(&self.model).is_some() {
        return panel.child(section().child(detail("Finding shot changes…")));
      }
      return panel.child(section().child(detail("No changes to this sequence or its inputs.")));
    }
    let list = gpui::uniform_list(
      self.history_key(),
      rows.len(),
      cx.processor(move |v, range: std::ops::Range<usize>, _, c| {
        let current = v.versions.change_list(&v.model);
        range
          .take_while(|&i| i < current.len())
          .map(|i| v.change_row(i, &current[i], c))
          .collect::<Vec<_>>()
      }),
    )
    .track_scroll(&state.change_scroll)
    .size_full();
    panel.child(div().flex_1().min_h_0().child(list))
  }
}
