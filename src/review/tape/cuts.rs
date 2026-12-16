use super::*;

#[derive(Clone, Copy)]
pub(in crate::review) enum PairPass {
  A { next: Cut },
  B,
}

impl SourceTape {
  pub(in crate::review) fn cut_at(&self, incoming: usize) -> Option<Cut> {
    self.map.cut_at(incoming)
  }

  pub(in crate::review) fn arm_pair(&mut self, cut: Cut, pass: PairPass) {
    self.cut = Some(cut);
    self.pair_pass = Some(pass);
  }

  pub(in crate::review) fn pair_pass(&self) -> Option<PairPass> {
    self.pair_pass
  }

  // Wait for the native intro preview to finish on the incoming shot.
  // The outgoing boundary and decoder handoff may both report a zero rate.
  pub(in crate::review) fn completed_pass(
    &mut self,
    row: Option<usize>,
    snapshot: &Snapshot,
    monitor_ms: Option<u64>,
  ) -> Option<PairPass> {
    let cut = self.cut?;
    if let Some(t) = monitor_ms {
      if t >= cut.end_ms && snapshot.ready && !snapshot.playing && !snapshot.seeking {
        return self.pair_pass.take();
      }
      return None;
    }
    if row != Some(cut.incoming)
      || !snapshot.ready
      || snapshot.seeking
      || snapshot.rate != 0.
      || snapshot.audition.is_some()
      || snapshot.error.is_some()
      || snapshot.source_ms.saturating_sub(snapshot.start_ms) < cut.end_ms - cut.join_ms
    {
      return None;
    }
    self.pair_pass.take()
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn advances_only_once_at_the_incoming_stop_and_respects_cancel() {
    let mut tape = SourceTape::default();
    let cut = Cut {
      incoming: 2,
      start_ms: 650,
      join_ms: 1000,
      end_ms: 1600,
    };
    let mut snapshot = Snapshot {
      start_ms: 4200,
      source_ms: 4800,
      end_ms: 4800,
      ready: true,
      ..Snapshot::default()
    };
    tape.arm_pair(cut, PairPass::A { next: cut });
    assert!(tape.completed_pass(Some(1), &snapshot, None).is_none());
    snapshot.source_ms -= 1;
    assert!(tape.completed_pass(Some(2), &snapshot, None).is_none());
    snapshot.source_ms += 1;
    snapshot.audition = Some(Audition::Once);
    assert!(tape.completed_pass(Some(2), &snapshot, None).is_none());
    snapshot.audition = None;
    assert!(matches!(
      tape.completed_pass(Some(2), &snapshot, None),
      Some(PairPass::A { .. })
    ));
    assert!(tape.completed_pass(Some(2), &snapshot, None).is_none());
    tape.arm_pair(cut, PairPass::A { next: cut });
    tape.cancel();
    assert!(tape.completed_pass(Some(2), &snapshot, None).is_none());
  }
}

#[derive(Clone, Copy)]
pub(crate) enum CutCommand {
  Current,
  Previous,
  Next,
}

impl Review {
  pub(in crate::review) fn cut_target(&self, command: CutCommand) -> Option<Cut> {
    // A very short incoming shot may end closer to another cut. Keep the
    // inspected join as the anchor until a manual transport action releases it.
    let anchor = self
      .tape
      .cut
      .map_or_else(|| self.tape_position(), |cut| cut.join_ms);
    match command {
      CutCommand::Current => self.tape.cut.or_else(|| self.tape.map.nearest_cut(anchor)),
      CutCommand::Previous => self.tape.map.adjacent_cut(anchor, false),
      CutCommand::Next => self.tape.map.adjacent_cut(anchor, true),
    }
  }

  pub(in crate::review) fn play_cut(
    &mut self,
    command: CutCommand,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.preview.is_none() || self.tape.dragging() || self.scrub.is_some() {
      return;
    }
    let Some(cut) = self.cut_target(command) else {
      return;
    };
    if self.comparison.active() {
      if matches!(command, CutCommand::Current) {
        self.focus_player(window, cx);
        self.play_comparison(comparison::Version::Adjusted, cx);
      } else {
        self.compare_cut(cut, window, cx);
      }
      return;
    }
    self.focus_player(window, cx);
    self.seek_tape(cut.start_ms, 1., cx);
    self.tape.cut = Some(cut);
    cx.notify();
  }

