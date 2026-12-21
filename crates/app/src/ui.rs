pub mod field;
mod find;
mod folders;
mod icons;
mod media;
mod mix;
mod monitor;
mod panels;
mod plots;
mod proxies;
mod resolution;
mod retime;
mod timeline;

pub use panels::{InspectorScrolls, VisibleThumbnails};

use crate::{
  control::Action,
  model::{LayerMode, LayerScope, Mode, ReferenceSource, Scope},
  preview::{Overlay, Still},
  review::Review,
};
use gpui::{
  Bounds, Context, Div, ElementId, FontWeight, MouseButton, MouseMoveEvent, PathBuilder, Pixels,
  SharedString, Stateful, Window, canvas, div, fill, point, prelude::*, px, rgb, rgba, size,
};
use icons::{Icon, button, clickable, icon};
use review_core::{Id, MediaKind, Object, Time};

const BG: u32 = 0x101114;
const PANEL: u32 = 0x1a1c21;
const HEADER: u32 = 0x1f2127;
const RAISED: u32 = 0x282b32;
const HOVER: u32 = 0x353942;
const EDGE: u32 = 0x33363e;
const DARK: u32 = 0x0c0d10;
const TEXT: u32 = 0xe9edf4;
const SOFT: u32 = 0xa6adba;
const DIM: u32 = 0x838c9b;
const MINT: u32 = 0x63e6cb;
const SELECTED: u32 = 0x23403f;
const BLUE: u32 = 0x8bb5fa;
const AMBER: u32 = 0xffba78;
const RED: u32 = 0xff836e;

fn row() -> Div {
  div().flex().flex_row().items_center().min_w_0()
}
fn column() -> Div {
  div().flex().flex_col().min_w_0().min_h_0()
}
fn space() -> Div {
  div().flex_1()
}
fn rule() -> Div {
  div().w(px(1.)).h(px(16.)).bg(rgb(EDGE)).flex_none()
}
fn txt(label: impl Into<SharedString>, color: u32, points: f32) -> Div {
  div()
    .text_size(px(points))
    .text_color(rgb(color))
    .min_w_0()
    .truncate()
    .child(label.into())
}
fn strong(label: impl Into<SharedString>, color: u32, points: f32) -> Div {
  txt(label, color, points).font_weight(FontWeight::SEMIBOLD)
}
fn mono(label: impl Into<SharedString>, color: u32, points: f32) -> Div {
  txt(label, color, points).font_family("Menlo")
}
fn card(label: impl Into<SharedString>, color: u32, bg: u32) -> Div {
  strong(label, color, 10.)
    .bg(rgb(bg))
    .rounded(px(4.))
    .px(px(6.))
    .py(px(2.))
    .flex_none()
}
fn blend_name(blend: review_core::Blend) -> &'static str {
  use review_core::{Blend, Direction};
  match blend {
    Blend::Dissolve => "Dissolve",
    Blend::Wipe { direction, .. } => match direction {
      Direction::Left => "Wipe left",
      Direction::Right => "Wipe right",
      Direction::Up => "Wipe up",
      Direction::Down => "Wipe down",
    },
  }
}
pub(crate) fn byte_count(bytes: u64) -> String {
  let mut n = bytes as f64;
  for unit in ["B", "KiB", "MiB", "GiB", "TiB"] {
    if n < 1024. || unit == "TiB" {
      return if unit == "B" {
        format!("{bytes} B")
      } else {
        format!("{n:.1} {unit}")
      };
    }
    n /= 1024.;
  }
  unreachable!()
}

fn count_label(count: usize, noun: &str) -> String {
  format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}
fn seconds(time: Time) -> String {
  let value = time.as_seconds();
  let centis = (value * 100.).round() as u64;
  let min = centis / 6000;
  if min == 0 {
    format!("{value:.2} s")
  } else if min < 60 {
    format!("{min:02}:{:02}.{:02}", (centis / 100) % 60, centis % 100)
  } else {
    format!(
      "{}:{:02}:{:02}.{:02}",
      min / 60,
      min % 60,
      (centis / 100) % 60,
      centis % 100
    )
  }
}
fn elapsed(time: Time) -> String {
  let ms = (time.as_seconds() * 1000.).round() as u64;
  let s = ms / 1000;
  if s >= 3600 {
    format!(
      "{}:{:02}:{:02}.{:03}",
      s / 3600,
      s / 60 % 60,
      s % 60,
      ms % 1000
    )
  } else {
    format!("{:02}:{:02}.{:03}", s / 60, s % 60, ms % 1000)
  }
}
fn timecode(time: Time, step: Time) -> String {
  let rate = (1. / step.as_seconds()).round().max(1.) as u64;
  let n = time.index_of(step).unwrap_or_default();
  let s = n / rate;
  if s >= 3600 {
    format!(
      "{:02}:{:02}:{:02}:{:02}",
      s / 3600,
      s / 60 % 60,
      s % 60,
      n % rate
    )
  } else {
    format!("{:02}:{:02}:{:02}", s / 60, s % 60, n % rate)
  }
}

