use super::*;

/// A dissolve is clearest in the middle. Its hard-cut counterpart
/// starts at the incoming placement's exact boundary.
fn anchor(
  project: &review_core::Project,
  part: Part,
  usage: &review_core::Occurrence,
  span: review_core::Span,
) -> Time {
  if part == Part::Transition
    && project
      .placement(&usage.sequence, &usage.placement)
      .is_ok_and(|cut| cut.transition.is_none())
  {
    return span.start;
  }
  span
    .duration
    .portion(1, 2)
    .and_then(|delta| span.start.plus(delta))
    .unwrap_or(span.start)
}

impl Review {
  pub(super) fn destinations(&self, c: &ComponentChange, cx: &mut Context<Self>) -> Div {
    let state = &self.versions;
    let mut locations = section().child(heading(Icon::Shot, "Affected placements"));
    if state.finding() {
      return locations.child(detail("Finding placements…"));
    }
    if let Some(error) = &state.usage_error {
      return locations.child(detail(error.clone()).text_color(rgb(AMBER)));
    }
    if state.destinations.is_empty() {
      let available = self
        .model
        .project
        .get(&c.at.object)
        .ok()
        .is_some_and(|e| !matches!(e.object, Object::Sequence(_)));
      if available {
        let display = self.change_name(&c.at);
        let action = Action::SelectSource {
          id: Some(c.at.object.clone()),
          at: None,
          layer: None,
        };
        locations = locations.child(
          clickable("inspect-change-source", format!("Inspect {display}"))
            .w_full()
            .gap_2()
            .py_1()
            .child(strong(display, BLUE, 12.))
            .child(Icon::Arrow.draw(BLUE, 15.))
            .on_click(cx.listener(move |v, _, w, c| v.apply(action.clone(), w, c))),
        );
      } else {
        locations = locations.child(detail("No matching placement in either version."));
      }
    }
    let times = [false, true].map(|a| self.model.position(a).and_then(Result::ok).map(|p| p.at));
    for (i, target) in state.destinations.iter().enumerate() {
      let u = &target.usage;
      let project = if target.reference {
        let Some(a) = &self.model.reference else {
          continue;
        };
        &a.project
      } else {
        &self.model.project
      };
      let name_of = |id: &Id| {
        project
          .get(id)
          .map_or_else(|_| id.to_string(), |e| e.name.clone())
      };
      let current = times[usize::from(target.reference)];
      let active = target.covers(&self.model, target.reference, current);
      // Keep thumbnails and links fixed as playback moves. A click inside
      // the active placement preserves the inspected local time.
      let center = anchor(project, c.at.part, u, u.span);
      let at = if active {
        current.unwrap_or(center)
      } else {
        center
      };
      let label = if let Some(shot) = &u.shot {
        name_of(shot)
      } else if u.post.is_some() {
        format!("Overlay · {}", u.placement)
      } else {
        project
          .sound_position(&u.sequence, &u.placement)
          .and_then(|idx| project.sequence(&u.sequence).ok()?.audio.get(idx))
          .map_or_else(
            || format!("Audio · {}", u.placement),
            |s| name_of(&s.source),
          )
      };
      let route = u
        .layers
        .iter()
        .map(|layer| layer.as_str())
        .collect::<Vec<_>>()
        .join(" / ");
      let (action, side, accent) = if target.reference {
        (
          Action::VisitReference {
            sequence: u.sequence.clone(),
            at,
          },
          "A",
          BLUE,
        )
      } else {
        (
          Action::Visit {
            scene_lanes: None,
            scene_branch: None,
            grade: None,
            sequence: u.sequence.clone(),
            placement: u.shot.as_ref().map(|_| u.placement.clone()),
            at,
            layer: target.layer.clone(),
          },
          "B",
          MINT,
        )
      };
      let name = strong(label.clone(), if active { accent } else { TEXT }, 12.);
      let name = if i == 0 {
        self.trace_control("first-destination", name)
      } else {
        name
      };
      let film = name_of(&u.sequence);
      let mut title = format!("Show on {side} · {film} · {label} · {}", elapsed(at));
      if !route.is_empty() {
        title.push_str(&format!(" · {route}"))
      }
      let description = if let Some(start) = target
        .earlier
        .map(|s| s.start)
        .filter(|start| *start != u.span.start)
      {
        format!("A {} → B {}", seconds(start), seconds(u.span.start))
      } else {
        format!("{film} · {}", seconds(u.span.start))
      };
      let alternative = target
        .earlier
        .filter(|span| *span != u.span || c.at.part == Part::PlacementSource)
        .and_then(|span| {
          let project = &self.model.reference.as_ref()?.project;
          let u = &target.usage;
          let current = times[1].filter(|_| target.covers(&self.model, true, times[1]));
          let at = current.unwrap_or_else(|| anchor(project, c.at.part, u, span));
          Some((at, current.is_some()))
        });
      let go = clickable(("change-use", i), title)
        .flex_1()
        .min_w_0()
        .py_2()
        .gap_2()
        .rounded(px(4.))
        .hover(|s| s.bg(rgb(HOVER)))
        .child(self.side_thumbnail(&u.sequence, center, 48., 27., target.reference))
        .child(
          column()
            .flex_1()
            .gap_1()
            .child(
              row()
                .gap_1()
                .child(strong(side, accent, 11.).flex_none())
                .child(name),
            )
            .child(txt(description, SOFT, 11.))
            .when(!route.is_empty(), |s| s.child(txt(route, DIM, 11.)))
            .when_some(u.grade.as_ref(), |s, key| {
              s.child(txt(format!("Grade · {key}"), DIM, 11.))
            })
            .when(!u.enabled, |s| {
              s.child(txt("Hidden in the edit", AMBER, 11.))
            }),
        )
        .when(alternative.is_none(), |r| {
          r.child(Icon::Arrow.draw(SOFT, 14.))
        })
        .on_click(cx.listener(move |v, _, w, c| v.apply(action.clone(), w, c)));
      locations = locations.child(row().w_full().gap_1().child(go).when_some(
        alternative,
        |r, (at, active)| {
          let sequence = u.sequence.clone();
          let point = Action::VisitReference { sequence, at };
          let mark = row()
            .gap(px(3.))
            .child(Icon::Clock.draw(BLUE, 13.))
            .child(strong("A", BLUE, 11.));
          let mark = if i == 0 {
            self.trace_control("earlier-destination", mark)
          } else {
            mark
          };
          r.child(
            clickable(
              ("change-earlier", i),
              format!("Compare by time at A · {film} · {}", elapsed(at)),
            )
            .w(px(36.))
            .h(px(29.))
            .flex_none()
            .rounded(px(5.))
            .justify_center()
            .when(active, |b| b.bg(rgb(0x283650)))
            .hover(|s| s.bg(rgb(HOVER)))
            .child(mark)
            .on_click(cx.listener(move |v, _, w, c| v.apply(point.clone(), w, c))),
          )
        },
      ));
    }
    locations
  }
}