  pub(super) fn parked_cut(&self) -> Option<Cut> {
    if self.transport_rate() != 0. || self.tape.dragging() || self.scrub.is_some() {
      return None;
    }
    self.tape.map.cut_at(self.edit_points()?.current?.incoming)
  }

  // Small brackets sit inside the two adjoining blocks. Keep the red
  // playhead and the controls along the upper and lower edges clear.
  pub(super) fn edit_brackets(&self, width: f32, height: f32) -> Option<Div> {
    let cut = self.parked_cut()?;
    let view = self.tape.viewport;
    if !view.contains(cut.join_ms) || height < 22. {
      return None;
    }
    let x = (view.fraction(cut.join_ms) as f32 * width).round();
    let bracket = |left: bool| {
      let row = cut.incoming - usize::from(left);
      let block = self.tape.timing().placement_range(row);
      let span = if left {
        x - view.fraction(block.start) as f32 * width
      } else {
        view.fraction(block.end) as f32 * width - x
      };
      let extent = if left { x } else { width - x };
      (span.min(extent) >= 11.).then(|| {
        div()
          .absolute()
          .left(px(x + if left { -10. } else { 3. }))
          .w(px(7.))
          .h(px(18.))
          .bg(gpui::rgba(0x10242799))
          .border_color(rgb(ACCENT))
          .border_t_2()
          .border_b_2()
          .when_else(left, |d| d.border_r_2(), |d| d.border_l_2())
      })
    };
    Some(
      div()
        .absolute()
        .top(px((height - 18.) * 0.5))
        .left_0()
        .children(bracket(true))
        .children(bracket(false)),
    )
  }

  pub(in crate::review) fn cut_control(&self, cx: &Context<Self>) -> Option<Div> {
    if self.preview.is_none() || self.visible.len() < 2 {
      return None;
    }
    let comparing = self.comparison.active();
    let tip = if comparing {
      "Play through the selected frames and return here    C / Space"
    } else {
      "Play one second on each side of the nearest cut    C"
    };
    let selected = self
      .tape
      .cut
      .filter(|cut| !comparing && (1..self.visible.len()).contains(&cut.incoming))
      .or_else(|| self.parked_cut());
    let play = if let Some(cut) = selected {
      let before = self.shot_id(self.visible[cut.incoming - 1]);
      let after = self.shot_id(self.visible[cut.incoming]);
      let time = format_time(cut.join_ms);
      icon_button(
        "play-cut",
        Icon::PlayCut,
        true,
        format!("Play cut from {before} to {after}    C\n{time}"),
      )
      .gap(px(3.))
      .text_size(px(11.))
      .child(format!("{:02} → {:02}", cut.incoming, cut.incoming + 1))
    } else {
      icon_button("play-cut", Icon::PlayCut, false, tip)
    };
    #[cfg(feature = "visual-tests")]
    let play = play.child(self.measure_monitor("play-cut"));
    let step = |id: &'static str, icon: Icon, command: CutCommand, tip: &'static str| {
      icon_button(id, icon, false, tip)
        .w(px(25.))
        .h(px(25.))
        .when_else(
          self.cut_target(command).is_some(),
          |item| {
            item
              .on_click(cx.listener(move |view, _, window, cx| view.play_cut(command, window, cx)))
          },
          |item| item.opacity(0.4).cursor_default(),
        )
    };
    let multiple = self.visible.len() > 2;
    Some(
      div()
        .flex()
        .flex_none()
        .gap_1()
        .when(multiple, |row| {
          row.child(step(
            "prev-cut",
            Icon::Previous,
            CutCommand::Previous,
            if comparing {
              "Compare previous cut    Shift ←"
            } else {
              "Play previous cut    Shift ←"
            },
          ))
        })
        .when_else(
          self.comparison.adjusted(),
          |row| row.child(self.version_controls(cx)),
          |row| {
            row.child(
              play
                .h(px(25.))
                .when(!comparing, |item| item.w(px(68.)))
                .when_else(
                  !comparing || self.can_play_comparison(),
                  |item| {
                    item.on_click(cx.listener(|view, _, window, cx| {
                      view.play_cut(CutCommand::Current, window, cx)
                    }))
                  },
                  |item| item.opacity(0.4).cursor_default(),
                ),
            )
          },
        )
        .when(multiple, |row| {
          row.child(step(
            "next-cut",
            Icon::Next,
            CutCommand::Next,
            if comparing {
              "Compare next cut    Shift →"
            } else {
              "Play next cut    Shift →"
            },
          ))
        }),
    )
  }
}