impl Review {
  fn header(&self, width: f32, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let label = m
      .sequence
      .as_ref()
      .map(|id| {
        m.sequence_project()
          .get(id)
          .map_or_else(|_| id.to_string(), |e| e.name.clone())
      })
      .unwrap_or_else(|| "No sequence".into());
    let count = m
      .project
      .entries()
      .filter(|(_, e)| matches!(e.object, Object::Sequence(_)))
      .count();
    let mut identity = row()
      .gap_2()
      .child(Icon::Shot.draw(MINT, 20.))
      .child(strong(label, TEXT, 15.));
    if count > 1 || (m.reference_only() && count > 0) {
      identity = identity.child(
        icon(
          "sequences",
          Icon::Down,
          "Choose sequence",
          self.sequence_menu,
        )
        .on_click(cx.listener(|v, _, _, cx| {
          v.sequence_menu = !v.sequence_menu;
          cx.notify();
        })),
      );
    }
    let mut bar = row()
      .flex_none()
      .h(px(50.))
      .bg(rgb(HEADER))
      .px(px(14.))
      .gap(px(10.))
      .border_b_1()
      .border_color(rgb(DARK))
      .child(button(
        cx,
        "library",
        Icon::PanelLeft,
        "Toggle library    ⌘1",
        self.show_library,
        Action::LibraryPanel {
          open: !self.show_library,
        },
      ))
      .child(rule())
      .child(
        icon(
          "open-work",
          Icon::Folder,
          if self.opening {
            "Opening working file…"
          } else {
            "Open working file    ⌘O"
          },
          self.opening,
        )
        .on_click(cx.listener(|v, _, _, cx| v.choose_working(cx))),
      )
      .child(identity);
    if let Some(id) = &m.sequence
      && let Ok(seq) = m.sequence_project().sequence(id)
    {
      let rate = 1. / seq.frame_duration.as_seconds();
      let rate = if rate.fract().abs() < 0.001 {
        format!("{rate:.0}")
      } else {
        format!("{rate:.2}")
      };
      bar = bar.child(txt(
        format!(
          "{} × {}   /   {} fps",
          seq.size.width, seq.size.height, rate
        ),
        SOFT,
        12.,
      ));
    }
    let agent = if self.server.is_some() { MINT } else { DIM };
    let saved = !m.status.dirty && m.info.is_some();
    let state = if saved {
      "Published"
    } else if m.status.dirty {
      "Working copy"
    } else {
      "Detached"
    };
    bar
      .child(space())
      .when(width > 1080., |b| {
        b.child(row().gap_1().child(Icon::Agent.draw(agent, 16.)).child(txt(
          if self.server.is_some() {
            "Agent ready"
          } else {
            "Local"
          },
          SOFT,
          11.,
        )))
        .child(rule())
      })
      .child(self.comments_button(width, cx))
      .child(
        clickable("version", "Inspect project history")
          .gap(px(7.))
          .px_2()
          .h(px(30.))
          .rounded(px(5.))
          .hover(|s| s.bg(rgb(HOVER)))
          .child(Icon::History.draw(if self.history_open() { MINT } else { SOFT }, 16.))
          .child(strong(m.revision_name(m.status.base), TEXT, 12.).max_w(px(135.)))
          .child(card(
            state,
            if saved { MINT } else { AMBER },
            if saved { SELECTED } else { 0x463524 },
          ))
          .on_click(cx.listener(|v, _, w, c| {
            v.apply(
              Action::HistoryPanel {
                open: !v.history_open(),
              },
              w,
              c,
            )
          })),
      )
      .child(rule())
      .child(button(
        cx,
        "inspector",
        Icon::PanelRight,
        "Toggle inspector    ⌘3",
        self.show_inspector,
        Action::InspectorPanel {
          open: !self.show_inspector,
        },
      ))
  }

