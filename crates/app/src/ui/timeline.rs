use super::*;

fn at_x(x: Pixels, start: f32, width: f32, duration: Time) -> Time {
  let fraction = ((f32::from(x) - start) / width).clamp(0., 1.);
  Time::new(
    (f64::from(fraction) * duration.as_seconds() * 1_000_000.) as u64,
    1_000_000,
  )
  .unwrap_or_default()
}

fn ruler(width: f32, time: Time) -> Div {
  let mut surface = div().w_full().h(px(23.)).relative().flex_none();
  let length = time.as_seconds() as f32;
  if length <= 0. {
    return surface;
  }
  let desired = (length * 76. / width).max(0.01);
  let n = 10f32.powf(desired.log10().floor());
  let step = [1., 2., 5., 10.]
    .into_iter()
    .find(|x| x * n >= desired)
    .unwrap_or(10.)
    * n;
  let unit = width * step / length;
  for i in 0..=(width / unit) as usize {
    let second = i as f32 * step;
    let left = unit * i as f32;
    let label = if step < 1. {
      format!("{second:.2}s")
    } else {
      format!("{:02}:{:02}", second as usize / 60, second as usize % 60)
    };
    if left + 40. < width {
      surface = surface.child(
        mono(label, DIM, 10.5)
          .absolute()
          .left(px(left + 3.))
          .top(px(1.)),
      );
    }
    for j in 0..5 {
      let mark = left + (j as f32) * unit / 5.;
      if mark < width {
        surface = surface.child(
          div()
            .absolute()
            .bottom(px(2.))
            .left(px(mark))
            .w(px(1.))
            .h(px(if j == 0 { 7. } else { 4. }))
            .bg(rgb(if j == 0 { DIM } else { EDGE })),
        );
      }
    }
  }
  surface
}

impl Review {
  fn shot_strip(&self, width: f32, height: f32) -> Div {
    let m = &self.model;
    let mut strip = row()
      .w_full()
      .flex_none()
      .h(px(height))
      .relative()
      .overflow_hidden();
    let total = m.total().as_seconds();
    let mut left = 0.;
    for (i, cut) in m.cuts.iter().enumerate() {
      let right = width * (cut.span.end().unwrap_or_default().as_seconds() / total) as f32;
      let extent = (right - left - 3.).max(1.);
      let selected = m.cut().is_some_and(|c| c.placement == cut.placement);
      let mut item = row()
        .absolute()
        .left(px(left))
        .top(px(0.))
        .w(px(extent))
        .h(px(height))
        .overflow_hidden()
        .bg(rgb(if selected { SELECTED } else { RAISED }))
        .border_1()
        .border_color(rgb(if selected { MINT } else { EDGE }))
        .rounded(px(5.))
        .gap(px(10.))
        .p(px(3.));
      let picture = ((height - 8.) * 16. / 9.).min(extent - 6.);
      if picture > 10. {
        item = item.child(self.thumbnail(&cut.shot, picture, height - 8.));
      }
      if extent > picture + 50. {
        let color = if selected { MINT } else { SOFT };
        let label = self.model.label(&cut.shot);
        item = item.child(
          column()
            .flex_1()
            .gap(px(3.))
            .pr_1()
            .child(
              row()
                .gap_2()
                .child(mono(format!("{:02}", i + 1), color, 11.))
                .child(strong(label, TEXT, 12.)),
            )
            .child(
              row()
                .gap_2()
                .child(mono(seconds(cut.span.duration), SOFT, 11.))
                .when(extent > picture + 150., |b| {
                  b.child(txt(
                    if m.project.shot(&cut.shot).is_ok_and(|s| s.motion.is_some()) {
                      "•  Motion"
                    } else {
                      ""
                    },
                    color,
                    11.,
                  ))
                }),
            ),
        );
      }
      strip = strip.child(item);
      left = right;
    }
    strip
  }

