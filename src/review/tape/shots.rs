//! Two projections of the sequence, using the shot index shared with the
//! Program browser. No clips are split at these boundaries. The time ruler
//! and scrubbing share a single, half-open interval of sequence time.
use super::*;
use crate::render::View;
use crate::review::studio::observer::TimelineMode;
use std::ops::Range;

mod rows;
mod scrub;
mod strip;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Focus {
  row: usize,
  span: Range<u64>,
}

impl Focus {
  fn local(&self, position: u64) -> u64 {
    position.clamp(self.span.start, self.span.end) - self.span.start
  }
}

#[derive(Default)]
pub(super) struct Navigation {
  // Keep a manual horizontal browse independent of the playhead. Follow again
  // as soon as the user seeks, changes tabs or resumes playback.
  browse: Option<(usize, usize)>,
  scroll: f32,
  // The strip can advance between the two clicks on a very short shot.
  clicked: Option<(usize, String)>,
  scrub: Option<scrub::Scrub>,
}

impl SourceTape {
  pub(in crate::review) fn cancel_shot_scrub(&mut self) {
    self.shot_navigation.scrub = None;
  }

  pub(super) fn scrubbing_shot(&self) -> bool {
    self.shot_navigation.scrub.is_some()
  }
}

impl Review {
  pub(in crate::review) fn sequence_timeline_mode(&self) -> TimelineMode {
    if self.preview.is_none()
      || self.comparison.active()
      || self.comparing_versions()
      || self.tape.timing().is_empty()
    {
      return TimelineMode::Tracks;
    }
    self.review_settings().timeline_mode
  }

  fn focused_shot(&self) -> Option<Focus> {
    let timing = self.tape.timing();
    let t = self
      .tape_position()
      .min(timing.duration_ms().saturating_sub(1));
    let (row, _) = timing.at(t)?;
    let span = timing.dominant_range(row);
    (!span.is_empty()).then_some(Focus { row, span })
  }

  pub(in crate::review) fn shot_window(&self) -> Option<Viewport> {
    if self.sequence_timeline_mode() != TimelineMode::Shot {
      return None;
    }
    let range = self.focused_shot()?.span;
    Some(Viewport::interval(self.tape.duration(), range))
  }

  pub(in crate::review) fn describe_shot(&self) -> serde_json::Value {
    use serde_json::json;
    if self.preview.is_none() || self.comparing_versions() {
      return serde_json::Value::Null;
    }
    let Some(f) = self.focused_shot() else {
      return serde_json::Value::Null;
    };
    let key = self.tape.shot_key(f.row);
    let id = self.shot_id(key);
    let range = &f.span;
    let mut state = json!({
      "number":f.row+1,"count":self.visible.len(),"shot_id":id,
      "looping":self.studio.looped_shot()==Some(f.row),
      "title":self.shot_caption(id).unwrap_or_else(||self.shot_title(key)),
      "local_ms":f.local(self.tape_position()),
      "start_ms":range.start,"end_ms":range.end,"duration_ms":range.end-range.start
    });
    if self.sequence_timeline_mode() != TimelineMode::Tracks {
      let outline = self.program_outline();
      if let Some(s) = outline.shots.get(f.row) {
        state["chapter"] = json!(s.chapter);
        state["input_count"] = json!(s.inputs.len());
        state["scene_camera_keys"] = json!(s.camera_keys);
        state["shot_camera_keys"] =
          json!(self.shot_key_times(f.row, studio::Section::Camera).len());
        state["tracks"] = json!(
          s.inputs
            .iter()
            .map(|i| i.number)
            .collect::<std::collections::BTreeSet<_>>()
        );
        state["shared_placements"] = json!(
          s.inputs
            .iter()
            .filter(|i| i.source_interval.start < range.start || i.source_interval.end > range.end)
            .filter_map(|i| i.placement_id.as_ref())
            .collect::<Vec<_>>()
        );
      }
    }
    state
  }

  // Audition just this shot, preserving any explicit in/out marks.
  pub(in crate::review) fn loop_shot(
    &mut self,
    shot_id: Option<&str>,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_sequence_seek()?;
    if !self.supports_perspectives() {
      return Err("Return to a single sequence to loop a shot.".into());
    }
    let row = match shot_id {
      Some(id) => self.agent_row(None, Some(id))?,
      None => self.focused_shot().ok_or("No shot at the playhead.")?.row,
    };
    if self.studio.looped_shot() == Some(row) {
      return Ok(());
    }
    let span = self.tape.timing().dominant_range(row);
    if span.is_empty() {
      return Err("This shot has no visible interval.".into());
    }
    self.clear_shot_navigation();
    self.clear_skim(cx);
    self.audition_monitor(span, Audition::Loop, studio::MonitorTarget::Shot(row), cx);
    Ok(())
  }