  fn sequences(&self, cx: &mut Context<Self>) -> Div {
    let mut list = column()
      .absolute()
      .top(px(45.))
      .left(px(54.))
      .p_1()
      .w(px(245.))
      .bg(rgb(RAISED))
      .border_1()
      .border_color(rgb(EDGE))
      .rounded(px(8.))
      .shadow_lg();
    for (i, (id, entry)) in self.model.project.entries().enumerate() {
      if !matches!(entry.object, Object::Sequence(_)) {
        continue;
      }
      let target = id.clone();
      list = list.child(
        clickable(("choose-sequence", i), entry.name.clone())
          .w_full()
          .h(px(32.))
          .px_2()
          .rounded(px(4.))
          .hover(|s| s.bg(rgb(HOVER)))
          .child(txt(entry.name.clone(), TEXT, 12.))
          .child(space())
          .when(self.model.sequence.as_ref() == Some(id), |b| {
            b.child(Icon::Check.draw(MINT, 15.))
          })
          .on_click(cx.listener(move |v, _, w, c| {
            v.apply(Action::SelectSequence { id: target.clone() }, w, c)
          })),
      );
    }
    list
  }

  fn keyboard(&mut self, event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
    let key = event.keystroke.key.as_str();
    let cmd = event.keystroke.modifiers.platform;
    if self.proxies.open {
      self.proxies.close();
      cx.notify();
      if key == "escape" {
        return;
      }
    }
    if self.quality_menu {
      self.quality_menu = false;
      cx.notify();
      if key == "escape" {
        return;
      }
    }
    if cmd && key == "o" {
      self.choose_working(cx);
      return;
    }
    if cmd && key == "q" {
      cx.quit();
      return;
    }
    if cmd && key == "w" {
      window.remove_window();
      return;
    }
    if self.comment_focused(window, cx) || self.find_key(key, cmd, window, cx) {
      return;
    }
    if cmd
      && key == "z"
      && self.history_open()
      && self.show_inspector
      && self.model.reference.is_none()
    {
      let redo = event.keystroke.modifiers.shift;
      if !self.versions.busy()
        && if redo {
          self.model.status.can_redo
        } else {
          self.model.status.can_undo
        }
      {
        let op = if redo {
          crate::versions::Write::Redo
        } else {
          crate::versions::Write::Undo
        };
        self.working_action(op, self.model.status.token, cx);
      }
      return;
    }
    let action = match (cmd, key) {
      (true, "1") => Action::LibraryPanel {
        open: !self.show_library,
      },
      (true, "3") => Action::InspectorPanel {
        open: !self.show_inspector,
      },
      (false, "c") if !event.keystroke.modifiers.alt && !event.keystroke.modifiers.control => {
        window.prevent_default();
        self.new_comment(false, window, cx);
        return;
      }
      (false, "z") if self.can_zoom_monitor() => Action::MonitorZoom {
        scale: self.image_zoom.scale.toggle(),
        center: None,
      },
      (false, "escape") if self.image_zoom.scale != crate::magnify::Scale::Fit => {
        Action::MonitorZoom {
          scale: crate::magnify::Scale::Fit,
          center: None,
        }
      }
      (false, "-" | "=" | "+" | "0") => {
        let factor = match key {
          "-" => 0.5,
          "0" => 0.,
          _ => 2.,
        };
        let next = self
          .viewport
          .centered(crate::timeline::fraction(&self.model), factor);
        Action::Timeline {
          zoom: next.zoom,
          start: next.start,
        }
      }
      (false, "space" | "left" | "right" | "l" | "m") if self.model.duration() == Time::ZERO => {
        return;
      }
      (false, "space") => {
        if self.transport.playing() {
          Action::Pause {}
        } else {
          Action::Play {}
        }
      }
      (false, "left" | "right") => Action::Step {
        forward: key == "right",
      },
      (false, "p") if self.can_show_trails() => Action::MotionTrails {
        enabled: !self.model.motion_trails || !self.model.guides,
      },
      (false, "f") if self.model.observing() && self.model.selected_part().is_some() => {
        Action::FrameLayer {
          enabled: !self.model.frame_layer,
        }
      }
      (false, "g") if self.model.guide_view() => Action::Guides {
        visible: !self.model.guides,
      },
      (false, "1" | "2" | "3")
        if self.model.suggestion().is_some()
          && self.model.viewpoints() == crate::model::Viewpoints::Original =>
      {
        use crate::model::ClipView;
        Action::ClipView {
          mode: match key {
            "1" => ClipView::Original,
            "2" => ClipView::Gate,
            _ => ClipView::Framed,
          },
        }
      }
      (false, "1" | "2" | "3")
        if self.model.viewpoints().modes().len() > 1
          && (key != "1" || self.model.viewpoints() == crate::model::Viewpoints::Film) =>
      {
        Action::Mode {
          mode: match key {
            "1" => Mode::Camera,
            "2" => Mode::Canvas,
            _ => Mode::Scene,
          },
        }
      }
      (false, "m") => Action::Mute {
        muted: !self.transport.muted,
      },
      (false, "l") => Action::Loop {
        enabled: !self.transport.looping,
      },
      (false, "escape") if self.sequence_menu => {
        self.sequence_menu = false;
        cx.notify();
        return;
      }
      (false, "escape") if self.show_library && self.files.open && self.folders.open => {
        self.leave_folders(window, cx);
        return;
      }
      (false, "escape") if self.model.reference.is_some() => Action::Compare { revision: None },
      (false, "escape") if self.files.open && self.show_library => {
        Action::MediaPanel { open: false }
      }
      (false, "escape") if self.model.source.is_some() => Action::SourceBack {},
      (false, "escape") => Action::ResetPreview {},
      (false, "b") if self.model.offer_original() => Action::CompareFraming {},
      (false, "b") => Action::Compare {
        revision: if self.model.reference.is_some() {
          None
        } else {
          self.model.comparison_choice()
        },
      },
      _ => return,
    };
    self.apply(action, window, cx)
  }
}

