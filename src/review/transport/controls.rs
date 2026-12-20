//! The two viewers share button geometry and playback feedback. Only
//! the outer pair changes meaning between Source and Timeline.
use super::*;

pub(in crate::review) struct TransportBar {
  rate: f32,
  accent: u32,
  width: f32,
  replay: bool,
  pub steps: bool,
}

impl TransportBar {
  pub fn marks_on_ruler(pane: Pixels) -> bool {
    pane < px(370.)
  }

  pub fn side_width(pane: Pixels) -> Pixels {
    px(if pane < px(320.) { 20. } else { 24. })
  }

  pub fn gap(pane: Pixels) -> Pixels {
    px(if pane < px(320.) { 1. } else { 2. })
  }

  pub fn dual(pane: Pixels, rate: f32, accent: u32) -> Self {
    // Move In and Out to the ends of the Source ruler in compact
    // panes. Both rows keep Stop at their own horizontal midpoint.
    let steps = pane >= px(280.);
    let count = if steps { 7. } else { 5. };
    let extras = if Self::marks_on_ruler(pane) { 6. } else { 8. };
    let free =
      f32::from(pane - Self::side_width(pane) * extras - Self::gap(pane) * (count + extras - 1.));
    Self {
      rate,
      accent,
      width: (free / count).floor().clamp(20., 32.),
      replay: false,
      steps,
    }
  }

  pub fn button(
    &self,
    id: &'static str,
    command: Transport,
    tip: &'static str,
    enabled: bool,
    review: &Review,
  ) -> Stateful<Div> {
    let active = matches!(command, Transport::Reverse) && self.rate < 0.
      || matches!(command, Transport::Forward) && self.rate > 0.;
    let restart = self.replay && matches!(command, Transport::Forward | Transport::Toggle);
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
    let preload = if enabled && !review.studio.hide_preload_indicators {
      match command {
        Transport::PreviousClip => review.manual_preload(true),
        Transport::NextClip => review.manual_preload(false),
        _ => None,
      }
    } else {
      None
    };
    let (help, underline): (SharedString, _) = match preload {
      Some(tape::PreloadStatus::Ready) => (
        format!("{tip}\nFirst frame ready").into(),
        Some(PRELOAD_READY),
      ),
      Some(tape::PreloadStatus::Preparing) => (
        format!("{tip}\nPreparing first frame").into(),
        Some(PRELOAD_PREPARING),
      ),
      Some(tape::PreloadStatus::Failed) => (
        format!("{tip}\nPreload failed. Select to retry.").into(),
        None,
      ),
      None => (tip.into(), None),
    };
    let button = div()
      .id(id)
      .role(gpui::Role::Button)
      .aria_label(tip.split("    ").next().unwrap_or(tip))
      .aria_description(help.clone())
      .tooltip(hint(help))
      .relative()
      .w(px(width))
      .h(px(30.))
      .flex_none()
      .flex()
      .justify_center()
      .items_center()
      .rounded(px(3.))
      .when(active, |b| b.bg(rgb(SELECTED)))
      .when_else(
        restart,
        |b| b.child(Icon::PlayFromStart.glyph(color).size(px(20.))),
        |b| b.child(symbol(command, self.rate != 0., color)),
      )
      .when_some(underline, |button, tint| {
        button.child(
          div()
            .absolute()
            .bottom(px(1.))
            .left(px((width - 12.) * 0.5))
            .w(px(12.))
            .h(px(3.))
            .rounded(px(1.))
            .bg(rgb(tint)),
        )
      })
      .when(enabled, |button| {
        button
          .cursor_pointer()
          .hover(|style| style.bg(rgb(0x353a40)))
      });
    #[cfg(feature = "visual-tests")]
    let button = button.child(review.measure_monitor(id));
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
    let mut bar = if self.dual_view() {
      TransportBar::dual((width - px(2.)) * 0.5, rate, ACCENT)
    } else {
      TransportBar {
        rate,
        accent: ACCENT,
        width: if width < px(500.) { 28. } else { 32. },
        replay: false,
        steps: width >= px(640.),
      }
    };
    bar.replay = !playing
      && if self.preview.is_some() {
        // A source can end in the middle of a sequence, including a dissolve.
        self.tape_position() == self.tape_duration() && self.tape_duration() > 0
      } else {
        at_end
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
          if bar.replay {
            "Play from start    Space or L"
          } else {
            "Play forward    L · Repeat for 2× or 4×"
          },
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
