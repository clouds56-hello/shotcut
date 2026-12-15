use super::*;
use tape::{Cut, PairPass};

impl Review {
  pub(in crate::review) fn version_cuts(&self) -> Option<[Cut; 2]> {
    let session = self.versions.as_ref()?;
    let here = self.cut_target(tape::CutCommand::Current)?;
    let from = &session.version(session.active).timeline;
    let to = &session.version(session.active.other()).timeline;
    let incoming = from.paired_incoming(here.incoming, to)?;
    let there = session.other_tape.cut_at(incoming)?;
    Some(match session.active {
      Side::A => [here, there],
      Side::B => [there, here],
    })
  }

  pub(in crate::review) fn play_version_cuts(&mut self, cx: &mut Context<Self>) {
    if self.tape.dragging() || self.scrub.is_some() {
      return;
    }
    if self.tape.pair_pass().is_some() {
      self.tape.stop_autoplay();
      self.pause_monitor(cx);
      if let Ok(player) = &mut self.player {
        player.pause();
      }
      self.refresh_player(cx);
      cx.notify();
      return;
    }
    let Some([first, next]) = self.version_cuts() else {
      return;
    };
    self.show_version(Side::A, first.start_ms, 1., cx);
    if self.comparing_versions() {
      self.tape.arm_pair(first, PairPass::A { next });
    }
  }

  pub(in crate::review) fn advance_version_cuts(&mut self, cx: &mut Context<Self>) {
    if self.tape.pair_pass().is_none() {
      return;
    }
    if matches!(self.media, MediaState::Failed(_)) || self.snapshot.error.is_some() {
      self.tape.stop_autoplay();
      cx.notify();
      return;
    }
    let Some(pass) =
      self
        .tape
        .completed_pass(self.current_row(), &self.snapshot, self.monitor_position())
    else {
      return;
    };
    if let PairPass::A { next } = pass {
      self.show_version(Side::B, next.start_ms, 1., cx);
      if self.comparing_versions() {
        self.tape.arm_pair(next, PairPass::B);
      }
    }
    cx.notify();
  }

  pub(in crate::review) fn version_cut_button(
    &self,
    compact: bool,
    cx: &Context<Self>,
  ) -> Option<Stateful<Div>> {
    self.versions.as_ref()?;
    let pass = self.tape.pair_pass();
    let cuts = self.version_cuts();
    let (label, tip) = match (pass, cuts) {
      (Some(PairPass::A { .. }), _) => ("1/2", "Stop version A before version B    Shift-C"),
      (Some(PairPass::B), _) => ("2/2", "Stop version B    Shift-C"),
      (None, Some(_)) => (
        "A → B",
        "Play both cuts into the same shot, A then B    Shift-C",
      ),
      (None, None) => (
        "A → B",
        "Play both cuts    Choose a shot that has a preceding cut in both edits",
      ),
    };
    Some(
      icon_button(
        "play-version-cuts",
        if pass.is_some() {
          Icon::Stop
        } else {
          Icon::PlayCut
        },
        pass.is_some(),
        tip,
      )
      .gap(px(2.))
      .text_size(px(if compact { 10. } else { 12. }))
      .child(label)
      .h(px(25.))
      .w(px(if compact { 54. } else { 72. }))
      .when_else(
        pass.is_some() || cuts.is_some(),
        |item| {
          item.on_click(cx.listener(|view, _, window, cx| {
            view.focus_player(window, cx);
            view.play_version_cuts(cx);
          }))
        },
        |item| item.opacity(0.45).cursor_default(),
      ),
    )
  }
}
