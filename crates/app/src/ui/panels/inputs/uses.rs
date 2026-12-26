//! Keep an authored use addressable even when its shot has many parts.
//! The source clock selects eligible uses. Only a visit moves the cut.
use super::*;
use crate::model::{Occurrences, SourceSample, UseTarget, UseTime};
use review_core::{Occurrence, SampleWindow, ScenePart};

#[derive(Default)]
pub(in crate::ui::panels) struct UseList {
  filtered: Option<Id>,
  expanded: BTreeMap<(Id, Id), bool>,
}

impl UseList {
  fn filtered(&self, sequence: Option<&Id>) -> bool {
    self.filtered.is_some() && self.filtered.as_ref() == sequence
  }

  fn open(&self, key: &(Id, Id), uses: &Occurrences) -> bool {
    // A few layers fit beneath a single heading. Larger lists start
    // as a shot overview so the next placement stays within reach.
    self.expanded.get(key).copied().unwrap_or(uses.len() <= 4)
  }
}

struct UseRows<'a> {
  review: &'a Review,
  id: &'a Id,
  entry: &'a review_core::Entry,
  uses: &'a Occurrences,
  sample: SourceSample,
  group: Option<ScenePart<'a>>,
  scroll: InspectorScroll,
}

impl Review {
  pub(in crate::ui) fn show_uses(&mut self, matches: bool, cx: &mut Context<Self>) {
    self.panel = crate::review::Panel::Picture;
    self.show_inspector = true;
    let scroll = self.detail_scroll();
    scroll.use_list.borrow_mut().filtered = if matches {
      self.model.sequence.clone()
    } else {
      None
    };
    scroll.reveal_section("uses".into());
    cx.notify();
  }

  pub(super) fn use_details(
    &self,
    id: &Id,
    entry: &review_core::Entry,
    shown: Time,
    cx: &mut Context<Self>,
  ) -> Div {
    let m = &self.model;
    let uses = match &m.occurrences {
      Ok(uses) => uses,
      Err(err) => {
        return section()
          .child(heading(Icon::Shot, "Project uses"))
          .child(detail(err.clone()));
      }
    };
    if uses.is_empty() {
      return section()
        .child(heading(Icon::Shot, "Project uses"))
        .child(detail("No sequence uses this source."));
    }
    let sample = m.source_sample(shown);
    let scroll = self.detail_scroll();
    let filtered = scroll.use_list.borrow().filtered(m.sequence.as_ref());
    let summary = uses.summary(sample, m.sequence.as_ref());
    let title = if filtered {
      if sample.still {
        "In this sequence"
      } else {
        "At this frame"
      }
    } else {
      "Project uses"
    };
    let mut header = heading(Icon::Shot, title).child(space());
    if filtered || summary.matches > 0 && summary.matches < summary.project_uses {
      let tip = if filtered {
        "Show all project uses, including disabled and transparent parts"
      } else {
        "Show only matching shot uses in this sequence"
      };
      let filter = icon("filter-uses", Icon::Filter, tip, filtered)
        .size(px(24.))
        .on_click(cx.listener(move |v, _, _, c| {
          v.show_uses(!filtered, c);
        }));
      header = header.child(self.trace_control("filter-uses", div().flex_none().child(filter)));
    }
    let mut references = section().child(header);
    if summary.project_uses > 1 || summary.matches == 0 {
      let label = if filtered {
        summary.matching_label()
      } else if summary.project_shots > 0 {
        format!(
          "{} · {}",
          count_label(summary.project_shots, "shot"),
          count_label(summary.project_uses, "use")
        )
      } else {
        count_label(summary.project_uses, "use")
      };
      let tint = if filtered { MINT } else { TEXT };
      references = references.child(strong(label, tint, 11.));
    }
    if summary.matches < summary.project_uses {
      let reasons = summary.exclusions();
      let text = if filtered {
        format!("Hidden · {reasons}")
      } else {
        format!(
          "{} match{} · {reasons}",
          summary.matches,
          if summary.matches == 1 { "" } else { "es" }
        )
      };
      references = references.child(detail(text).text_size(px(11.)));
    }
    let group = m.part_list(id).and_then(|list| list.selected_group());
    if let Some(part) = group
      && let Some(root) = m
        .project
        .scene_parts(id)
        .ok()
        .and_then(|p| p.get(part.root))
    {
      let name = crate::model::part_name(&m.project, id, part.root);
      references = references.child(
        row()
          .gap_1()
          .flex_none()
          .child(Icon::Filter.draw(MINT, 13.))
          .child(strong(name, MINT, 11.))
          .child(txt(count_label(root.branch_range().len(), "part"), SOFT, 10.5).flex_none()),
      );
    }

    let rows = UseRows {
      review: self,
      id,
      entry,
      uses,
      sample,
      group,
      scroll: scroll.clone(),
    };
    for indices in &uses.groups {
      references = rows.placement(references, indices, filtered, cx);
    }
    scroll.section("uses".into(), references)
  }
}

