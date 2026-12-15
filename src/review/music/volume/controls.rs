//! Track controls are separate from the master A2 mix. View changes do
//! not create history entries, and one multi-key action creates one edit.
use super::*;
use crate::review::music::drag;
use gpui::ClickEvent;

#[derive(Clone, Copy)]
enum Action {
  Expand,
  Toggle(u64),
  Step(bool),
  Duck,
  Reset,
}

impl Review {
  pub(in crate::review::music) fn displayed_volume(&self) -> Option<&VolumeCurve> {
    if let Some(drag::Kind::Volume(g)) = self.tape.music_drag.as_ref().map(|d| &d.kind) {
      Some(&g.preview)
    } else {
      self.music.track.as_ref().map(|t| &t.curve)
    }
  }

  pub(super) fn apply_volume(
    &mut self,
    result: Result<VolumeCurve, String>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if !self.can_move_music() {
      return;
    }
    let next = match result {
      Ok(curve) => curve,
      Err(error) => {
        self.music.error = Some(error);
        cx.notify();
        return;
      }
    };
    let Some(track) = self.music.track.as_mut() else {
      return;
    };
    if next == track.curve {
      return;
    }
    let before = track.settings();
    track.curve = next;
    self.music.error = None;
    self.record_music_input(Some(before), cx);
    self.select_timeline(cx);
    self.focus_player(window, cx);
    self.sync_music(cx);
    cx.notify();
  }

  fn change_volume(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
    if self.tape.dragging() {
      return;
    }
    let Some(track) = self.music.track.as_ref() else {
      return;
    };
    let next = match action {
      Action::Step(forward) => {
        let _ = self.step_volume_key(forward, window, cx);
        return;
      }
      Action::Expand => {
        self.studio.volume_curve = !self.studio.volume_curve;
        self.focus_player(window, cx);
        cx.notify();
        return;
      }
      Action::Toggle(ms) => {
        if track.curve.keys().iter().any(|k| k.source_ms == ms) {
          track.curve.remove(ms)
        } else {
          track.curve.set(
            VolumeKey {
              source_ms: ms,
              gain_percent: track.curve.percent(ms),
            },
            track.placement.duration_ms,
          )
        }
      }
      Action::Duck => Duck::default().plan(track, &self.tape),
      Action::Reset => Ok(VolumeCurve::default()),
    };
    self.apply_volume(next, window, cx);
  }

  fn volume_control(
    &self,
    id: &'static str,
    icon: Icon,
    tip: impl Into<gpui::SharedString>,
    active: bool,
    action: Option<Action>,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let button = icon_button(id, icon, active, tip)
      .w(px(24.))
      .h(px(22.))
      .relative();
    #[cfg(feature = "visual-tests")]
    let button = button.when(self.offscreen && action.is_some(), |b| {
      b.child(self.measure_monitor(id))
    });
    match action {
      Some(cmd) => {
        button.on_click(cx.listener(move |v, _: &ClickEvent, w, cx| v.change_volume(cmd, w, cx)))
      }
      None => button.opacity(0.38).cursor_default(),
    }
  }

  pub(in crate::review::music) fn volume_button(&self, cx: &Context<Self>) -> Stateful<Div> {
    self.volume_control(
      "music-curve",
      Icon::VolumeCurve,
      if self.studio.volume_curve {
        "Collapse the A2 volume curve"
      } else {
        "Edit the A2 volume curve    ⌥-click the waveform to add a key"
      },
      self.studio.volume_curve,
      (!self.tape.dragging()).then_some(Action::Expand),
      cx,
    )
  }

  pub(in crate::review) fn volume_tools(&self, height: f32, cx: &Context<Self>) -> Option<Div> {
    let track = self.music.track.as_ref()?;
    if !self.studio.volume_curve || height < 46. {
      return None;
    }
    let ready = self.can_move_music();
    let region = track.placement.region(self.tape_duration());
    let now = region.and_then(|r| r.source_at(self.tape_position()));
    let keys = self.volume_neighbors();
    let keyed = keys.current_index.is_some();
    let can_seek =
      self.require_sequence_seek().is_ok() && !self.music.loading() && !self.assets.pending();
    let step = |forward: bool| {
      let (id, icon, label, time) = if forward {
        ("music-key-next", Icon::KeyNext, "Next", keys.next)
      } else {
        ("music-key-back", Icon::KeyBack, "Previous", keys.previous)
      };
      let tip = match time {
        Some(ms) => format!("{label} A2 volume key    {}", format_time(ms)),
        None => format!("No {} A2 volume key", label.to_lowercase()),
      };
      self
        .volume_control(
          id,
          icon,
          tip,
          false,
          (time.is_some() && can_seek).then_some(Action::Step(forward)),
          cx,
        )
        .w(px(19.))
        .h(px(18.))
    };
    let changes = self
      .tape
      .music_drag
      .as_ref()
      .filter(|d| matches!(d.kind, drag::Kind::Volume(_)));
    let time = changes.map(|d| d.plan.source_ms).or(now);
    let level = time.and_then(|ms| self.displayed_volume().map(|c| c.percent(ms)));
    let can_duck = ready
      && Duck::default().range(&self.tape).is_ok_and(|range| {
        region.is_some_and(|r| range.start < r.tape_out_ms && range.end > r.tape_in_ms)
      });
    Some(
      div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(3.))
        .flex_1()
        .w_full()
        .when(height >= 65., |tools| {
          tools.child(
            div()
              .flex()
              .w_full()
              .items_center()
              .justify_between()
              .child(step(false))
              .child(
                timecode(level.map_or_else(|| "—".into(), db))
                  .text_size(px(10.5))
                  .text_color(rgb(if changes.is_some() || keyed {
                    ACCENT
                  } else {
                    GOLD
                  })),
              )
              .child(step(true)),
          )
        })
        .child(
          div()
            .flex()
            .gap(px(2.))
            .child(self.volume_control(
              "music-key",
              Icon::VolumeKey,
              if keyed {
                "Remove the volume key at the playhead"
              } else {
                "Add a volume key at the playhead"
              },
              keyed,
              now.filter(|_| ready).map(Action::Toggle),
              cx,
            ))
            .child(self.volume_control(
              "music-duck",
              Icon::DuckMusic,
              if can_duck {
                "Lower music to 25% between timeline marks    250 ms ramps"
              } else {
                "Set timeline In and Out over music to lower it    I / O"
              },
              false,
              can_duck.then_some(Action::Duck),
              cx,
            ))
            .child(self.volume_control(
              "music-clear-volume",
              Icon::Reset,
              "Reset the volume curve and keep the mix, trim and fades",
              false,
              (ready && !track.curve.is_empty()).then_some(Action::Reset),
              cx,
            )),
        ),
    )
  }
}
