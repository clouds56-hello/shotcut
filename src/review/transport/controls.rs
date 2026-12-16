//! The two viewers share button geometry and playback feedback. Only
//! the outer pair changes meaning between Source and Timeline.
use super::*;

pub(in crate::review) struct TransportBar {
  rate: f32,
  accent: u32,
  width: f32,
  pub steps: bool,
}

impl TransportBar {
  pub fn dual(pane: Pixels, rate: f32, accent: u32) -> Self {
    // Source has three mark controls on each side of the transport.
    // Match both rows to the same remaining space, even on Timeline.
    let steps = pane >= px(280.);
    let count = if steps { 7. } else { 5. };
    let (side, gap) = if pane < px(320.) {
      (20., 1.)
    } else {
      (24., 2.)
    };
    let free = f32::from(pane) - side * 6. - gap * (count + 5.);
    Self {
      rate,
      accent,
      width: (free / count).floor().clamp(20., 32.),
      steps,
    }
  }

  pub fn button(
    &self,
    id: &'static str,
    command: Transport,
    tip: &'static str,
    enabled: bool,
    _review: &Review,
  ) -> Stateful<Div> {
    let active = matches!(command, Transport::Reverse) && self.rate < 0.
      || matches!(command, Transport::Forward) && self.rate > 0.;
    let color = if !enabled {
      0x676d74
    } else if active
      || matches!(command, Transport::Toggle)
      || matches!(command, Transport::Forward) && self.rate == 0.
    {
      self.accent
    } else {
      TEXT
    };
    let width = if matches!(command, Transport::Toggle) {
      42.
    } else {
      self.width
    };
    let button = div()
      .id(id)
      .role(gpui::Role::Button)
      .aria_label(tip.split("    ").next().unwrap_or(tip))
      .aria_description(tip)
      .tooltip(hint(tip))
      .w(px(width))
      .h(px(30.))
      .flex_none()
      .flex()
      .justify_center()
      .items_center()
      .rounded(px(3.))
      .when(active, |b| b.bg(rgb(SELECTED)))
      .child(symbol(command, self.rate != 0., color))
      .when(enabled, |button| {
        button
          .cursor_pointer()
          .hover(|style| style.bg(rgb(0x353a40)))
      });
    #[cfg(feature = "visual-tests")]
    let button = button.child(_review.measure_monitor(id));
    button
  }
}

impl Review {
  pub(super) fn transport_controls(
    &self,
    width: Pixels,
    at_end: bool,
    cx: &Context<Self>,
  ) -> Vec<Stateful<Div>> {
    use Transport::*;
    let rate = self.transport_rate();
    let ready = self.snapshot.ready;
    let playing = rate != 0.;
    let mut actions = Vec::with_capacity(7);
    let bar = if self.dual_view() {
      TransportBar::dual((width - px(2.)) * 0.5, rate, ACCENT)
    } else {
      TransportBar {
        rate,
        accent: ACCENT,
        width: if width < px(500.) { 28. } else { 32. },
        steps: width >= px(640.),
      }
    };
    if self.preview.is_some() {
      let points = self.edit_points().unwrap_or_default();
      let steps = bar.steps;
      actions.push((
        "previous-edit",
        PreviousEdit,
        "Previous edit    ↑",
        points.previous.is_some(),
      ));
      if steps {
        actions.push(("step-back", StepBack, "Previous frame    ←", ready));
      }
      actions.extend([
        (
          "play-reverse",
          Reverse,
          "Play reverse    J · Repeat for 2× or 4×",
          ready,
        ),
        (
          "stop-playback",
          Stop,
          "Stop    K · Space to play or pause",
          playing,
        ),
        (
          "play-forward",
          Forward,
          "Play forward    L · Repeat for 2× or 4×",
          ready,
        ),
      ]);
      if steps {
        actions.push(("step-forward", StepForward, "Next frame    →", ready));
      }
      actions.push((
        "next-edit",
        NextEdit,
        "Next edit    ↓",
        points.next.is_some(),
      ));
    } else {
      let files = self.files.active();
      let (current, total) = if files {
        self.files.playback_row()
      } else {
        (self.current_row(), self.visible.len())
      };
      let (before, after) = if self.files.file_tape_enabled() {
        (
          self.files.adjacent_file(true, true).is_some(),
          self.files.adjacent_file(false, true).is_some(),
        )
      } else {
        (
          current.is_some_and(|row| row > 0),
          current.map_or(0, |row| row + 1) < total,
        )
      };
      actions.extend([
        (
          "previous-clip",
          PreviousClip,
          if files {
            "Previous file    ↑"
          } else {
            "Previous clip    ↑"
          },
          before,
        ),
        ("step-back", StepBack, "Previous frame    ←", ready),
        (
          "toggle-playback",
          Toggle,
          if playing {
            "Pause    Space"
          } else if at_end {
            "Replay    Space"
          } else {
            "Play    Space"
          },
          ready || playing,
        ),
        ("step-forward", StepForward, "Next frame    →", ready),
        (
          "next-clip",
          NextClip,
          if files {
            "Next file    ↓"
          } else {
            "Next clip    ↓"
          },
          after,
        ),
      ]);
    }
    actions
      .into_iter()
      .map(|(id, command, tip, enabled)| {
        bar
          .button(id, command, tip, enabled, self)
          .when(enabled, |button| {
            button
              .on_click(cx.listener(move |view, _, window, cx| view.transport(command, window, cx)))
          })
      })
      .collect()
  }
}