impl UseRows<'_> {
  fn matches(&self, i: usize) -> bool {
    self
      .sample
      .matches_shot(&self.uses.items[i], self.review.model.sequence.as_ref())
  }

  fn placement(
    &self,
    mut out: Div,
    indices: &[usize],
    filtered: bool,
    cx: &mut Context<Review>,
  ) -> Div {
    let mut visible = indices
      .iter()
      .copied()
      .filter(|&i| !filtered || self.matches(i));
    let Some(first) = visible.next() else {
      return out;
    };
    if indices.len() == 1 || filtered && visible.clone().next().is_none() {
      return self.line(out, first, false, cx);
    }
    let v = self.review;
    let m = &v.model;
    let anchor = indices[0];
    let item = &self.uses.items[anchor];
    let route = &item.route;
    let key = (route.sequence.clone(), route.placement.clone());
    let open = self.scroll.use_list.borrow().open(&key, self.uses);
    let matched = indices.iter().copied().find(|&i| self.matches(i));
    let chosen = matched.unwrap_or(first);
    let at = m.use_target(&self.uses.items[chosen], self.sample).at;
    let position = m.project.shot_position(&route.sequence, &route.placement);
    let title = position.map_or_else(
      || route.placement.to_string(),
      |i| format!("Shot {:02}", i + 1),
    );
    let label = route
      .shot
      .as_ref()
      .map_or_else(|| route.placement.to_string(), |shot| m.label(shot));
    let sequence = m.label(&route.sequence);
    let action = if open { "Collapse" } else { "Expand" };
    let count = if filtered {
      1 + visible.clone().count()
    } else {
      indices.len()
    };
    let n = count_label(count, "use");
    let hint = format!("{action} {n} · {sequence} · {title} · {label}");
    let handle = self.scroll.clone();
    let control = format!("use-group-{anchor}");
    let id = SharedString::from(control.clone());
    let thumb = v.sample_thumbnail(&route.sequence, at, 52., 30.);
    let thumb = if anchor == 0 {
      v.trace_control("first-use", div().flex_none().child(thumb))
    } else {
      thumb
    };
    let tint = if matched.is_some() { MINT } else { SOFT };
    let head = clickable(id, hint)
      .gap_1()
      .py(px(6.))
      .w_full()
      .flex_none()
      .hover(|s| s.bg(rgb(HOVER)))
      .child(if open { Icon::Down } else { Icon::Arrow }.draw(SOFT, 13.))
      .child(thumb)
      .child(
        column()
          .flex_1()
          .child(
            row()
              .gap_1()
              .child(strong(title, tint, 11.).flex_none())
              .child(txt(sequence, SOFT, 10.5))
              .child(space())
              .child(txt(n, BLUE, 11.).flex_none()),
          )
          .child(strong(label, TEXT, 11.5)),
      )
      .on_click(cx.listener(move |_, _, _, c| {
        handle
          .use_list
          .borrow_mut()
          .expanded
          .insert(key.clone(), !open);
        c.notify();
      }));
    let head = v.trace_control(control, row().w_full().flex_none().child(head));
    out = out.child(head);
    if open {
      for index in std::iter::once(first).chain(visible) {
        out = self.line(out, index, true, cx);
      }
    }
    out
  }

  fn name(&self, usage: &Occurrence) -> String {
    let m = &self.review.model;
    let id = self.id;
    let name = if let (Some(pass), Some(owner)) = (&usage.grade, &usage.post) {
      format!("{} · {pass}", m.label(owner))
    } else {
      match (&usage.shot, &usage.post) {
        (Some(shot), Some(_)) => format!("{} · Overlay", m.label(shot)),
        (Some(shot), None) if shot == id => usage.placement.to_string(),
        (Some(shot), None) => m.label(shot),
        (None, Some(_)) => format!("Overlay · {}", usage.placement),
        _ => format!("Audio · {}", usage.placement),
      }
    };
    if let Some(binding) = &usage.binding {
      format!("{binding} · {name}")
    } else {
      name
    }
  }

  fn picture(&self, i: usize, at: Time) -> Div {
    let v = self.review;
    let usage = &self.uses.items[i].route;
    let thumb = match &usage.shot {
      _ if self.sample.still || usage.binding.is_some() || !usage.clocks.is_empty() => {
        v.sample_thumbnail(&usage.sequence, at, 52., 30.)
      }
      Some(id) => v.inspector_thumbnail(id, 52., 30.),
      None if usage.post.is_some() => v.inspector_thumbnail(self.id, 52., 30.),
      None => row()
        .w(px(52.))
        .h(px(30.))
        .justify_center()
        .bg(rgb(0x212f45))
        .rounded(px(4.))
        .child(Icon::Music.draw(BLUE, 17.)),
    };
    if i == 0 {
      v.trace_control("first-use", div().flex_none().child(thumb))
    } else {
      thumb
    }
  }

  fn scene_buttons(&self, i: usize, target: &UseTarget, cx: &mut Context<Review>) -> Div {
    let v = self.review;
    let m = &v.model;
    let id = self.id;
    let entry = self.entry;
    let group = self.group;
    let usage = &self.uses.items[i].route;
    let destination = m.label(&target.sequence);
    let title = format!(
      "Show {} layers in {destination} · {}",
      entry.name,
      seconds(target.at)
    );
    let pin = |branch: Option<&Id>| {
      let direct = usage
        .shot
        .as_ref()
        .and_then(|shot| m.project.shot(shot).ok())
        .is_some_and(|shot| shot.source == *id);
      Action::Visit {
        sequence: target.sequence.clone(),
        at: target.at,
        placement: target.placement.clone(),
        layer: if direct && branch.is_some() {
          group.map(|part| part.layer.clone())
        } else {
          target.layer.clone()
        },
        grade: None,
        scene_lanes: Some(id.clone()),
        scene_branch: branch.cloned(),
      }
    };
    let scene = button(cx, ("pin-use", i), Icon::Layers, title, false, pin(None));
    let mut pins = column()
      .flex_none()
      .child(v.trace_control(format!("pin-use-{i}"), div().flex_none().child(scene)));
    if let Some(part) = group {
      let name = crate::model::part_name(&m.project, id, part.root);
      let tip = format!(
        "Show only the parts of {name} in {destination} · {}",
        seconds(target.at)
      );
      let group = button(
        cx,
        ("group-use", i),
        Icon::Filter,
        tip,
        false,
        pin(Some(part.root)),
      );
      pins = pins.child(v.trace_control(format!("group-use-{i}"), div().flex_none().child(group)));
    }
    pins
  }

  fn input_range(&self, i: usize, window: SampleWindow, cx: &mut Context<Review>) -> Div {
    let v = self.review;
    let usage = &self.uses.items[i].route;
    let start = elapsed(window.start);
    let end = elapsed(window.end);
    let (text, help) = if window.start == window.end {
      (
        format!("Hold {start}"),
        format!("Show held source frame at {start}"),
      )
    } else {
      let until = if window.includes_end {
        "through"
      } else {
        "until"
      };
      (
        format!("{start} – {end}"),
        format!("Show source range from {start} {until} {end}"),
      )
    };
    let color = if usage.enabled && v.model.sequence.as_ref() == Some(&usage.sequence) {
      MINT
    } else {
      SOFT
    };
    let mark = clickable(("use-start", i), help)
      .w_full()
      .h(px(23.))
      .gap_1()
      .px_1()
      .rounded(px(4.))
      .hover(|b| b.bg(rgb(HOVER)))
      .child(Icon::Clock.draw(color, 12.))
      .child(mono(text, color, 10.))
      .on_click(cx.listener(move |v, _, w, c| v.apply(Action::seek(window.start), w, c)));
    v.trace_control(
      format!("used-input-{i}"),
      div().w_full().flex_none().child(mark),
    )
  }

  fn line(&self, mut out: Div, i: usize, nested: bool, cx: &mut Context<Review>) -> Div {
    let v = self.review;
    let m = &v.model;
    let item = &self.uses.items[i];
    let usage = &item.route;
    let target = m.use_target(item, self.sample);
    let at = target.at;
    let (time, detail) = target.timing.caption();
    let destination = m.label(&usage.sequence);
    let parts = PartPath::new(&m.project, &usage.layer_owners, &usage.layers);
    let route = parts.full();
    let name = self.name(usage);
    let thumb = (!nested).then(|| self.picture(i, at));
    let action = target.visit();
    let matched = self.matches(i);
    let shot_number = usage
      .shot
      .as_ref()
      .and_then(|_| m.project.shot_position(&usage.sequence, &usage.placement));
    let number = shot_number.map(|index| format!("Shot {:02}", index + 1));
    let title = number
      .as_ref()
      .map_or_else(|| name.clone(), |n| format!("{n} · {name}"));
    let clock = seconds(at);
    let mut tip = format!("Go to {destination} · {title} at {clock} · {detail}");
    if !route.is_empty() {
      tip.push_str(&format!(" · {route}"));
    }
    let tint = if matched
      || matches!(
        target.timing,
        UseTime::Here | UseTime::Match | UseTime::Active
      ) {
      MINT
    } else {
      SOFT
    };
    let link = clickable(("use", i), tip)
      .min_w_0()
      .flex_1()
      .py(px(5.))
      .gap_2()
      .hover(|s| s.bg(rgb(HOVER)))
      .when_some(thumb, |el, t| el.child(t))
      .child(
        column()
          .flex_1()
          .when(!nested, |col| {
            col.child(
              row()
                .gap_1()
                .when_some(number, |r, label| {
                  r.child(strong(label, if matched { MINT } else { SOFT }, 11.).flex_none())
                })
                .child(Icon::Video.draw(DIM, 11.))
                .child(txt(destination, SOFT, 11.)),
            )
          })
          .when(
            !nested || route.is_empty() || usage.binding.is_some() || usage.grade.is_some(),
            |col| col.child(strong(name, TEXT, 12.)),
          )
          .when(!route.is_empty(), |c| {
            c.child(parts.line(
              if nested { TEXT } else { SOFT },
              if nested { 11.5 } else { 10.5 },
            ))
          })
          .child(
            row()
              .gap_1()
              .child(mono(clock, tint, 10.5).flex_none())
              .child(txt(time, tint, 10.5)),
          ),
      )
      .child(Icon::Arrow.draw(SOFT, 14.))
      .on_click(cx.listener(move |v, _, w, c| v.apply(action.clone(), w, c)));
    let link = v.trace_control(format!("occurrence-{i}"), row().flex_1().child(link));
    let mut line = row().w_full().when(nested, |el| el.pl(px(19.))).child(link);
    if self
      .entry
      .object
      .stage()
      .is_some_and(|s| !s.layers.is_empty())
    {
      line = line.child(self.scene_buttons(i, &target, cx));
    }
    out = out.child(line.flex_none());
    if let Some(window) = item.input_window {
      out = out.child(self.input_range(i, window, cx));
    }
    out
  }
}

impl UseTime {
  fn caption(self) -> (&'static str, &'static str) {
    match self {
      UseTime::Here => ("Here", "Parked time"),
      UseTime::Match => ("Match", "Matching source frame"),
      UseTime::Middle => ("Middle", "Middle of this still"),
      UseTime::Active => ("α>0", "Positive layer opacity at this frame"),
      UseTime::Zero => (
        "Transparent",
        "Zero layer opacity throughout this placement",
      ),
      UseTime::Unresolved => ("α?", "Incomplete opacity search"),
      UseTime::Start => ("Start", "Start of this use"),
      UseTime::Disabled => ("Disabled", "Disabled in the edit"),
    }
  }
}
