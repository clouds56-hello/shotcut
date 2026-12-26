mod comments;
mod crossings;
mod frames;
mod navigation;
mod overlays;
mod readout;
mod scene;
mod speed;
mod uses;

use super::*;
use crate::model::{Alignment, Audition};
use crate::timeline::{Layout, Viewport, fraction};

/// Omit a slate only when it repeats this tab's exact shot number.
/// The full title remains in the tooltip, inspector and library.
pub(super) fn shot_caption<'a>(title: &'a str, sequence: Option<&Id>, number: usize) -> &'a str {
  let Some((code, name)) = title.split_once(" · ") else {
    return title;
  };
  let code = sequence
    .and_then(|id| code.strip_prefix(id.as_str()))
    .unwrap_or(code);
  if !name.trim().is_empty()
    && code.len() >= 2
    && code.bytes().all(|c| c.is_ascii_digit())
    && code.parse::<usize>() == Ok(number)
  {
    name
  } else {
    title
  }
}

/// Clicks on lane keys seek authored instants. Keep their pointer
/// events out of the free scrub handler on the parent track.
pub(super) fn key_button(
  id: String,
  title: String,
  placement: &Id,
  at: Time,
  section: SharedString,
  cx: &mut Context<Review>,
) -> Stateful<Div> {
  let placement = placement.clone();
  clickable(SharedString::from(id), title)
    .size(px(9.))
    .rounded(px(3.))
    .hover(|el| el.bg(rgb(HOVER)))
    .on_mouse_move(cx.listener(Review::over_key))
    .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
    .on_click(cx.listener(move |v, _, win, c| {
      v.focus_timeline(win, c);
      v.seek_key(at, Some(placement.clone()), section.clone(), win, c);
    }))
}

fn timeline(view: Viewport) -> Action {
  Action::Timeline {
    zoom: view.zoom,
    start: view.start,
  }
}

