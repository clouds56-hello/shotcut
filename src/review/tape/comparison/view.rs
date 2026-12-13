use super::*;
use map::CUT_HANDLE_MS;
use trial::Phase;

impl Review {
  fn baseline_labels(&self) -> (&'static str, &'static str) {
    if self.tape.order_changed() {
      ("Current    A", "A   Current")
    } else if self.preview.as_ref().is_some_and(|p| p.version.is_some()) {
      ("Saved    A", "A   Saved")
    } else {
      ("Original    A", "A   Original")
    }
  }

  pub(in crate::review::tape) fn version_controls(&self, cx: &Context<Self>) -> Div {
    let selected = self
      .comparison
      .pair
      .as_ref()
      .and_then(|pair| pair.trial.as_ref())
      .map_or(Version::Adjusted, |trial| trial.version);
    let play = |id: &'static str, label: &'static str, tip: &'static str, version| {
      button(id, label, selected == version)
        .h(px(25.))
        .px(px(6.))
        .flex_none()
        .when(selected != version, |item| item.bg(rgb(BORDER)))
        .tooltip(hint(tip))
        .when_else(
          self.can_play_comparison(),
          |item| {
            item.on_click(cx.listener(move |view, _, window, cx| {
              view.focus_player(window, cx);
              view.play_comparison(version, cx);
            }))
          },
          |item| item.opacity(0.4).cursor_default(),
        )
    };
    div()
      .flex()
      .flex_none()
      .gap_1()
      .child(play(
        "cut-original",
        self.baseline_labels().0,
        "Play the cut as it stands on the timeline    A",
        Version::Original,
      ))
      .child(play(
        "cut-adjusted",
        "Adjusted    B",
        "Play through the selected frames    B / C / Space",
        Version::Adjusted,
      ))
  }

  pub(in crate::review) fn comparison_button(&self, cx: &Context<Self>) -> Stateful<Div> {
    let comparing = self.comparison.active();
    button(
      "compare-cut",
      if comparing {
        "Single view    Q"
      } else {
        "Compare    Q"
      },
      false,
    )
    .bg(rgb(BORDER))
    .h(px(24.))
    .flex_none()
    .tooltip(hint(
      "Switch between playback and the two frames at a cut    Q",
    ))
    .on_click(cx.listener(|view, _, window, cx| view.toggle_comparison(window, cx)))
  }

  pub(in crate::review) fn comparison_view(&self, cx: &Context<Self>) -> Option<Div> {
    let pair = self.comparison.pair.as_ref()?;
    let apply = self.can_apply_cut();
    let reset = pair
      .panes
      .iter()
      .any(|pane| pane.offset != 0 || pane.error.is_some());
    Some(
      div()
        .flex_1()
        .min_w(px(0.))
        .flex()
        .flex_col()
        .bg(rgb(PANEL))
        .child(
          section_header("Compare")
            .gap_1()
            .px_2()
            .child(
              timecode(format!("{:02} → {:02}", pair.incoming, pair.incoming + 1))
                .text_color(rgb(ACCENT)),
            )
            .children(self.cut_control(cx))
            .child(
              button("reset-comparison", "Reset", false)
                .h(px(24.))
                .px(px(6.))
                .flex_none()
                .bg(rgb(BORDER))
                .tooltip(hint("Reset both frames to the current cut    R"))
                .when_else(
                  reset,
                  |item| item.on_click(cx.listener(|view, _, _, cx| view.reset_comparison(cx))),
                  |item| item.opacity(0.4).cursor_default(),
                ),
            )
            .child(
              button("apply-cut", "Apply cut  ↵", apply)
                .h(px(24.))
                .px(px(6.))
                .flex_none()
                .tooltip(hint(
                  "Apply both trims to the timeline without saving a version    Enter",
                ))
                .when_else(
                  apply,
                  |item| {
                    item.on_click(cx.listener(|view, _, window, cx| {
                      view.focus_player(window, cx);
                      view.apply_comparison(cx);
                    }))
                  },
                  |item| item.opacity(0.4).cursor_default(),
                ),
            )
            .child(
              button(
                "copy-cut",
                if pair.feedback.visible() {
                  "Copied"
                } else {
                  "Copy cut"
                },
                pair.feedback.visible(),
              )
              .h(px(24.))
              .w(px(66.))
              .px_1()
              .flex_none()
              .tooltip(hint("Copy both retained source intervals as JSON    ⌘C"))
              .when_else(
                pair.ranges(Version::Adjusted).is_some(),
                |item| item.on_click(cx.listener(|view, _, _, cx| view.copy_cut(cx))),
                |item| item.opacity(0.4).cursor_default(),
              ),
            )
            .child(div().flex_1())
            .child(self.comparison_button(cx))
            .child(self.back_to_review_button(cx)),
        )
        .when_some(pair.error.as_ref(), |body, error| {
          body.child(
            div()
              .px_3()
              .py_1()
              .text_color(rgb(PLAYHEAD))
              .child(error.clone()),
          )
        })
        .child(
          div()
            .flex()
            .flex_1()
            .min_h(px(0.))
            .gap(px(2.))
            .bg(rgb(BASE))
            .children(Side::BOTH.map(|side| self.comparison_pane(pair, side, cx))),
        ),
    )
  }

  pub(in crate::review) fn trial_view(&self, video: Div, cx: &Context<Self>) -> Div {
    let Some(pair) = self.comparison.pair.as_ref() else {
      return video;
    };
    let Some(trial) = pair.trial.as_ref() else {
      return video;
    };
    let (side, label) = match trial.phase {
      Phase::Preparing => (Side::Outgoing, "Preparing…"),
      Phase::Playing(Side::Outgoing) => (Side::Outgoing, "Outgoing"),
      Phase::Playing(Side::Incoming) => (Side::Incoming, "Incoming"),
    };
    let clip = self.clip_at(self.visible[pair.row(side)]);
    let [left, right] = &trial.ranges;
    let join = left.end - left.start;
    let duration = join + (right.end - right.start);
    let range = &trial.ranges[side as usize];
    let time = if trial.phase == Phase::Preparing {
      range.start
    } else {
      self.snapshot.source_ms.clamp(range.start, range.end)
    };
    let elapsed = trial.elapsed(time);
    let ratio = |ms| relative(ms as f32 / duration as f32);
    let show_audio = !self.waveforms.hidden;
    let music = self
      .tape
      .map
      .proposed_join(pair.incoming, left.end)
      .filter(|_| show_audio)
      .and_then(|anchor| {
        let visible = anchor.saturating_sub(join)..anchor.saturating_add(duration - join);
        self
          .music
          .lane(visible)
          .map(|lane| lane.left(ratio(join.saturating_sub(anchor))))
      });
    let source_height = if music.is_some() { 19. } else { 26. };
    let progress_height = if !show_audio {
      4.
    } else if music.is_some() {
      34.
    } else {
      source_height
    };
    div()
      .flex_1()
      .min_w(px(0.))
      .flex()
      .flex_col()
      .bg(rgb(PANEL))
      .child(
        section_header(match (pair.adjusted(), trial.version) {
          (false, _) => "Source cut",
          (true, Version::Original) => self.baseline_labels().1,
          (true, Version::Adjusted) => "B   Adjusted",
        })
        .child(
          timecode(format!("{:02} → {:02}", pair.incoming, pair.incoming + 1))
            .text_color(rgb(ACCENT)),
        )
        .child(div().flex_none().child(format!("{label}   Source 1×")))
        .child(
          div()
            .flex_1()
            .min_w(px(0.))
            .truncate()
            .text_color(rgb(MUTED))
            .child(clip.source_file.clone()),
        )
        .children(self.cut_hit(cx))
        .child(timecode(format_time(time)).text_color(rgb(ACCENT)))
        .child(self.back_to_review_button(cx)),
      )
      .child(if trial.phase == Phase::Preparing {
        div()
          .flex_1()
          .bg(rgb(BASE))
          .child(player_message("Preparing both shots…"))
      } else {
        video
      })
      .child(
        div()
          .flex()
          .items_center()
          .gap_3()
          .px_3()
          .h(px(46.))
          .flex_none()
          .child(
            button("stop-trial", "Stop    Space", false)
              .bg(rgb(BORDER))
              .tooltip(hint("Stop and return to the selected frames"))
              .on_click(cx.listener(|view, _, _, cx| view.stop_trial(cx))),
          )
          .when(pair.adjusted(), |row| row.child(self.version_controls(cx)))
          .child(timecode(format_time(elapsed)))
          .child(
            div()
              .relative()
              .flex_1()
              .h(px(progress_height))
              .bg(rgb(BORDER))
              .when(show_audio, |bar| {
                bar
                  .children(Side::BOTH.map(|side| {
                    let index = self.visible[pair.row(side)];
                    let range = trial.ranges[side as usize].clone();
                    self
                      .waveform_lane(index, range, waveforms::Lane::Handle)
                      .absolute()
                      .top_0()
                      .h(px(source_height))
                      .when_else(
                        side == Side::Outgoing,
                        |lane| lane.left_0().w(ratio(join)),
                        |lane| lane.right_0().w(ratio(duration - join)),
                      )
                  }))
                  .children(music.map(|lane| lane.absolute().right_0().bottom_0().h(px(15.))))
                  .child(
                    div()
                      .absolute()
                      .h_full()
                      .w(ratio(elapsed))
                      .bg(gpui::rgba(0x73d6ce28)),
                  )
                  .child(
                    div()
                      .absolute()
                      .left(ratio(elapsed))
                      .ml(px(-1.))
                      .w(px(2.))
                      .h_full()
                      .bg(rgb(TEXT)),
                  )
              })
              .child(
                div()
                  .absolute()
                  .bottom_0()
                  .w(ratio(elapsed))
                  .h(px(if show_audio { 2. } else { 4. }))
                  .bg(rgb(ACCENT)),
              )
              .child(
                div()
                  .absolute()
                  .top(px(-4.))
                  .left(ratio(join))
                  .w(px(2.))
                  .h(px(progress_height + 8.))
                  .bg(rgb(PLAYHEAD)),
              ),
          )
          .child(timecode(format_time(duration)).text_color(rgb(MUTED)))
          .child(self.mute_button(cx)),
      )
  }

  fn comparison_audio(&self, pair: &Pair, side: Side, cx: &Context<Self>) -> impl IntoElement {
    let outgoing = side == Side::Outgoing;
    let index = self.visible[pair.row(side)];
    let pane = &pair.panes[side as usize];
    let width = |duration: u64| relative(duration.min(CUT_HANDLE_MS) as f32 / CUT_HANDLE_MS as f32);
    // The two handles meet at the center. Keep their scales identical,
    // leaving space at the outer edge when a shot is under a second long.
    div()
      .id(("compare-audio", side as usize))
      .relative()
      .flex_none()
      .h(px(if self.music.attached() { 50. } else { 36. }))
      .w_full()
      .bg(rgb(BASE))
      .cursor_pointer()
      .tooltip(hint(if outgoing {
        "Last second of the outgoing shot. The shaded span is the displayed frame."
      } else {
        "First second of the incoming shot. The shaded span is the displayed frame."
      }))
      .on_click(cx.listener(move |view, _, _, cx| view.choose_pane(side, cx)))
      .when_some(pane.still.as_ref(), |row, frame| {
        let range = side.handle(side.retained(frame.source.clone(), &frame.bounds));
        let duration = range.end - range.start;
        let align = |item: Div| {
          item
            .absolute()
            .h_full()
            .when_else(outgoing, |item| item.right_0(), |item| item.left_0())
        };
        let kind = if duration > 300 {
          waveforms::Lane::Clip
        } else {
          waveforms::Lane::Handle
        };
        // Both sides share the adjusted outgoing edge. An incoming trim
        // changes the source audio, but the music continues through the cut.
        let music = self.comparison_join().and_then(|join| {
          self.music.lane(if outgoing {
            join.saturating_sub(duration)..join
          } else {
            join..join.saturating_add(duration)
          })
        });
        row
          .child(
            align(div())
              .w(width(duration))
              .flex()
              .flex_col()
              .child(self.waveform_lane(index, range, kind).w_full().flex_1())
              .children(music.map(|lane| lane.w_full().flex_none().h(px(16.)))),
          )
          .child(
            align(div())
              .w(width(frame.bounds.end - frame.bounds.start))
              .bg(gpui::rgba(0x73d6ce4d)),
          )
          .child(align(div()).w(px(2.)).bg(rgb(PLAYHEAD)))
      })
  }

  fn comparison_pane(&self, pair: &Pair, side: Side, cx: &Context<Self>) -> Div {
    let slot = side as usize;
    let pane = &pair.panes[slot];
    let row = pair.row(side);
    let clip = self.clip_at(self.visible[row]);
    let outgoing = side == Side::Outgoing;
    let selected = side == pair.selected;
    let label = if outgoing { "Outgoing" } else { "Incoming" };
    let caption = if pane.offset == 0 {
      if outgoing {
        "Last frame".into()
      } else {
        "First frame".into()
      }
    } else {
      let earlier = outgoing == (pane.offset > 0);
      format!(
        "{}{}f",
        if earlier { "−" } else { "+" },
        pane.offset.unsigned_abs()
      )
    };
    let step = |forward| {
      let (id, text, tip) = if forward {
        ("compare-next", "›", "Next frame    →")
      } else {
        ("compare-prev", "‹", "Previous frame    ←")
      };
      button((id, slot), text, false)
        .w(px(28.))
        .h(px(24.))
        .px_0()
        .text_size(px(16.))
        .flex_none()
        .tooltip(hint(tip))
        .when_else(
          pane.step(side, forward).is_some(),
          |item| {
            item.on_click(cx.listener(move |view, _, _, cx| view.step_pane(side, forward, cx)))
          },
          |item| item.opacity(0.35).cursor_default(),
        )
    };
    div()
      .flex_1()
      .min_w(px(0.))
      .flex()
      .flex_col()
      .bg(rgb(PANEL))
      .child(
        div()
          .h(px(34.))
          .flex_none()
          .flex()
          .items_center()
          .gap_3()
          .px_3()
          .when(selected, |bar| bar.bg(rgb(SELECTED)))
          .child(
            div()
              .flex_none()
              .text_color(rgb(if selected { ACCENT } else { TEXT }))
              .font_weight(gpui::FontWeight::SEMIBOLD)
              .child(label),
          )
          .child(
            div()
              .flex_1()
              .min_w(px(0.))
              .truncate()
              .text_color(rgb(MUTED))
              .child(clip.source_file.clone()),
          )
          .when(outgoing, |bar| bar.children(self.cut_hit(cx)))
          .child(timecode(format!("{:02}", row + 1)).text_color(rgb(MUTED))),
      )
      .child(
        div()
          .id(("compare-image", slot))
          .relative()
          .flex_1()
          .min_h(px(0.))
          .overflow_hidden()
          .cursor_pointer()
          .bg(rgb(0x050607))
          .map(|body| match &pane.still {
            Some(frame) => body.child(still_image(frame.image.clone())),
            None => body.child(player_message(
              pane
                .error
                .clone()
                .unwrap_or_else(|| "Loading frame…".into()),
            )),
          })
          .on_click(cx.listener(move |view, _, _, cx| view.choose_pane(side, cx))),
      )
      .when(!self.waveforms.hidden, |column| {
        column.child(self.comparison_audio(pair, side, cx))
      })
      .child(
        div()
          .h(px(42.))
          .flex_none()
          .flex()
          .items_center()
          .gap_1()
          .px_3()
          .when_some(pane.still.as_ref(), |bar, frame| {
            bar.child(
              timecode(format!(
                "{} – {}",
                format_time(frame.bounds.start),
                format_time(frame.bounds.end)
              ))
              .text_color(rgb(if selected { ACCENT } else { TEXT })),
            )
          })
          .child(div().flex_1())
          .child(step(false))
          .child(div().w(px(74.)).text_center().text_color(rgb(MUTED)).child(
            if self.comparison.busy[slot] {
              "…".into()
            } else {
              caption
            },
          ))
          .child(step(true)),
      )
  }
}
