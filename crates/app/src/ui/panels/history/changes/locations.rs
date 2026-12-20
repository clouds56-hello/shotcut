use super::*;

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
      let active = self.model.sequence.as_ref() == Some(&u.sequence)
        && (!target.reference || self.model.time_compare())
        && u.span.local(self.model.at).ok().flatten().is_some();
      // Keep thumbnails and links fixed as playback moves. A click inside
      // the active placement preserves the inspected local time.
      let center = u
        .span
        .duration
        .portion(1, 2)
        .and_then(|offset| u.span.start.plus(offset))
        .unwrap_or(u.span.start);
      let at = if active { self.model.at } else { center };
      let label = if let Some(shot) = &u.shot {
        name_of(shot)
      } else if u.post.is_some() {
        format!("Overlay · {}", u.placement)
      } else {
        format!("Audio · {}", u.placement)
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
      let title = format!("{side} · {film} · {label} · {} · {route}", elapsed(at));
      let description = if let Some(start) = target.earlier_start {
        format!("A {} → B {}", seconds(start), seconds(u.span.start))
      } else {
        format!("{film} · {}", seconds(u.span.start))
      };
      locations = locations.child(
        clickable(("change-use", i), title)
          .w_full()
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
              .when(!u.enabled, |s| {
                s.child(txt("Hidden in the edit", AMBER, 11.))
              }),
          )
          .child(Icon::Arrow.draw(SOFT, 14.))
          .on_click(cx.listener(move |v, _, w, c| v.apply(action.clone(), w, c))),
      );
    }
    locations
  }
}
