//! Playback uses the displayed slot. Keep the clock and actions on
//! either side of a stationary set of transport controls.
use super::*;

impl Review {
  fn still_info(&self) -> Div {
    let m = &self.model;
    let Some(obj) = m
      .source
      .as_ref()
      .and_then(|id| m.project.get(id).ok())
      .map(|entry| &entry.object)
    else {
      return div();
    };
    let (icon, size) = match obj {
      Object::Media(media) => {
        let MediaKind::Image { size } = media.media else {
          return div();
        };
        (Icon::Image, size)
      }
      Object::Title(t) => (Icon::Title, t.size),
      _ => return div(),
    };
    row()
      .flex_none()
      .h(px(34.))
      .px_3()
      .gap_2()
      .bg(rgb(PANEL))
      .child(icon.draw(SOFT, 15.))
      .child(mono(
        format!("{} × {} px", size.width, size.height),
        TEXT,
        12.,
      ))
      .child(space())
      .when_some(m.occurrences.as_ref().ok(), |bar, uses| {
        bar.child(txt(count_label(uses.len(), "use"), SOFT, 12.))
      })
  }

  pub(super) fn controls(&self, width: f32, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    if m.duration() == Time::ZERO {
      return row()
        .flex_none()
        .bg(rgb(PANEL))
        .pr(px(12.))
        .h(px(36.))
        .child(self.still_info().flex_1())
        .child(self.cinema_button(cx));
    }
    let t = &self.transport;
    let stamp = |time| {
      if m.source.is_some() {
        elapsed(time)
      } else {
        timecode(time, m.step())
      }
    };
    // The two sides get equal space. A second lens, an input link
    // or a buffering message must not move the playback buttons.
    let mut clock =
      row()
        .flex_1()
        .gap(px(3.))
        .child(if (t.buffering || t.video_buffering) && width <= 525. {
          strong("Buffering…", AMBER, 12.)
        } else {
          // The playhead or source handle follows the pointer immediately.
          // Keep this counter on the picture, including during a slow seek.
          let shown = self.preview.monitor_slot(m);
          self.trace_control("monitor-time", mono(stamp(shown), MINT, 13.))
        });
    if width > 525. {
      clock = clock.child(if t.buffering {
        strong("Buffering audio…", AMBER, 12.).ml(px(6.))
      } else if t.video_buffering {
        strong(
          if t.preparing() {
            "Preparing video…"
          } else {
            "Buffering video…"
          },
          AMBER,
          12.,
        )
        .ml(px(6.))
      } else {
        let length = if m.source.is_some() {
          elapsed(m.duration())
        } else {
          frame_stamp(sequence_frames(m.duration(), m.step()), m.step())
        };
        mono(format!(" / {length}"), DIM, 12.)
      });
    }
    if self.cinema
      && m.reference.is_none()
      && let Some(lens) = self.lens_label(false)
    {
      // Use the lens of the displayed frame, including a held frame
      // during a seek. The screen magnification is a separate control.
      clock = clock.child(self.trace_control("cinema-lens", lens.draw(false, false).ml(px(7.))));
    }

    let filming = (width >= 405. && m.reference.is_none())
      .then(|| self.preview.shown_filming(m, false))
      .flatten();
    let source_jumps = m.occurrences.as_ref().ok().filter(|uses| {
      m.source.is_some() && uses.has_ranges() && width > if filming.is_some() { 590. } else { 428. }
    });
    let mut transport = row().gap(px(3.)).flex_none();
    let nav = |forward: bool, cx: &mut Context<Review>| {
      let cuts = m.picture_cuts();
      let adjacent = if forward {
        cuts.get(cuts.partition_point(|c| c.span.start <= m.at))
      } else {
        let before = cuts.partition_point(|c| c.span.start < m.at);
        cuts[..before].last()
      };
      let action = if let Some(cut) = adjacent {
        Action::SelectShot {
          placement: cut.placement.clone(),
        }
      } else {
        Action::Seek {
          at: if forward { m.duration() } else { Time::ZERO },
        }
      };
      let (id, icon, title) = if forward {
        ("next-shot", Icon::Next, "Next shot")
      } else {
        ("prev-shot", Icon::Prev, "Previous cut")
      };
      self.trace_control(
        id,
        div()
          .flex_none()
          .child(button(cx, id, icon, title, false, action)),
      )
    };
    if m.source.is_none() && width > 428. {
      transport = transport.child(nav(false, cx));
    } else if let Some(ranges) = source_jumps {
      transport = transport.child(self.use_jump(ranges, false, cx));
    }
    transport = transport.child(button(
      cx,
      "step-back",
      Icon::StepBack,
      "Previous frame    ←",
      false,
      Action::Step { forward: false },
    ));
    let toggle = if t.playing() {
      button(
        cx,
        "pause",
        Icon::Pause,
        "Pause    Space",
        true,
        Action::Pause {},
      )
    } else {
      button(
        cx,
        "play",
        Icon::Play,
        "Play    Space",
        false,
        Action::Play {},
      )
    };
    transport = transport.child(
      self.trace_control(
        "playback",
        div()
          .flex_none()
          .child(toggle.bg(rgb(HOVER)).rounded(px(16.)).size(px(32.))),
      ),
    );
    transport = transport.child(button(
      cx,
      "step-forward",
      Icon::StepForward,
      "Next frame    →",
      false,
      Action::Step { forward: true },
    ));
    if m.source.is_none() && width > 428. {
      transport = transport.child(nav(true, cx));
    } else if let Some(ranges) = source_jumps {
      transport = transport.child(self.use_jump(ranges, true, cx));
    }

    let mut tools = row().flex_1().justify_end().gap(px(3.));
    if let Some((shot, local)) = filming {
      let title = m.label(shot);
      let id = shot.clone();
      let time = elapsed(local);
      tools = tools.child(
        clickable("open-filming", format!("Open {title} at {time}"))
          .h(px(28.))
          .px_1()
          .gap_1()
          .rounded(px(4.))
          .hover(|s| s.bg(rgb(HOVER)))
          .child(self.trace_control(
            "open-filming",
            div().size(px(15.)).child(Icon::Shot.draw(BLUE, 15.)),
          ))
          .when(width >= 650., |s| {
            s.child(
              txt(
                if width > 805. {
                  title
                } else {
                  "Shot".to_owned()
                },
                SOFT,
                11.,
              )
              .max_w(px(108.)),
            )
          })
          .when(width >= 518., |s| s.child(mono(time, BLUE, 11.)))
          .on_click(cx.listener(move |v, _, w, c| {
            v.apply(
              Action::InspectInput {
                id: id.clone(),
                at: local,
              },
              w,
              c,
            )
          })),
      );
    }
    let repeating = m.shot_loop().is_some();
    if let Some(cut) = m.repeat_candidate() {
      let verb = if repeating { "Stop looping" } else { "Loop" };
      let label = format!("{verb} this shot · {}    ⇧L", m.timeline_label(&cut.shot));
      tools = tools.child(self.trace_control(
        "loop-shot",
        div().flex_none().child(button(
          cx,
          "loop-shot",
          Icon::LoopShot,
          label,
          repeating,
          Action::LoopShot {
            enabled: !repeating,
          },
        )),
      ));
    }
    let tools = tools
      .child(button(
        cx,
        "loop",
        Icon::Loop,
        if m.source.is_some() {
          "Loop source    L"
        } else {
          "Loop whole sequence    L"
        },
        t.looping && !repeating,
        Action::Loop {
          enabled: !t.looping || repeating,
        },
      ))
      .child(button(
        cx,
        "volume",
        if t.muted { Icon::Muted } else { Icon::Volume },
        if t.muted { "Unmute    M" } else { "Mute    M" },
        t.muted,
        Action::Mute { muted: !t.muted },
      ))
      .child(self.cinema_button(cx));
    row()
      .flex_none()
      .h(px(self.layout.heights(m).transport()))
      .px(px(12.))
      .gap(px(3.))
      .bg(rgb(PANEL))
      .child(clock)
      .child(transport)
      .child(tools)
  }
}
