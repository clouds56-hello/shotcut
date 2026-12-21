use super::*;
use crate::model::{Alignment, Audition};
use crate::timeline::{Layout, Viewport, fraction};

fn timeline(view: Viewport) -> Action {
  Action::Timeline {
    zoom: view.zoom,
    start: view.start,
  }
}

fn at_x(x: Pixels, start: f32, width: f32, duration: Time) -> Time {
  let fraction = ((f32::from(x) - start) / width).clamp(0., 1.);
  Time::new(
    (f64::from(fraction) * duration.as_seconds() * 1_000_000.) as u64,
    1_000_000,
  )
  .unwrap_or_default()
}

fn ruler(layout: Layout, time: Time) -> Div {
  let width = layout.width;
  let mut surface = div().w_full().h(px(23.)).relative().flex_none();
  let length = time.as_seconds() as f32;
  if length <= 0. {
    return surface;
  }
  let desired = (length * 76. / layout.scaled()).max(0.01);
  let n = 10f32.powf(desired.log10().floor());
  let step = [1., 2., 5., 10.]
    .into_iter()
    .find(|x| x * n >= desired)
    .unwrap_or(10.)
    * n;
  let unit = layout.scaled() * step / length;
  let first = (layout.view.start * length / step).floor() as usize;
  for i in first..=first + (width / unit).ceil() as usize {
    let second = i as f32 * step;
    let left = layout.x(second / length);
    let label = if step < 1. {
      format!("{second:.2}s")
    } else {
      format!("{:02}:{:02}", second as usize / 60, second as usize % 60)
    };
    if left >= -0.5 && left + 40. < width {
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
  pub(super) fn start_scrub(
    &mut self,
    x: Pixels,
    left: f32,
    width: f32,
    w: &mut Window,
    c: &mut Context<Self>,
  ) {
    self.scrub = Some((left, width, self.transport.playing()));
    self.transport.stop();
    self.move_scrub(x, w, c);
  }

  pub(super) fn move_scrub(&mut self, x: Pixels, w: &mut Window, c: &mut Context<Self>) {
    if let Some((left, width, _)) = self.scrub {
      let at = at_x(x, left, width, self.model.duration());
      self.apply(Action::Seek { at }, w, c);
    }
  }
  pub(super) fn end_scrub(&mut self, c: &mut Context<Self>) {
    self.orbit_drag = None;
    if let Some((_, _, resume)) = self.scrub.take() {
      if resume {
        self.play();
      }
      c.notify();
    }
  }

  fn tile_picture(
    &self,
    key: &crate::preview::Tile,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
  ) -> Div {
    let frame = row()
      .absolute()
      .left(px(x + 1.))
      .top(px(y))
      .h(px(height))
      .w(px((width - 1.).max(1.)))
      .overflow_hidden()
      .bg(rgb(DARK))
      .justify_center();
    match self.preview.tile(key) {
      Some(Ok(sample)) => frame.child(monitor::surface(sample.clone(), true)),
      Some(Err(_)) => frame.child(Icon::Hidden.draw(AMBER, 14.)),
      None => frame,
    }
  }

  fn shot_strip(&self, reference: bool) -> Div {
    let m = &self.model;
    let height = self.layout.track_height(m);
    let (project, cuts, accent) = if reference && let Some(a) = &m.reference {
      (&a.project, m.reference_cuts().unwrap_or_default(), BLUE)
    } else {
      (&m.project, m.cuts.as_slice(), MINT)
    };
    let mut strip = row()
      .w_full()
      .flex_none()
      .h(px(height))
      .relative()
      .overflow_hidden();
    let selected = if reference {
      m.sequence
        .as_ref()
        .and_then(|id| project.cut_at(id, m.at).ok())
    } else {
      m.inspected_cut()
    }
    .map(|c| &c.placement);
    for cell in self.layout.cells(m, reference) {
      let i = cell.index;
      let cut = &cuts[i];
      let active = if cell.overlap {
        cut.transition_at(m.at).is_some()
      } else {
        selected == Some(&cut.placement)
      };
      let color = if active {
        accent
      } else if cell.overlap {
        BLUE
      } else {
        EDGE
      };
      let mut item = column()
        .absolute()
        .left(px(cell.left))
        .top_0()
        .w(px(cell.width))
        .h(px(height))
        .overflow_hidden()
        .bg(rgb(if active {
          if reference { 0x293d5c } else { SELECTED }
        } else if cell.overlap {
          0x233346
        } else {
          RAISED
        }))
        .border_1()
        .border_color(rgb(color))
        .rounded(px(5.));
      let indent = (-cell.left).max(0.);
      let mut caption = row()
        .flex_none()
        .h(px(22.))
        .px(px(6.))
        .gap(px(8.))
        .ml(px(indent))
        .w(px(
          ((cell.width - indent).min(self.layout.width) - 2.).max(1.),
        ))
        .overflow_hidden();
      let room = (cell.width - indent).min(self.layout.width);
      if cell.overlap {
        let t = cut.transition.as_ref().unwrap();
        caption = caption
          .px(px(3.))
          .gap_1()
          .child(Icon::Blend.draw(color, 14.));
        if room > 63. {
          caption = caption.child(strong(blend_name(t.blend), TEXT, 11.));
        }
        if room > 134. {
          caption = caption
            .child(space())
            .child(mono(seconds(t.duration), color, 10.5));
        }
      } else {
        caption = caption.child(
          mono(
            format!("{:02}", i + 1),
            if active { accent } else { SOFT },
            11.,
          )
          .flex_none(),
        );
      }
      if !cell.overlap && room > 48. {
        caption = caption
          .child(strong(
            project
              .get(&cut.shot)
              .map_or_else(|_| cut.shot.to_string(), |e| e.name.clone()),
            TEXT,
            11.5,
          ))
          .child(space());
        if room > 185.
          && project.shot(&cut.shot).is_ok_and(|s| {
            s.motion.is_some()
              || s.tracking.is_some()
              || s.focus_target.is_some()
              || project
                .get(&s.source)
                .ok()
                .and_then(|e| e.object.stage())
                .is_some_and(|scene| {
                  !scene.rig.is_empty() || scene.layers.iter().any(|l| l.motion.is_some())
                })
          })
        {
          caption = caption.child(Icon::Animation.draw(MINT, 13.));
        }
        if room > 125. {
          caption = caption.child(
            mono(
              seconds(cut.span.duration),
              if active { accent } else { SOFT },
              10.5,
            )
            .flex_none(),
          );
        }
      }
      item = item.child(caption);
      let mut pictures = row().w_full().flex_1().overflow_hidden().relative();
      if cell.width > 5. {
        let h = height - 25.;
        for tile in cell.tiles {
          if let Some(out) = tile.outgoing {
            let row = (h - 1.) / 2.;
            pictures = pictures
              .child(self.tile_picture(&out, tile.left, 0., tile.width, row))
              .child(self.tile_picture(&tile.incoming, tile.left, row + 1., tile.width, row));
          } else {
            pictures =
              pictures.child(self.tile_picture(&tile.incoming, tile.left, 0., tile.width, h));
          }
        }
      }
      strip = strip.child(item.child(pictures));
    }
    let end = cuts
      .last()
      .and_then(|c| c.span.end().ok())
      .unwrap_or_default();
    if m.shared_timeline() && end < m.total() {
      let x = self
        .layout
        .x((end.as_seconds() / m.total().as_seconds()) as f32);
      if x < self.layout.width {
        let left = x.max(0.);
        strip = strip.child(
          row()
            .absolute()
            .left(px(left))
            .w(px(self.layout.width - left))
            .h(px(height))
            .pl(px(9.))
            .bg(rgb(DARK))
            .border_l_1()
            .border_color(rgb(accent))
            .child(mono(
              if !reference && m.reference_only() {
                "Sequence absent".to_owned()
              } else {
                format!("End  ·  {}", seconds(end))
              },
              SOFT,
              11.,
            )),
        );
      }
    }
    strip
  }

  fn speed_tracks(&self, height: f32) -> Div {
    let m = &self.model;
    let duration = m.total().as_seconds();
    let layout = self.layout;
    let left = f64::from(layout.view.start) * duration;
    let mut rows = column().w_full().flex_none().gap(px(2.));
    let mut peak = 1.0f32;
    let mut lanes = vec![];
    let cuts = m.picture_cuts();
    for indices in &m.speed_rows {
      let first =
        indices.partition_point(|&i| cuts[i].span.end().is_ok_and(|t| t.as_seconds() <= left));
      let mut items = vec![];
      for &i in indices.iter().skip(first) {
        let cut = &cuts[i];
        let x = layout.x((cut.span.start.as_seconds() / duration) as f32);
        if x >= layout.width {
          break;
        }
        let width = layout.scaled() * (cut.span.duration.as_seconds() / duration) as f32;
        let Ok(shot) = m.sequence_project().shot(&cut.shot) else {
          continue;
        };
        let curve = retime::Profile::new(&shot.time_map, shot.duration);
        peak = peak.max(curve.peak);
        items.push((x, width, curve));
      }
      lanes.push(items);
    }
    for lane in lanes {
      let mut track = div()
        .relative()
        .w_full()
        .h(px(height))
        .flex_none()
        .bg(rgb(0x201e1c))
        .rounded(px(4.))
        .overflow_hidden();
      for (x, width, curve) in lane {
        track = track.child(
          div()
            .absolute()
            .left(px(x))
            .w(px((width - 2.).max(1.)))
            .h_full()
            .overflow_hidden()
            .bg(rgb(0x382d27))
            .child(retime::graph(curve, peak, None, AMBER)),
        );
      }
      rows = rows.child(track);
    }
    rows
  }

  fn overlays(&self, height: f32) -> Stateful<Div> {
    let m = &self.model;
    let layout = self.layout;
    let total = m.total().as_seconds();
    let left = f64::from(layout.view.start) * total;
    let mut stack = column()
      .id("timeline-overlays")
      .w_full()
      .h(px(height))
      .flex_none()
      .overflow_y_scroll()
      .gap(px(2.));
    for (lane, items) in m.overlay_rows.iter().enumerate() {
      let mut line = div()
        .relative()
        .flex_none()
        .w_full()
        .h(px(21.))
        .rounded(px(4.))
        .bg(rgb(0x24252e))
        .overflow_hidden();
      let first = items.partition_point(|block| block.end.as_seconds() <= left);
      for (i, block) in items.iter().enumerate().skip(first) {
        let x = layout.x((block.start.as_seconds() / total) as f32).max(0.);
        if x >= layout.width {
          break;
        }
        let end = layout
          .x((block.end.as_seconds() / total) as f32)
          .min(layout.width);
        let width = (end - x - 1.).max(1.);
        let Ok(owner) = m.sequence_project().get(&block.owner) else {
          continue;
        };
        let Some(layer) = owner.object.layer(&block.layer) else {
          continue;
        };
        let Ok(entry) = m.sequence_project().get(&layer.source) else {
          continue;
        };
        let original = m.reference_only() && m.delivered_sequence().is_some();
        let visible = layer.visible && (original || m.visibility.visible(&block.owner, &layer.id));
        let (glyph, label) = match &entry.object {
          Object::Title(title) => (Icon::Title, title.text.replace('\n', " · ")),
          obj => (panels::kind(obj).0, entry.name.clone()),
        };
        let active = block.start <= m.at && m.at < block.end && m.source.is_none();
        let (accent, bg) = if !visible {
          (DIM, RAISED)
        } else if m.sequence.as_ref() == Some(&block.owner) {
          (0xdbc1ff, 0x423654)
        } else {
          (0x9acca9, 0x2a403b)
        };
        let tip = format!(
          "{}  ·  {}  ·  {} – {}",
          owner.name,
          label,
          seconds(block.start),
          seconds(block.end)
        );
        let mut cell = row()
          .id(SharedString::from(format!("overlay-{lane}-{i}")))
          .absolute()
          .left(px(x))
          .h(px(21.))
          .w(px(width))
          .overflow_hidden()
          .rounded(px(4.))
          .bg(rgb(bg))
          .border_1()
          .border_color(rgb(if active || width < 4. { accent } else { bg }))
          .gap(px(5.))
          .tooltip(move |_, cx| cx.new(|_| icons::Tip(tip.clone().into())).into());
        if width >= 22. {
          cell = cell
            .px(px(5.))
            .child((if visible { glyph } else { Icon::Hidden }).draw(accent, 13.));
        }
        if width >= 46. {
          cell = cell.child(txt(
            label,
            if active && visible { TEXT } else { accent },
            11.5,
          ));
        }
        line = line.child(cell);
      }
      stack = stack.child(line);
    }
    stack
  }

  fn alignment_picker(&self, cx: &mut Context<Self>) -> Div {
    let mut picker = row()
      .rounded(px(6.))
      .p(px(2.))
      .gap(px(2.))
      .bg(rgb(DARK))
      .flex_none();
    for (id, mode, icon, label, help) in [
      (
        "align-placement",
        Alignment::Placement,
        Icon::Shot,
        "Shot",
        "Match each placement at its local time",
      ),
      (
        "align-time",
        Alignment::Timeline,
        Icon::Clock,
        "Time",
        "Compare both edits at the same sequence time",
      ),
    ] {
      let selected = self.model.alignment == mode;
      let color = if selected { MINT } else { SOFT };
      picker = picker.child(
        clickable(id, help)
          .rounded(px(4.))
          .px(px(8.))
          .gap_1()
          .h(px(22.))
          .when(selected, |b| b.bg(rgb(SELECTED)))
          .hover(|s| s.bg(rgb(HOVER)))
          .child(icon.draw(color, 14.))
          .child(self.trace_control(id, strong(label, color, 11.)))
          .on_click(cx.listener(move |v, _, w, c| v.apply(Action::CompareBy { mode }, w, c))),
      );
    }
    picker
  }

  pub(super) fn timeline(&self, compact: bool, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let source = m.source.is_some();
    let audio_h = if compact { 30. } else { 40. };
    let layout = self.layout;
    let shot_h = layout.track_height(m);
    let pair = m.shared_timeline();
    let listen_a = m.time_compare() && self.audition == Audition::A;
    let label = layout.label;
    let x0 = label + 15. + layout.x(0.);
    let width = layout.width;
    let duration = m.total();
    let mut header = row()
      .w_full()
      .h(px(if compact { 30. } else { 36. }))
      .flex_none()
      .gap_2()
      .child(Icon::Video.draw(MINT, 16.))
      .child(strong("Sequence", TEXT, 12.));
    if let Some(id) = &m.sequence {
      let name = m
        .sequence_project()
        .get(id)
        .map_or_else(|_| id.to_string(), |e| e.name.clone());
      header = header.child(txt(name, SOFT, 12.)).child(rule());
      if let Some(cuts) = m
        .reference_cuts()
        .filter(|_| !source && m.candidate().is_none() && m.grade_comparison().is_none())
      {
        header = header.child(txt(
          format!("A · {}", count_label(cuts.len(), "shot")),
          BLUE,
          11.,
        ));
        if !m.reference_only() {
          header = header.child(txt(
            format!("B · {}", count_label(m.cuts.len(), "shot")),
            MINT,
            11.,
          ));
        }
      } else {
        header = header.child(txt(count_label(m.cuts.len(), "shot"), SOFT, 11.));
      }
    }
    if let Some(t) = m.overlap().filter(|_| !source && width > 740.) {
      header = header
        .child(rule())
        .child(Icon::Blend.draw(BLUE, 15.))
        .child(txt(
          format!(
            "{}  ·  {:02} → {:02}",
            blend_name(t.transition.blend),
            m.cuts
              .partition_point(|c| c.span.start < t.incoming.span.start),
            m.cuts.partition_point(|c| c.span.start <= m.at)
          ),
          BLUE,
          11.,
        ));
    }
    if source {
      header = header
        .child(button(
          cx,
          "timeline-return",
          Icon::Back,
          "Return to sequence    Esc",
          false,
          Action::SelectSource {
            layer: None,
            at: None,
            id: None,
          },
        ))
        .child(txt("Source open", AMBER, 11.));
    }
    header = header.child(space());
    if !source
      && m.reference_cuts().is_some()
      && !m.reference_only()
      && m.candidate().is_none()
      && m.grade_comparison().is_none()
    {
      header = header.child(self.alignment_picker(cx)).child(space());
    }
    header = header
      .child(mono(seconds(duration), SOFT, 11.))
      .child(rule());
    if duration > Time::ZERO {
      let at = fraction(m);
      header = header
        .child(button(
          cx,
          "zoom-out",
          Icon::ZoomOut,
          "Zoom out of timeline    −",
          false,
          timeline(self.viewport.centered(at, 0.5)),
        ))
        .child(mono(format!("{:.0}×", self.viewport.zoom), SOFT, 11.))
        .child(button(
          cx,
          "zoom-in",
          Icon::ZoomIn,
          "Zoom into timeline    +",
          false,
          timeline(self.viewport.centered(at, 2.)),
        ))
        .child(button(
          cx,
          "fit",
          Icon::Fit,
          "Fit whole sequence    0",
          false,
          timeline(Viewport::default()),
        ));
    }
    let track = |icon: Icon, text: &'static str, h: f32, color: u32| {
      row()
        .h(px(h))
        .gap_2()
        .child(icon.draw(color, 15.))
        .child(strong(text, SOFT, 11.))
    };
    let speed_h = if compact { 22. } else { 30. };
    let audio_rows = self.mix_rows(compact);
    let lane_h = if compact { 24. } else { 30. };
    let speed_total = if self.mixing() {
      0.
    } else {
      (m.speed_rows.len() as f32 * (speed_h + 2.) - 2.).max(0.)
    };
    let overlays = if self.mixing() {
      0
    } else {
      m.overlay_rows.len().min(if compact { 2 } else { 3 })
    };
    let overlay_h = (overlays as f32 * 23. - 2.).max(0.);
    let view = self.mix_view();
    let solo = view
      .as_ref()
      .and_then(|v| Some((v, v.sound(self.solo_sound()?)?)));
    let selected = view.as_ref().and_then(|v| {
      v.position(self.selected_sound()?)
        .map(|i| v.wave.lanes.position(i))
    });
    let audio_tag = if solo.is_some() {
      "Solo"
    } else if listen_a {
      "A · Mix"
    } else if pair {
      "B · Mix"
    } else {
      "Audio"
    };
    let audio_tint = if pair && !listen_a { MINT } else { BLUE };
    let mix_header = if view.is_some() {
      let open = self.mixing();
      let title = if open {
        "Close the mixer and restore the full mix"
      } else {
        "Inspect the sequence mix"
      };
      let btn = clickable("toggle-mix", title)
        .gap_2()
        .h(px(audio_h))
        .w(px(label - 5.))
        .rounded(px(4.))
        .hover(|b| b.bg(rgb(HOVER)))
        .child(Icon::Mixer.draw(if open { MINT } else { audio_tint }, 15.))
        .child(strong(audio_tag, if open { MINT } else { SOFT }, 11.))
        .on_click(cx.listener(move |v, _, w, c| {
          v.apply(
            Action::MixerPanel {
              open: !open,
              placement: None,
            },
            w,
            c,
          )
        }));
      self.trace_control("timeline-mix", div().flex_none().child(btn))
    } else {
      track(Icon::Music, audio_tag, audio_h, audio_tint)
    };
    let labels = column()
      .flex_none()
      .w(px(label))
      .pt(px(23.))
      .gap(px(5.))
      .when(pair, |col| {
        col.child(track(Icon::Shot, "A · Shots", shot_h, BLUE))
      })
      .child(track(
        Icon::Shot,
        if pair { "B · Shots" } else { "Shots" },
        shot_h,
        MINT,
      ))
      .when(speed_total > 0., |col| {
        col.child(track(
          Icon::Clock,
          if m.reference_only() {
            "A · Rate"
          } else if pair {
            "B · Rate"
          } else {
            "Speed"
          },
          speed_total,
          AMBER,
        ))
      })
      .when(overlays > 0, |col| {
        let name = if m.reference_only() {
          "A · Layers"
        } else if pair {
          "B · Layers"
        } else {
          "Overlays"
        };
        col.child(track(Icon::Layers, name, overlay_h, 0xdbc1ff))
      })
      .children(audio_rows.clone().map(|i| {
        let tint = if selected == Some(i) { TEXT } else { DIM };
        row()
          .h(px(lane_h))
          .gap_2()
          .flex_none()
          .child(Icon::Music.draw(tint, 15.))
          .child(mono(format!("A{}", i + 1), tint, 11.))
      }))
      .child(mix_header);
    let (wave, length, color) = if listen_a {
      (
        &self.reference_wave,
        m.reference_total().unwrap_or_default(),
        BLUE,
      )
    } else {
      (
        &self.waveform,
        m.live_total(),
        if pair { MINT } else { BLUE },
      )
    };
    let extent = if duration > Time::ZERO {
      (length.as_seconds() / duration.as_seconds()) as f32
    } else {
      1.
    };
    let remaining = if pair {
      layout.x(extent).clamp(0., width)
    } else {
      width
    };
    let mut audio = row()
      .w(px(remaining))
      .h(px(audio_h))
      .flex_none()
      .rounded(px(5.))
      .bg(rgb(0x222a39))
      .px(px(4.))
      .py(px(3.))
      .overflow_hidden();
    if wave.data.is_empty() {
      let title = wave.error.clone().unwrap_or_else(|| {
        if wave.pending() {
          "Reading audio…".to_string()
        } else {
          "No audio placements".to_string()
        }
      });
      audio = audio.child(txt(
        title,
        if wave.error.is_some() { AMBER } else { DIM },
        11.,
      ));
    } else if let Some((view, s)) = solo {
      audio = audio.px_0().child(self.solo_wave(view, s, color));
    } else {
      let n = wave.data.len();
      let start = ((n as f32 * self.viewport.start / extent) as usize).min(n);
      let end = ((n as f32 * (self.viewport.start + 1. / self.viewport.zoom) / extent).ceil()
        as usize)
        .min(n);
      audio = audio.child(plots::waveform(wave.data[start..end].to_vec(), color));
    }
    let mut tracks = column()
      .relative()
      .w(px(width))
      .flex_none()
      .overflow_hidden()
      .gap(px(5.))
      .child(ruler(layout, duration))
      .when(pair, |col| col.child(self.shot_strip(true)))
      .child(self.shot_strip(false))
      .when(speed_total > 0., |col| {
        col.child(self.speed_tracks(speed_h))
      })
      .when(overlays > 0, |col| col.child(self.overlays(overlay_h)))
      .children(audio_rows.map(|i| self.audio_lane(i, lane_h, cx)))
      .child(
        row()
          .w_full()
          .h(px(audio_h))
          .overflow_hidden()
          .when(remaining > 8., |line| line.child(audio)),
      );
    if duration > Time::ZERO {
      let x = layout.x(fraction(m));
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
      tracks = tracks.child(cursor).cursor_pointer().on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, e: &gpui::MouseDownEvent, w, c| {
          if v.model.source.is_some() {
            v.apply(
              Action::SelectSource {
                layer: None,
                at: None,
                id: None,
              },
              w,
              c,
            );
          }
          v.start_scrub(e.position.x, x0, layout.scaled(), w, c);
        }),
      );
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