  pub(super) fn timeline(&self, w: f32, compact: bool, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let source = m.source.is_some();
    let audio_h = if compact { 30. } else { 40. };
    let shot_h = if compact { 51. } else { 69. };
    let label = if w < 1100. { 79. } else { 105. };
    let x0 = label + 15.;
    let width = w - x0 - 15.;
    let duration = m.total();
    let mut header = row()
      .w_full()
      .h(px(if compact { 30. } else { 36. }))
      .flex_none()
      .gap_2()
      .child(Icon::Video.draw(MINT, 16.))
      .child(strong("Sequence", TEXT, 12.));
    if let Some(id) = &m.sequence {
      header = header
        .child(txt(m.label(id), SOFT, 12.))
        .child(rule())
        .child(txt(format!("{} shots", m.cuts.len()), SOFT, 11.));
    }
    if source {
      header = header
        .child(button(
          cx,
          "timeline-return",
          Icon::Back,
          "Return to sequence    Esc",
          false,
          Action::SelectSource { id: None },
        ))
        .child(txt("Source open", AMBER, 11.));
    }
    header = header
      .child(space())
      .child(mono(seconds(duration), SOFT, 11.));
    let track = |icon: Icon, text: &'static str, h: f32, color: u32| {
      row()
        .h(px(h))
        .gap_2()
        .child(icon.draw(color, 15.))
        .child(strong(text, SOFT, 11.))
    };
    let labels = column()
      .flex_none()
      .w(px(label))
      .pt(px(23.))
      .gap(px(5.))
      .child(track(Icon::Shot, "Shots", shot_h, MINT))
      .child(track(Icon::Music, "Audio", audio_h, BLUE));
    let mut audio = row()
      .w_full()
      .h(px(audio_h))
      .flex_none()
      .rounded(px(5.))
      .bg(rgb(0x222a39))
      .px(px(4.))
      .py(px(3.))
      .overflow_hidden();
    if self.waveform.data.is_empty() {
      let title = self.waveform.error.clone().unwrap_or_else(|| {
        if self.waveform.pending() {
          "Reading audio…".to_string()
        } else {
          "No audio placements".to_string()
        }
      });
      audio = audio.child(txt(
        title,
        if self.waveform.error.is_some() {
          AMBER
        } else {
          DIM
        },
        11.,
      ));
    } else {
      audio = audio.child(monitor::waveform(self.waveform.data.clone(), BLUE));
    }
    let mut tracks = column()
      .relative()
      .w(px(width))
      .flex_none()
      .overflow_hidden()
      .gap(px(5.))
      .child(ruler(width, duration))
      .child(self.shot_strip(width, shot_h))
      .child(audio);
    if duration > Time::ZERO {
      let x = ((m.at.as_seconds() / duration.as_seconds()) as f32 * width).min(width - 2.);
      let cursor = div()
        .absolute()
        .top_0()
        .bottom_0()
        .w(px(1.5))
        .left(px(x))
        .bg(rgb(RED))
        .child(
          div()
            .absolute()
            .top_0()
            .left(px(-3.5))
            .w(px(8.))
            .h(px(9.))
            .bg(rgb(RED))
            .rounded(px(2.)),
        );
      tracks = tracks
        .child(cursor)
        .cursor_pointer()
        .on_mouse_down(
          MouseButton::Left,
          cx.listener(move |v, e: &gpui::MouseDownEvent, w, c| {
            v.scrub = true;
            if v.model.source.is_some() {
              v.apply(Action::SelectSource { id: None }, w, c);
            }
            let at = at_x(e.position.x, x0, width, duration);
            v.apply(Action::Seek { at }, w, c);
          }),
        )
        .on_mouse_move(cx.listener(move |v, e: &MouseMoveEvent, w, c| {
          if !e.dragging() {
            v.scrub = false;
          }
          if v.scrub {
            v.apply(
              Action::Seek {
                at: at_x(e.position.x, x0, width, duration),
              },
              w,
              c,
            );
          }
        }));
    }
    column()
      .flex_none()
      .w_full()
      .bg(rgb(PANEL))
      .border_t_1()
      .border_color(rgb(EDGE))
      .px(px(15.))
      .pb(px(if compact { 9. } else { 14. }))
      .child(header)
      .child(row().items_start().child(labels).child(tracks))
  }
}
