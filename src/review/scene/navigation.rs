//! Navigate placements on one track without treating a gap as an edit target.
mod gap;
use super::layers::measured;
use super::view::{info, line};
use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Controls {
  Range,
  Gap,
  Monitor,
}

struct Neighbors<'a> {
  previous: Option<&'a Placement>,
  current: Option<&'a Placement>,
  next: Option<&'a Placement>,
}

impl<'a> Neighbors<'a> {
  fn at(track: &'a Track, at: u64, end: u64, pin: Option<&str>) -> Self {
    // A pin preview only has one valid subject, even if another
    // placement is currently under the playhead on the same track.
    let entries = &track.placements;
    let list = if let Some(id) = pin {
      entries
        .iter()
        .find(|p| p.id == id && p.start_ms < end)
        .map_or(&[][..], std::slice::from_ref)
    } else {
      &entries[..entries.partition_point(|p| p.start_ms < end)]
    };
    let i = list.partition_point(|p| p.end_ms <= at);
    let current = list.get(i).filter(|p| p.start_ms <= at);
    Self {
      previous: i.checked_sub(1).and_then(|j| list.get(j)),
      next: list.get(i + usize::from(current.is_some())),
      current,
    }
  }

  fn target(&self, forward: bool) -> Option<&'a Placement> {
    if forward { self.next } else { self.previous }
  }
}

impl Review {
  pub(super) fn inspected_track(&self) -> Option<&Track> {
    if !self.inspecting_layers() {
      return None;
    }
    let stage = self.tape.recipe.scene.as_deref()?;
    if let Some(id) = self.layer_comparison() {
      return stage.tracks.iter().find(|t| t.id == id);
    }
    let target = self.scene_target()?;
    stage
      .tracks
      .iter()
      .find(|t| t.at(self.scene_time()).is_some_and(|p| p.id == target))
  }

