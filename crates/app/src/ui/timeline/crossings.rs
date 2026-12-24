//! The saved angle on A can lose or regain a skier at any frame.
//! Pointer targets keep the evaluated time even at a subpixel crossing.
use super::*;
use crate::review::crossings::{Crossing, Report, State};

fn title(crossing: Crossing, person: u32, step: Time) -> String {
  let what = if crossing.entering {
    "enters"
  } else {
    "leaves"
  };
  format!(
    "Jump to where #{person} {what} the cut · {}",
    timecode(crossing.at, step)
  )
}

fn hint(state: State) -> &'static str {
  match state {
    State::In => "Inside the cut",
    State::Edge => "Partly outside the cut",
    State::Out => "Outside the cut",
    State::Gap => "Between observations",
    State::Lost => "No reliable position",
    State::Untracked => "Outside the analyzed interval",
    State::Unknown => "Requires a locked horizon to measure offline",
  }
}

fn appearance(state: State) -> (&'static str, u32, u32) {
  match state {
    State::In => ("In frame", 0x263850, BLUE),
    State::Edge => ("Edge", 0x493526, AMBER),
    State::Out => ("Out", RAISED, SOFT),
    State::Gap => ("Gap", BG, DIM),
    State::Lost => ("Lost", BG, DIM),
    State::Untracked | State::Unknown => ("N/A", BG, DIM),
  }
}

impl Review {
  fn jump_crossing(
    &mut self,
    crossing: Crossing,
    person: u32,
    w: &mut Window,
    c: &mut Context<Self>,
  ) {
    // A target change or incoming edit can invalidate an old mouse-down.
    if self.model.compared_person() != Some(person)
      || !self
        .crossings
        .reading(&self.model)
        .and_then(Result::ok)
        .is_some_and(|r| {
          r.crossings
            .binary_search_by_key(&crossing.at, |x| x.at)
            .is_ok_and(|i| r.crossings[i] == crossing)
        })
    {
      return;
    }
    self.focus_timeline(w, c);
    self.transport.stop();
    self.apply(Action::seek(crossing.at), w, c);
  }

  pub(super) fn crossing_label(&self, person: u32, h: f32, cx: &mut Context<Self>) -> Div {
    let report = self.crossings.reading(&self.model).and_then(Result::ok);
    let jump = |next: bool, cx: &mut Context<Self>| {
      let item = report.and_then(|r| {
        if next {
          r.next(self.model.current())
        } else {
          r.previous(self.model.current())
        }
      });
      let (name, glyph) = if next {
        ("next", Icon::StepForward)
      } else {
        ("previous", Icon::StepBack)
      };
      let id = format!("crossing-{name}");
      let size = if self.layout.label < 90. { 18. } else { 21. };
      let body = if let Some(target) = item {
        clickable(
          SharedString::from(id.clone()),
          title(target, person, self.model.step()),
        )
        .h(px(h))
        .w(px(size))
        .rounded(px(3.))
        .justify_center()
        .hover(|b| b.bg(rgb(HOVER)))
        .child(glyph.draw(TEXT, 15.))
        .on_click(cx.listener(move |v, _, w, c| v.jump_crossing(target, person, w, c)))
      } else {
        icons::hinted(
          row().justify_center().h(px(h)).w(px(size)),
          SharedString::from(id.clone()),
          format!("No {name} entrance or exit"),
        )
        .child(glyph.draw(0x555c68, 15.))
      };
      self.trace_control(id, div().flex_none().child(body))
    };
    let caption = format!("A #{person}");
    let label = icons::hinted(
      row()
        .h_full()
        .flex_1()
        .overflow_hidden()
        .whitespace_nowrap(),
      "crossing-title",
      format!("Visibility of #{person} in A · Cut. Arrows jump to the first frame in or out."),
    )
    .child(strong(caption, BLUE, 11.).truncate());
    row()
      .flex_none()
      .w(px(self.layout.label - 3.))
      .h(px(h))
      .child(label)
      .child(jump(false, cx))
      .child(jump(true, cx))
  }