  fn shot_loop_button(&self, cx: &Context<Self>) -> Stateful<Div> {
    let active = self.studio.looped_shot().is_some();
    let enabled = active || (self.supports_perspectives() && self.require_sequence_seek().is_ok());
    let tip = if active {
      "Stop looping this shot"
    } else if enabled {
      "Loop this shot · Keep the timeline in and out points"
    } else {
      "Return to a single sequence to loop a shot"
    };
    let b = icon_button("shot-loop", Icon::Loop, active, tip).w(px(25.));
    #[cfg(feature = "visual-tests")]
    let b = b.child(self.measure_monitor("shot-loop"));
    if !enabled {
      return b.opacity(0.35).cursor_default();
    }
    b.on_click(cx.listener(|v, _, window, cx| {
      if v.studio.looped_shot().is_some() {
        v.pause_monitor(cx);
      } else if let Err(message) = v.loop_shot(None, cx) {
        v.status = Some(message);
        cx.notify();
      }
      v.focus_player(window, cx);
    }))
  }

  fn change_timeline_mode(&mut self, mode: TimelineMode, cx: &mut Context<Self>) {
    if !self.can_resize_timeline() {
      return;
    }
    self.set_timeline_collapsed(false, cx);
    let mut settings = self.review_settings();
    settings.timeline_mode = mode;
    self.apply_review_settings(settings, false, cx);
  }

  pub(in crate::review) fn clear_shot_navigation(&mut self) {
    self.tape.shot_navigation = Default::default();
    self.tape.hover = None;
  }

  fn visit_shot(&mut self, row: usize, enter: bool, window: &mut Window, cx: &mut Context<Self>) {
    if row >= self.visible.len() || self.require_sequence_seek().is_err() {
      return;
    }
    let span = self.tape.timing().dominant_range(row);
    if span.is_empty() {
      return;
    }
    self.clear_shot_navigation();
    self.clear_skim(cx);
    if enter {
      self.change_timeline_mode(TimelineMode::Shot, cx)
    }
    if !enter || !span.contains(&self.tape_position()) {
      self.seek_tape(span.start, self.transport_rate(), cx)
    }
    self.focus_player(window, cx);
    cx.notify();
  }

