use super::*;
use map::Cut;

#[derive(Clone, Copy)]
pub(crate) enum CutCommand {
  Current,
  Previous,
  Next,
}

impl Review {
  fn cut_target(&self, command: CutCommand) -> Option<Cut> {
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
    self.focus_player(window, cx);
    self.seek_tape(cut.start_ms, 1., cx);
    self.tape.cut = Some(cut);
    cx.notify();
  }

  pub(in crate::review) fn cut_control(&self, cx: &Context<Self>) -> Option<Div> {
    if self.preview.is_none() || self.visible.len() < 2 {
      return None;
    }
    let label = self.tape.cut.map_or_else(
      || "Play cut".to_owned(),
      |cut| format!("Replay cut   {:02} → {:02}", cut.incoming, cut.incoming + 1),
    );
    let step = |id: &'static str, label: &'static str, command: CutCommand, tip: &'static str| {
      button(id, label, false)
        .h(px(25.))
        .w(px(25.))
        .px_0()
        .text_size(px(16.))
        .tooltip(hint(tip))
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
            "‹",
            CutCommand::Previous,
            "Play previous cut    Shift ←",
          ))
        })
        .child(
          button("play-cut", label, self.tape.cut.is_some())
            .h(px(25.))
            .flex_none()
            .when(multiple, |item| item.w(px(140.)))
            .tooltip(hint("Play one second on each side of the nearest cut    C"))
            .on_click(
              cx.listener(|view, _, window, cx| view.play_cut(CutCommand::Current, window, cx)),
            ),
        )
        .when(multiple, |row| {
          row.child(step(
            "next-cut",
            "›",
            CutCommand::Next,
            "Play next cut    Shift →",
          ))
        }),
    )
  }
}