  pub(super) fn crossing_track(&self, person: u32, h: f32, cx: &mut Context<Self>) -> Div {
    let mut track = div()
      .relative()
      .w_full()
      .h(px(h))
      .flex_none()
      .overflow_hidden()
      .bg(rgb(DARK))
      .rounded(px(3.));
    match self.crossings.reading(&self.model) {
      None => track = track.child(txt("Checking the cut…", DIM, 10.)),
      Some(Err(error)) => {
        track = track.child(txt(format!("Visibility unavailable · {error}"), AMBER, 10.))
      }
      Some(Ok(r)) if r.runs.is_empty() => {
        track = track.child(txt("No single angle to measure", DIM, 10.))
      }
      Some(Ok(r)) => track = self.crossing_map(track, person, r, h, cx),
    }
    self.trace_control("timeline-crossings", track)
  }

  fn crossing_map(
    &self,
    mut track: Div,
    person: u32,
    report: &Report,
    h: f32,
    cx: &mut Context<Self>,
  ) -> Div {
    let layout = self.layout;
    let duration = self.model.total().as_seconds();
    if duration <= 0. {
      return track;
    }
    let x = |at: Time| layout.x((at.as_seconds() / duration) as f32);
    let start = report.runs.partition_point(|r| x(r.end) <= 0.);
    let mut right = 0_f32;
    for (i, run) in report.runs.iter().enumerate().skip(start) {
      let left = x(run.start).max(0.);
      if left >= layout.width {
        break;
      }
      let end = x(run.end).min(layout.width);
      if end <= right {
        continue;
      }
      let width = (end - left).max(1.);
      right = left + width;
      let (text, bg, fg) = appearance(run.state);
      let room = width >= (text.len() as f32 * 6. + 14.);
      let bar = row()
        .absolute()
        .top_0()
        .left(px(left))
        .w(px(width))
        .h(px(h))
        .bg(rgb(bg))
        .justify_center()
        .overflow_hidden()
        .when(run.state == State::In || run.state == State::Edge, |b| {
          b.border_b_1().border_color(rgb(fg))
        })
        .when(room, |b| b.child(strong(text, fg, 10.)));
      let step = self.model.step();
      let range = format!(
        "#{person} · {} · {} – {}",
        hint(run.state),
        timecode(run.start, step),
        frame_stamp(sequence_frames(run.end, step).saturating_sub(1), step)
      );
      track = track.child(icons::hinted(
        bar,
        SharedString::from(format!("visibility-{i}")),
        range,
      ));
    }
    // Keep one hit area per visible group. The two arrows still visit
    // every crossing in order when several fall in the same pixel.
    let mut i = report.crossings.partition_point(|c| x(c.at) < 0.);
    while i < report.crossings.len() {
      let item = report.crossings[i];
      let position = x(item.at);
      if position >= layout.width {
        break;
      }
      let w = 14_f32.min(layout.width);
      let left = (position - w * 0.5).clamp(0., layout.width - w);
      let count =
        report.crossings[i..].partition_point(|c| x(c.at) < (left + w * 1.5).min(layout.width));
      let name = if count > 1 {
        format!(
          "{} · {count} close crossings. Use the arrows to step through them.",
          title(item, person, self.model.step())
        )
      } else {
        title(item, person, self.model.step())
      };
      let id = format!("crossing-{i}");
      let mark = clickable(SharedString::from(id.clone()), name)
        .relative()
        .h(px(h))
        .w(px(w))
        .justify_center()
        .rounded(px(3.))
        .hover(|b| b.bg(rgb(HOVER)))
        .child(
          div()
            .absolute()
            .left(px((position - left).clamp(0., w - 1.)))
            .w(px(1.))
            .h(px(h))
            .bg(rgb(SOFT)),
        )
        .child(
          div()
            .absolute()
            .left(px((position - left - 3.5).clamp(0., (w - 7.).max(0.))))
            .rounded_full()
            .size(px(7.))
            .border_1()
            .border_color(rgb(DARK))
            .bg(rgb(if count > 1 {
              AMBER
            } else if item.entering {
              BLUE
            } else {
              TEXT
            })),
        )
        .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
        .on_click(cx.listener(move |v, _, w, c| v.jump_crossing(item, person, w, c)));
      track =
        track.child(self.trace_control(id, div().absolute().left(px(left)).top_0().child(mark)));
      i += count.max(1);
    }
    track
  }
}