  pub(in crate::review::tape) fn timeline_modes(&self, width: Pixels, cx: &Context<Self>) -> Div {
    let mode = self.sequence_timeline_mode();
    let button =
      |id: &'static str, to: TimelineMode, icon: Icon, label: &'static str, tip: &'static str| {
        let b = icon_button(id, icon, mode == to, tip)
          .aria_label(label)
          .w(px(if width < px(880.) { 23. } else { 27. }));
        #[cfg(feature = "visual-tests")]
        let b = b.child(self.measure_monitor(id));
        b.on_click(cx.listener(move |v, _, w, cx| {
          v.change_timeline_mode(to, cx);
          v.focus_player(w, cx);
        }))
      };
    div()
      .flex_none()
      .flex()
      .items_center()
      .gap(px(1.))
      .pr(px(4.))
      .border_r_1()
      .border_color(rgb(BORDER))
      .child(button(
        "timeline-tracks",
        TimelineMode::Tracks,
        Icon::Timelines,
        "Tracks",
        "Tracks · Edit the full sequence",
      ))
      .child(button(
        "timeline-shots",
        TimelineMode::Shots,
        Icon::Filmstrip,
        "Shots",
        "Shots · Browse the cut, camera and music",
      ))
      .child(button(
        "timeline-shot-detail",
        TimelineMode::Shot,
        Icon::Shot,
        "Shot detail",
        "Shot detail · Follow the current shot, its layers and local time",
      ))
      .when(
        width >= px(1210.) || mode != TimelineMode::Tracks && width >= px(740.),
        |d| {
          d.child(
            div()
              .pl(px(3.))
              .w(px(if mode == TimelineMode::Tracks {
                49.
              } else {
                70.
              }))
              .text_size(px(11.))
              .text_color(rgb(ACCENT))
              .child(match mode {
                TimelineMode::Tracks => "Tracks",
                TimelineMode::Shots => "Shots",
                TimelineMode::Shot => "Shot detail",
              }),
          )
        },
      )
  }

  fn shot_header(&self, f: &Focus, width: Pixels, local: bool, cx: &Context<Self>) -> Div {
    let outline = self.program_outline();
    let shot = &outline.shots[f.row];
    let count = outline.shots.len();
    let arrow = |id: &'static str, icon: Icon, row: Option<usize>, tip: &'static str| {
      let b = icon_button(id, icon, false, tip).w(px(25.));
      #[cfg(feature = "visual-tests")]
      let b = b.child(self.measure_monitor(id));
      match row {
        None => b.opacity(0.3).cursor_default(),
        Some(row) => b.on_click(cx.listener(move |v, _, w, cx| v.visit_shot(row, false, w, cx))),
      }
    };
    let interval = &f.span;
    let time = if local {
      f.local(self.tape_position())
    } else {
      self.tape_position()
    };
    let end = if local {
      interval.end - interval.start
    } else {
      self.tape.duration()
    };
    let clock = match (local, width >= px(980.)) {
      (true, true) => "Shot time",
      (true, false) => "Shot",
      (false, true) => "Sequence time",
      (false, false) => "Sequence",
    };
    let title = if shot.chapter.is_empty() {
      shot.title.clone()
    } else {
      format!("{}   /   {}", shot.chapter, shot.title)
    };
    let help = format!(
      "{}    {} – {}\n{title}",
      shot.shot_id,
      playhead::format(interval.start),
      playhead::format(interval.end)
    );
    div()
      .flex_none()
      .flex()
      .items_center()
      .gap(px(5.))
      .h(px(35.))
      .child(self.timeline_modes(width, cx))
      .child(arrow(
        "shot-prev",
        Icon::Previous,
        f.row.checked_sub(1),
        "Previous shot",
      ))
      .child(
        timecode(format!("{:02} / {count}", f.row + 1))
          .text_size(px(12.))
          .text_color(rgb(ACCENT)),
      )
      .child(arrow(
        "shot-next",
        Icon::Next,
        (f.row + 1 < count).then_some(f.row + 1),
        "Next shot",
      ))
      .child(self.shot_loop_button(cx))
      .child(
        div()
          .id("shot-caption")
          .flex_1()
          .min_w(px(0.))
          .truncate()
          .text_size(px(12.))
          .text_color(rgb(TEXT))
          .child(title)
          .tooltip(hint(help)),
      )
      .child(self.shot_inputs_button(shot.inputs.len(), width >= px(810.), false, cx))
      .child(div().mx_1().w(px(1.)).h(px(16.)).bg(rgb(BORDER)))
      .child(div().text_size(px(11.)).text_color(rgb(MUTED)).child(clock))
      .child(
        timecode(playhead::format(time))
          .text_size(px(12.))
          .text_color(rgb(if local { GOLD } else { TEXT })),
      )
      .when(width >= px(560.), |h| {
        h.child(
          timecode(format!("/ {}", playhead::format(end)))
            .text_size(px(11.))
            .text_color(rgb(MUTED)),
        )
      })
  }

  pub(super) fn shot_timeline(
    &self,
    width: Pixels,
    screen: Pixels,
    window: &Window,
    cx: &Context<Self>,
  ) -> Option<Div> {
    let mode = self.sequence_timeline_mode();
    if mode == TimelineMode::Tracks {
      return None;
    }
    let f = self.focused_shot()?;
    let local = mode == TimelineMode::Shot;
    let inner = (f32::from(width) - 36.).max(lanes::GUTTER + 1.);
    let track = inner - lanes::GUTTER;
    let compact = screen < px(750.);
    let mut panel = div()
      .flex_none()
      .flex()
      .flex_col()
      .px(px(18.))
      .pb(px(8.))
      .border_t_1()
      .border_color(rgb(BASE))
      .bg(rgb(0x16191d))
      .child(self.shot_header(&f, width, local, cx));
    if local {
      panel = panel.children(self.scene_lanes(lanes::GUTTER, track, screen, window, cx));
    } else {
      panel = panel
        .child(self.shot_strip(&f, inner, compact, window, cx))
        .children(self.shot_chapters(&f, track, cx));
    }
    Some(
      panel
        .child(self.shot_lanes(&f, track, local, compact, window, cx))
        .when(self.studio.playback_options, |d| {
          d.child(self.playback_options_bar(width, cx))
        }),
    )
  }
}