impl Render for Review {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.inspector_thumbnails.begin_frame();
    self.overlay_thumbnails.begin_frame();
    if self.image_zoom.scale != crate::magnify::Scale::Fit && !self.can_zoom_monitor() {
      self.image_zoom = Default::default();
      self.pan = None;
    }
    if self.quality_menu && !self.can_choose_quality() {
      self.quality_menu = false;
    }
    let w = f32::from(window.viewport_size().width);
    let h = f32::from(window.viewport_size().height);
    let left = if self.show_library && self.files.open {
      (w * 0.22).clamp(237., 320.)
    } else if self.show_library {
      (w * 0.18).clamp(190., 258.)
    } else {
      0.
    };
    let right = if self.show_inspector {
      (w * 0.20).clamp(223., 302.)
    } else {
      0.
    };
    let compact = h < 730.;
    let mut split = row().flex_1().min_h_0().items_stretch().overflow_hidden();
    if self.show_library {
      split = split.child(self.browser(left, cx));
    }
    split = split.child(self.monitor(left, w - left - right, compact, cx));
    if self.show_inspector {
      split = split.child(self.inspector(right, cx));
    }
    let error = self
      .document_error
      .as_ref()
      .or(self.error.as_ref())
      .or(self.transport.warning.as_ref());
    column()
      .relative()
      .size_full()
      .bg(rgb(BG))
      .text_color(rgb(TEXT))
      .text_size(px(13.))
      .overflow_hidden()
      .track_focus(self.focus.as_ref().unwrap())
      .on_key_down(cx.listener(Self::keyboard))
      .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, w, c| {
        if !e.dragging() {
          v.pan = None;
          v.end_scrub(c);
        } else if let Some(pan) = v.pan {
          v.image_zoom = pan.moved(e.position);
          c.notify();
        } else {
          v.move_scrub(e.position.x, w, c);
        }
      }))
      .on_mouse_up(
        MouseButton::Left,
        cx.listener(|v, _, _, c| {
          v.pan = None;
          v.end_scrub(c)
        }),
      )
      .on_mouse_up_out(
        MouseButton::Left,
        cx.listener(|v, _, _, c| {
          v.pan = None;
          v.end_scrub(c)
        }),
      )
      .child(self.header(w, cx))
      .child(split)
      .when_some(error, |el, msg| {
        el.child(
          row()
            .flex_none()
            .bg(rgb(0x432f28))
            .px_3()
            .h(px(26.))
            .child(txt(msg.clone(), AMBER, 12.)),
        )
      })
      .child(self.timeline(compact, cx))
      .when(self.sequence_menu, |el| el.child(self.sequences(cx)))
      .when(self.proxies.open, |el| {
        el.child(self.proxy_choices(right, cx))
      })
      .when(self.quality_menu, |el| {
        el.child(self.resolution_choices(right, cx))
      })
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn source_elapsed_time_is_independent_of_the_sequence_frame_grid() {
    assert_eq!(elapsed(Time::millis(1250)), "00:01.250");
    assert_eq!(elapsed(Time::millis(3_600_131)), "1:00:00.131");
    assert_eq!(seconds(Time::millis(1225960)), "20:25.96");
    assert_eq!(seconds(Time::millis(59999)), "01:00.00");
    assert_eq!(
      timecode(Time::millis(1250), Time::new(1, 24).unwrap()),
      "00:01:06"
    );
  }
}