  fn neighbors<'a>(&self, track: &'a Track) -> Neighbors<'a> {
    self.track_at(track, self.scene_time())
  }

  fn track_at<'a>(&self, track: &'a Track, at: u64) -> Neighbors<'a> {
    let pin = self
      .tape
      .layers
      .pin_preview
      .as_ref()
      .filter(|_| self.layer_comparison() == Some(&track.id));
    Neighbors::at(track, at, self.tape.duration(), pin.map(|p| p.id.as_str()))
  }

  pub(in crate::review) fn layer_navigation(&self) -> Option<Value> {
    let track = self.inspected_track()?;
    let n = self.neighbors(track);
    let link = |p: &Placement| json!({"id":p.id,"start_ms":p.start_ms,"end_ms":p.end_ms});
    Some(
      json!({"track":track.id,"current":n.current.map(link),"previous":n.previous.map(link),
      "next":n.next.map(link),"outside_pin":n.current.is_none() && self.tape.layers.pin_preview.is_some()}),
    )
  }

  pub(in crate::review) fn step_placement(
    &mut self,
    requested: Option<&str>,
    forward: bool,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if self.preview.is_none() || self.comparing_versions() || self.comparison.active() {
      return Err("Choose a timeline with layers first.".into());
    }
    let track = if let Some(id) = requested {
      self
        .tape
        .recipe
        .scene
        .as_ref()
        .and_then(|stage| stage.tracks.iter().find(|t| t.id == id))
    } else {
      self.inspected_track()
    }
    .ok_or("Choose a layer track.")?;
    let item = self
      .neighbors(track)
      .target(forward)
      .ok_or("No placement in that direction on this track.")?;
    self.visit_placement(track.id.clone(), item.id.clone(), item.start_ms, w, cx);
    Ok(())
  }

  fn visit_placement(
    &mut self,
    track: String,
    id: String,
    time: u64,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let keep_pair = self.layer_comparison() == Some(&track);
    self.select_timeline(cx);
    self.seek_tape(time, 0., cx);
    if keep_pair {
      // Navigation within a comparison also works in cinema mode and
      // should preserve a deliberately hidden Inspector.
      self.tape.layers.focus(id);
      self.focus_player(w, cx);
      cx.notify()
    } else {
      self.select_layer(id, w, cx);
    }
  }

  pub(in crate::review) fn track_number_button(
    &self,
    track: &str,
    position: usize,
    label: &str,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let number = format!("V{position}");
    let active = self.browsed_track() == Some(track) && self.studio.panels.pool;
    let button = div()
      .id(("browse-track", position))
      .flex_none()
      .rounded(px(3.))
      .px(px(2.))
      .child(number.clone())
      .when(active, |d| d.bg(rgb(ACCENT)).text_color(rgb(BASE)));
    if self.comparison.active() || self.comparing_versions() {
      return button.tooltip(hint(format!("{number}  {label}")));
    }
    let tip = if active {
      format!("Return from {number} · {label} to the previous Media Pool view")
    } else {
      format!("Browse {number} · {label} in the Media Pool")
    };
    let id = track.to_owned();
    let button = button
      .role(gpui::Role::Button)
      .aria_label(tip.clone())
      .tooltip(hint(tip))
      .cursor_pointer()
      .when(!active, |d| {
        d.bg(rgb(BASE))
          .hover(|d| d.bg(rgb(RAISED)).text_color(rgb(TEXT)))
      })
      .on_click(cx.listener(move |v, _, w, cx| {
        if v.browsed_track() == Some(&id) && v.studio.panels.pool {
          let _ = v.return_from_lookup(w, cx);
        } else {
          let _ = v.browse_track(&id, w, cx);
        }
      }));
    if position == 1 {
      measured(self, "browse-track-primary", button)
    } else if position == 2 {
      measured(self, "browse-track-first", button)
    } else if self
      .tape
      .recipe
      .scene
      .as_ref()
      .is_some_and(|s| position == s.tracks.len() + 1)
    {
      measured(self, "browse-track-last", button)
    } else {
      button
    }
  }

  pub(super) fn track_destination(
    &self,
    track: &Track,
    i: usize,
    label: &str,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let title = format!("V{}  {label}", i + 2);
    let button = info(label.to_owned()).id(("scene-track-label", i));
    if self.comparison.active() || self.comparing_versions() {
      return button.tooltip(hint(title));
    }
    let at = self.scene_time();
    // A track header works even when horizontal zoom puts all its pictures
    // outside the viewport. Use the closest available end of a gap.
    let n = self.neighbors(track);
    let destination = n.current.map(|p| (p, at)).or_else(|| {
      [
        n.previous.map(|p| (p, p.end_ms - 1)),
        n.next.map(|p| (p, p.start_ms)),
      ]
      .into_iter()
      .flatten()
      .min_by_key(|(_, t)| t.abs_diff(at))
    });
    let Some((p, time)) = destination else {
      return button.tooltip(hint(format!("{title} · No placements in the cut")));
    };
    let id = p.id.clone();
    let tip = if time == at {
      format!("Inspect {title} · {}", self.layer_title(track, p))
    } else {
      format!(
        "Go to {} · {} on {title}",
        self.layer_title(track, p),
        format_time(time)
      )
    };
    let button = button
      .role(gpui::Role::Button)
      .aria_label(tip.clone())
      .tooltip(hint(tip))
      .cursor_pointer()
      .hover(|s| s.text_color(rgb(TEXT)))
      .on_click(cx.listener(move |v, _, w, cx| {
        v.select_timeline(cx);
        if time != v.scene_time() || v.transport_rate() != 0. {
          v.seek_tape(time, 0., cx)
        }
        v.select_layer(id.clone(), w, cx);
      }));
    #[cfg(feature = "visual-tests")]
    let button = button.when(i == 0, |b| {
      b.relative()
        .child(self.measure_monitor("scene-track-label"))
    });
    button
  }

  pub(super) fn placement_button(
    &self,
    forward: bool,
    location: Controls,
    cx: &Context<Self>,
  ) -> Option<Stateful<Div>> {
    let track = self.inspected_track()?;
    let n = self.neighbors(track);
    if location == Controls::Range && n.previous.is_none() && n.next.is_none() {
      return None;
    }
    let target = n.target(forward);
    let (id, icon, title, key) = if forward {
      ("scene-next-placement", Icon::Next, "Next placement", "⌥⇧↓")
    } else {
      (
        "scene-prev-placement",
        Icon::Previous,
        "Previous placement",
        "⌥⇧↑",
      )
    };
    let id = match (location, forward) {
      (Controls::Monitor, true) => "scene-compare-next",
      (Controls::Monitor, false) => "scene-compare-prev",
      _ => id,
    };
    let tip = target.map_or_else(
      || format!("No {} on this track", title.to_lowercase()),
      |p| {
        format!(
          "{title} · {} · {}    {key}",
          self.layer_title(track, p),
          format_time(p.start_ms)
        )
      },
    );
    let button = icon_button(id, icon, false, tip).w(px(22.)).h(px(22.));
    Some(
      measured(self, id, button)
        .when(target.is_none(), |b| b.opacity(0.38).cursor_default())
        .when(target.is_some(), |b| {
          b.on_click(cx.listener(move |v, _, w, cx| {
            let _ = v.step_placement(None, forward, w, cx);
          }))
        }),
    )
  }

  pub(in crate::review) fn scene_gap_panel(&self, max_lines: usize, cx: &Context<Self>) -> Div {
    let Some(stage) = self.tape.recipe.scene.as_deref() else {
      return div();
    };
    let Some(track) = self.inspected_track() else {
      return div();
    };
    let n = self.neighbors(track);
    let title = if track.name.is_empty() {
      &track.id
    } else {
      &track.name
    };
    let pin = self.tape.layers.pin_preview.is_some();
    let label = if pin { "Outside pin" } else { "Gap" };
    let boundary =
      |p: Option<&Placement>| p.map_or_else(|| "—".into(), |p| format_time(p.start_ms));
    div()
      .flex()
      .flex_col()
      .min_h(px(0.))
      .flex_1()
      .text_size(px(12.))
      .text_color(rgb(TEXT))
      .child(self.scene_stack(stage, "", max_lines, cx))
      .child(
        div()
          .id("scene-gap")
          .overflow_y_scroll()
          .flex_1()
          .min_h(px(0.))
          .child(line().child(info(format!("{title} · {label}")).text_color(rgb(MUTED))))
          .child(
            line()
              .children(self.placement_button(false, Controls::Gap, cx))
              .child(info(boundary(n.previous)))
              .child(info(boundary(n.next)).text_right())
              .children(self.placement_button(true, Controls::Gap, cx)),
          ),
      )
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn adjacent_placements_gaps_pins_and_shortened_cuts_have_distinct_targets() {
    let item = |id: &str, at: u64| json!({"id":id,"start_ms":at,"end_ms":at+100,"source":{"kind":"clip","clip_id":id}});
    let track: Track = serde_json::from_value(
      json!({"id":"detail","placements":[item("a",0),item("b",100),item("c",400)]}),
    )
    .unwrap();
    let ids = |at, end, pin| {
      let n = Neighbors::at(&track, at, end, pin);
      [n.previous, n.current, n.next].map(|p| p.map(|p| p.id.as_str()))
    };
    assert_eq!(ids(100, 600, None), [Some("a"), Some("b"), Some("c")]);
    assert_eq!(ids(200, 600, None), [Some("b"), None, Some("c")]);
    assert_eq!(ids(200, 400, None), [Some("b"), None, None]);
    assert_eq!(ids(150, 600, Some("c")), [None, None, Some("c")]);
    assert_eq!(ids(450, 600, Some("b")), [Some("b"), None, None]);
  }
}