fn ruler(
  layout: Layout,
  time: Time,
  frame: Option<Time>,
  repeat: Option<review_core::Span>,
  hint: Option<&readout::CurveHint>,
) -> Div {
  let clear = |start: f32, length: f32| {
    hint.is_none_or(|h| start + length <= h.span.start || start >= h.span.end)
  };
  let width = layout.width;
  let mut surface = div().w_full().h(px(23.)).relative().flex_none();
  let length = time.as_seconds() as f32;
  if length <= 0. {
    return surface;
  }
  if let Some(span) = repeat
    && let Ok(end) = span.end()
  {
    let x = |at: Time| layout.x((at.as_seconds() / time.as_seconds()) as f32);
    let left = x(span.start).max(0.);
    let right = x(end).min(width);
    if right > left {
      surface = surface.child(
        div()
          .absolute()
          .left(px(left))
          .bottom_0()
          .h(px(2.))
          .w(px((right - left).max(1.)))
          .bg(rgb(MINT)),
      );
    }
  }
  // At frame-level zoom the ruler names the exact output samples.
  if let Some(frame) = frame {
    let slot = layout.scaled() * frame.as_seconds() as f32 / length;
    if slot >= 18. {
      // Reserve enough space for the hour and high-rate frame fields.
      let label_width = (timecode(time, frame).len() as f32 * 6.5 + 12.).max(78.);
      let stride = (label_width / slot).ceil() as u64;
      let first =
        (f64::from(layout.view.start) * time.as_seconds() / frame.as_seconds()).floor() as u64;
      for i in first..=first.saturating_add((width / slot).ceil() as u64) {
        let Ok(t) = frame.times(i) else {
          break;
        };
        if t >= time {
          break;
        }
        let x = layout.x((t.as_seconds() / time.as_seconds()) as f32);
        let major = i.is_multiple_of(stride);
        if i == first && x < -0.5 && x + slot >= label_width && clear(3., label_width) {
          surface = surface.child(
            mono(timecode(t, frame), DIM, 10.5)
              .absolute()
              .left(px(3.))
              .top(px(1.)),
          );
        }
        if x >= -0.5 && x < width {
          surface = surface.child(
            div()
              .absolute()
              .bottom(px(2.))
              .left(px(x))
              .w(px(1.))
              .h(px(if major { 7. } else { 4. }))
              .bg(rgb(if major { DIM } else { EDGE })),
          );
          if major && x + label_width - 2. < width && clear(x + 3., label_width) {
            surface = surface.child(
              mono(timecode(t, frame), SOFT, 10.5)
                .absolute()
                .left(px(x + 3.))
                .top(px(1.)),
            );
          }
        }
      }
      return surface;
    }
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
    let text_width = label.len() as f32 * 6.5;
    if left >= -0.5 && left + text_width + 6. < width && clear(left + 3., text_width) {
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
  fn shot_strip(&self, reference: bool) -> Div {
    let m = &self.model;
    let sizes = self.layout.heights(m);
    let height = sizes.shot;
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
    let selected = if reference && !m.reference_only() {
      m.sequence
        .as_ref()
        .and_then(|id| project.cut_at(id, m.at).ok())
    } else {
      m.timeline_cut()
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
      let room = (cell.width - indent).min(self.layout.width);
      let title = project
        .get(&cut.shot)
        .map_or_else(|_| cut.shot.as_str(), |e| e.name.as_str());
      let mut caption = row()
        .flex_none()
        .h(px(sizes.caption))
        .px(px(if room < 57. { 1. } else { 5. }))
        .gap(px(5.))
        .ml(px(indent))
        .w(px(
          ((cell.width - indent).min(self.layout.width) - 2.).max(1.),
        ))
        .overflow_hidden();
      if cell.overlap {
        let t = cut.transition.as_ref().unwrap();
        caption = caption
          .px(px(3.))
          .gap_1()
          .child(Icon::Blend.draw(color, 14.));
        if room > 115. {
          caption = caption.child(strong(blend_name(t.blend), TEXT, 11.));
        }
        if room > 184. {
          caption = caption
            .child(space())
            .child(mono(seconds(t.duration), color, 10.5));
        }
      } else {
        let ordinal = if room < 20. {
          (i + 1).to_string()
        } else {
          format!("{:02}", i + 1)
        };
        if room < 57. {
          caption = caption.justify_center();
        }
        if room >= 4. + ordinal.len() as f32 * 7. {
          caption =
            caption.child(mono(ordinal, if active { accent } else { SOFT }, 11.).flex_none());
        }
      }
      if !cell.overlap && room >= 57. {
        caption = caption
          .child(strong(
            shot_caption(title, m.sequence.as_ref(), i + 1).to_owned(),
            TEXT,
            11.5,
          ))
          .child(space());
        if room > 185.
          && project.shot(&cut.shot).is_ok_and(|s| {
            s.motion.is_some()
              || s.tracking.is_some()
              || s.focus_target.is_some()
              || project.get(&s.source).is_ok_and(|entry| {
                entry
                  .object
                  .lighting()
                  .is_some_and(|rig| rig.lights.iter().any(|l| !l.intensity.keys().is_empty()))
                  || entry.object.stage().is_some_and(|scene| {
                    !scene.rig.is_empty() || scene.layers.iter().any(|l| l.motion.is_some())
                  })
              })
          })
        {
          caption = caption.child(Icon::Animation.draw(MINT, 13.));
        }
        if room > 148. {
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
      let pictures = self.shot_pictures(project, &cell, sizes.picture());
      let (tag, mut hint) = if cell.overlap {
        let join = cut.transition.as_ref().unwrap();
        (
          if reference { "a-join" } else { "b-join" },
          format!(
            "{} · {} · {}",
            blend_name(join.blend),
            title,
            elapsed(join.duration)
          ),
        )
      } else {
        (
          if reference { "a-shot" } else { "b-shot" },
          format!(
            "{title}    {} – {}",
            elapsed(cut.span.start),
            elapsed(cut.span.end().unwrap_or_default())
          ),
        )
      };
      item = item.child(pictures);
      if let Some(count) = self
        .versions
        .shot_change_count(m, &cut.placement, reference)
      {
        // Mark the placement, even if the entire shot is only a few
        // pixels wide. The strip keeps its original scrub target.
        hint.push_str(&format!(
          "    {} in this shot · Open History to review",
          count_label(count, "change")
        ));
        item = item.child(
          div()
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(px(3.))
            .bg(rgb(AMBER)),
        );
      }
      strip = strip.child(icons::hinted(item, (tag, i), hint.clone()).aria_label(hint));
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
    // Measure the lane viewport. At frame zoom the first cut can
    // extend several screens past the visible part of the track.
    #[cfg(feature = "visual-tests")]
    let strip = div().w_full().flex_none().h(px(height)).child(strip);
    self.trace_control(
      if reference {
        "reference-shots"
      } else {
        "timeline-shots"
      },
      strip,
    )
  }

  fn focus_timeline(&mut self, w: &mut Window, c: &mut Context<Self>) {
    if self.model.source.is_some() {
      self.apply(
        Action::SelectSource {
          layer: None,
          at: None,
          id: None,
        },
        w,
        c,
      );
    }
  }

  /// Keep the inspected placement visible when the inspector is
  /// scrolled to a camera or speed key, or the whole panel is closed.
  fn transition_sides(
    &self,
    pair: crate::model::Overlap<'_>,
    room: f32,
    cx: &mut Context<Self>,
  ) -> Div {
    let m = &self.model;
    let ordinal = m
      .picture_cuts()
      .partition_point(|cut| cut.span.start <= m.at);
    let show_zoom = room >= 730. && m.camera_track.visible();
    let blend = blend_name(pair.transition.blend);
    let mut selector = row()
      .flex_none()
      .gap(px(4.))
      .child(Icon::Blend.draw(BLUE, 15.))
      .when(room >= 890., |r| r.child(txt(blend, BLUE, 11.).mr(px(4.))));
    let selected = m.timeline_cut().map(|cut| &cut.placement);
    for outgoing in [true, false] {
      let (key, label, number, side) = if outgoing {
        ("timeline-outgoing", "outgoing", ordinal - 1, pair.outgoing)
      } else {
        selector = selector.child(Icon::Arrow.draw(SOFT, 12.));
        ("timeline-incoming", "incoming", ordinal, pair.incoming)
      };
      let name = m.timeline_label(&side.shot);
      let active = selected == Some(&side.placement);
      let tint = if active { MINT } else { SOFT };
      let zoom = m.cut_zoom(side).map(camera::zoom_label);
      let mut help = format!("Inspect {label} shot {number:02} · {name}    {blend}");
      if let Some(value) = &zoom {
        help.push_str(&format!(" · Camera {value}"));
      }
      let placement = side.placement.clone();
      let button = clickable(key, help)
        .h(px(22.))
        .px(px(6.))
        .gap(px(4.))
        .rounded(px(4.))
        .bg(rgb(if active { SELECTED } else { DARK }))
        .hover(|b| b.bg(rgb(HOVER)))
        .child(mono(format!("{number:02}"), tint, 11.))
        .when_some(zoom.filter(|_| show_zoom), |b, value| {
          b.child(Icon::Camera.draw(tint, 12.))
            .child(mono(value, tint, 10.5))
        })
        .on_click(cx.listener(move |v, _, w, c| {
          v.apply(
            Action::InspectTransition {
              placement: placement.clone(),
            },
            w,
            c,
          );
        }));
      selector = selector.child(self.trace_control(key, div().flex_none().child(button)));
    }
    selector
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

  fn show_camera_lane(&self) -> bool {
    let m = &self.model;
    !self.mixing()
      && (m.camera_track.visible()
        || (m.source.is_none() && self.framing.report(m).is_some_and(|r| !r.spans.is_empty())))
  }

  pub(super) fn timeline(&self, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let source = m.source.is_some();
    let layout = self.layout;
    let sizes = layout.heights(m);
    let compact = sizes.compact;
    let gap = sizes.gap;
    let audio_h = sizes.audio;
    let shot_h = sizes.shot;
    let pair = m.shared_timeline();
    let listen_a = m.time_compare() && self.audition == Audition::A;
    let label = layout.label;
    let x0 = layout.origin();
    let width = layout.width;
    let duration = m.total();
    let mut header = row()
      .w_full()
      .h(px(sizes.header()))
      .flex_none()
      .gap_2()
      .child(Icon::Video.draw(MINT, 16.))
      .when(!source || width >= 900. || m.sequence.is_none(), |bar| {
        bar.child(strong("Sequence", TEXT, 12.).flex_none())
      });
    if let Some(id) = &m.sequence {
      let name = m
        .sequence_project()
        .get(id)
        .map_or_else(|_| id.to_string(), |e| e.name.clone());
      header = header
        .child(icons::hinted(
          txt(name.clone(), SOFT, 12.),
          "timeline-name",
          format!("Sequence · {name}"),
        ))
        .child(rule());
      if let Some(cuts) = m.reference_cuts().filter(|_| !source && !m.preview_pair()) {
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
        header =
          header.child(txt(count_label(m.picture_cuts().len(), "shot"), SOFT, 11.).flex_none());
      }
    }
    if !source && !self.mixing() && !m.reference_only() {
      header = header.child(self.scene_header(compact || width < 960., cx));
    }
    let alignment =
      !source && m.reference_cuts().is_some() && !m.reference_only() && !m.preview_pair();
    if !source && let Some(pair) = m.timeline_overlap() {
      let reserved =
        if m.scene_lanes.is_some() { 270. } else { 0. } + if alignment { 155. } else { 0. };
      let room = width - reserved;
      if room >= 570. {
        header = header
          .child(rule())
          .child(self.transition_sides(pair, room, cx));
      }
    }
    if source {
      header = header.child(self.source_header(cx));
    }
    header = header.child(space());
    if alignment {
      header = header.child(self.alignment_picker(cx)).child(space());
    }
    let grid = crate::timeline::sequence_grid(m, m.reference_only());
    let length = if let Some(step) = grid {
      let frames = sequence_frames(duration, step);
      let hint = format!("{frames} frames · {} elapsed", elapsed(duration));
      icons::hinted(div(), "sequence-duration", hint)
        .flex_none()
        .child(mono(frame_stamp(frames, step), SOFT, 11.))
        .into_any_element()
    } else {
      mono(seconds(duration), SOFT, 11.).into_any_element()
    };
    header = header.child(length).child(rule());
    if duration > Time::ZERO {
      header = header.child(self.timeline_scale(cx));
    }
    let track = |icon: Icon, text: &'static str, h: f32, color: u32| {
      row()
        .h(px(h))
        .gap_2()
        .child(icon.draw(color, 15.))
        .child(strong(text, SOFT, 11.))
    };
    let value_track =
      |icon: Icon, name: &'static str, value: Option<String>, height: f32, color: u32| {
        let line = (height * 0.5).min(12.);
        let body = column()
          .child(strong(name, SOFT, 10.5).line_height(px(line)))
          .child(mono(value.unwrap_or_else(|| "—".to_owned()), color, 11.).line_height(px(line)));
        row()
          .h(px(height))
          .gap_2()
          .child(icon.draw(color, 15.))
          .child(body)
      };
    let person = m.compared_person().filter(|_| !self.mixing());
    let show_camera = self.show_camera_lane();
    let zoom = show_camera.then(|| m.camera_zoom()).flatten();
    let show_lens = show_camera && m.lens_open();
    let lens = show_lens.then(|| m.timeline_lens()).flatten();
    let camera_h = sizes.camera;
    let speed_h = sizes.speed;
    let audio_rows = self.mix_rows(compact);
    let lane_h = if compact { 24. } else { 30. };
    let speed_total = if self.mixing() {
      0.
    } else {
      sizes.speed_height(m.speed_track.rows.len())
    };
    let timing = (speed_total > 0.)
      .then(|| m.timeline_timing())
      .flatten()
      .map(|i| i.timing);
    let lanes = m.scene_lanes.as_ref().filter(|_| !self.mixing() && !source);
    let (scene_lane_h, max_rows) = self.scene_lane_dimensions();
    let scene_h = lanes.map_or(0, |l| l.rows.len().min(max_rows)) as f32 * scene_lane_h;
    let overlays = if self.mixing() || lanes.is_some() {
      0
    } else {
      m.overlay_rows.len().min(sizes.layers)
    };
    let overlay_lane_h = sizes.overlay();
    let overlay_h = overlays as f32 * overlay_lane_h;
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
      // Match the ruler and the first gap in the track column.
      .pt(px(23. + gap))
      .gap(px(gap))
      .when(pair, |col| {
        col.child(self.order_track(ShotSide::A, "A · Shots", shot_h, cx))
      })
      .child(self.order_track(
        ShotSide::B,
        if pair { "B · Shots" } else { "Shots" },
        shot_h,
        cx,
      ))
      .when_some(person, |col, id| {
        col.child(self.crossing_label(id, sizes.crossings(), cx))
      })
      .when(show_camera, |col| {
        let label = if m.reference_only() {
          "A · Cam"
        } else if pair {
          "B · Cam"
        } else {
          "Camera"
        };
        let title = value_track(
          Icon::Camera,
          label,
          zoom.map(camera::zoom_label),
          camera_h,
          MINT,
        );
        if !m.camera_track.optics.available {
          return col.child(title);
        }
        let toggle = clickable("lens-curves", camera::lens_hint(show_lens))
          .h(px(camera_h))
          .w(px(layout.label - 2.))
          .rounded(px(4.))
          .hover(|s| s.bg(rgb(HOVER)))
          .child(title.gap(px(4.)))
          .child(space())
          .child(
            if show_lens { Icon::Down } else { Icon::Arrow }
              .draw(if show_lens { MINT } else { SOFT }, 13.),
          )
          .on_click(
            cx.listener(move |v, _, w, c| v.apply(Action::LensCurves { open: !show_lens }, w, c)),
          );
        col.child(self.trace_control("lens-curves", div().flex_none().child(toggle)))
      })
      .when(show_lens, |col| {
        let focus = lens.map(|lens| camera::FOCUS.format(lens.focus_distance));
        let aperture = lens.map(|lens| camera::PUPIL.format(lens.aperture));
        let focus_title = if m
          .timeline_cut()
          .and_then(|cut| m.sequence_project().shot(&cut.shot).ok())
          .is_some_and(|shot| shot.focus_target.is_some())
        {
          "Focus distance in scene units · Following a target"
        } else {
          "Focus distance from the camera in scene units"
        };
        let title = self
          .marked_title(camera_h, focus.as_deref(), focus_title, cx)
          .unwrap_or_else(|| {
            div().flex_none().child(icons::hinted(
              value_track(Icon::Focus, "Focus", focus, camera_h, camera::FOCUS.tint),
              "timeline-focus-title",
              focus_title,
            ))
          });
        col.child(title).child(icons::hinted(
          value_track(
            Icon::Aperture,
            "Aperture",
            aperture,
            camera_h,
            camera::PUPIL.tint,
          ),
          "timeline-aperture-title",
          "Pupil diameter in scene units · Zero disables defocus",
        ))
      })
      .when(speed_total > 0., |col| {
        let label = if m.reference_only() {
          "A · Rate"
        } else if pair {
          "B · Rate"
        } else {
          "Speed"
        };
        let speed = timing.map(retime::label);
        col.child(value_track(Icon::Clock, label, speed, speed_total, AMBER))
      })
      .when(overlays > 0, |col| {
        let name = if m.reference_only() {
          "A · Layers"
        } else if pair {
          "B · Layers"
        } else {
          "Overlays"
        };
        let total = m.overlay_rows.len();
        if total > overlays {
          let offset = f32::from(self.overlay_scroll.0.borrow().base_handle.offset().y);
          let start = ((-offset / overlay_lane_h).round() as usize).min(total - overlays);
          col.child(
            column()
              .h(px(overlay_h))
              .justify_center()
              .gap(px(if overlays == 1 { 0. } else { 4. }))
              .child(track(Icon::Layers, name, 16., 0xdbc1ff))
              .child(mono(
                format!("{}–{} / {}", start + 1, start + overlays, total),
                SOFT,
                10.,
              )),
          )
        } else {
          col.child(track(Icon::Layers, name, overlay_h, 0xdbc1ff))
        }
      })
      .when(scene_h > 0., |col| {
        col.child(div().flex_none().h(px(scene_h)))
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
      let start = ((n as f32 * self.model.viewport.start / extent) as usize).min(n);
      let end = ((n as f32 * (self.model.viewport.start + 1. / self.model.viewport.zoom) / extent)
        .ceil() as usize)
        .min(n);
      audio = audio.child(plots::waveform(wave.data[start..end].to_vec(), color));
    }
    let hint = self.curve_hint(show_camera);
    let mut tracks = column()
      .relative()
      .w(px(width))
      .flex_none()
      .overflow_hidden()
      .gap(px(gap))
      .child(self.trace_control(
        "timeline-ruler",
        div().w_full().flex_none().child(ruler(
          layout,
          duration,
          grid,
          m.shot_loop().map(|cut| cut.span),
          hint.as_ref(),
        )),
      ))
      .when(pair, |col| col.child(self.shot_strip(true)))
      .child(self.shot_strip(false))
      .when_some(person, |col, id| {
        col.child(self.crossing_track(id, sizes.crossings(), cx))
      })
      .when(show_camera || speed_total > 0., |col| {
        let lanes = column()
          .w_full()
          .flex_none()
          .gap(px(gap))
          .when(show_camera, |c| {
            c.child(self.camera_lane(camera::ZOOM, camera_h, zoom, cx))
          })
          .when(show_lens, |c| {
            c.child(self.camera_lane(camera::FOCUS, camera_h, lens.map(|l| l.focus_distance), cx))
              .child(self.camera_lane(camera::PUPIL, camera_h, lens.map(|l| l.aperture), cx))
          })
          .when(speed_total > 0., |c| {
            c.child(self.speed_tracks(speed_h, timing.map(|t| t.speed as f32), cx))
          });
        col.child(self.read_curves(lanes, cx))
      })
      .when(overlays > 0, |col| {
        let group = div()
          .w_full()
          .h(px(overlay_h))
          .flex_none()
          .when(m.overlay_rows.len() > overlays, |d| {
            d.on_scroll(navigation::list_scroll)
          })
          .child(self.overlay_tracks(overlay_h, overlay_lane_h, cx));
        col.child(self.trace_control("timeline-overlays", group))
      })
      .when(scene_h > 0., |col| {
        col.child(div().flex_none().h(px(scene_h)))
      })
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
      // Keep the hit position while painting the handle in the tick band.
      let x = if (0.0..=width).contains(&x) {
        x.min((width - 1.5).max(0.))
      } else {
        x
      };
      let handle = if (0.0..=width).contains(&x) {
        (x - 3.5).clamp(0., (width - 8.).max(0.)) - x
      } else {
        -3.5
      };
      let cursor = div()
        .absolute()
        .top(px(15.))
        .bottom_0()
        .w(px(1.5))
        .left(px(x))
        .bg(rgb(RED))
        .child(
          div()
            .absolute()
            .top_0()
            .left(px(handle))
            .w(px(8.))
            .h(px(8.))
            .bg(rgb(RED))
            .rounded(px(2.)),
        );
      tracks = tracks
        .child(cursor)
        .children(hint.map(|h| h.overlay))
        .children(self.comment_marks(layout, duration, cx))
        .cursor_pointer()
        .on_mouse_down(
          MouseButton::Left,
          cx.listener(move |v, e: &gpui::MouseDownEvent, w, c| {
            v.focus_timeline(w, c);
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
      .px(px(Layout::MARGIN))
      .pb(px(sizes.bottom))
      .child(header)
      .child(
        row()
          .relative()
          .items_start()
          .on_scroll(cx.listener(Self::scroll_timeline))
          .child(Self::timeline_pinch(cx))
          .child(labels)
          .child(tracks)
          .when(scene_h > 0., |base| {
            base.child(
              div()
                .absolute()
                .left_0()
                .bottom(px(audio_h + gap))
                .w_full()
                .h(px(scene_h))
                .when(lanes.is_some_and(|l| l.rows.len() > max_rows), |d| {
                  d.on_scroll(navigation::list_scroll)
                })
                .child(self.scene_rows(scene_h, scene_lane_h, cx)),
            )
          }),
      )
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_elide_the_matching_position_on_this_sequence() {
    let sequence: Id = "trip".parse().unwrap();
    let label = |name: &'static str| shot_caption(name, Some(&sequence), 3);
    assert_eq!(label("trip03 · River"), "River");
    assert_eq!(label("03 · River"), "River");
    assert_eq!(label("trip02 · River"), "trip02 · River");
    assert_eq!(label("branch03 · River"), "branch03 · River");
    assert_eq!(label("trip03 · "), "trip03 · ");
    assert_eq!(label("03 Lakes"), "03 Lakes");
  }
}
