mod counts;
mod differences;
mod drag;
pub(crate) use drag::Drag;
mod camera;
pub mod field;
mod find;
mod folders;
mod icons;
mod media;
mod mix;
mod monitor;
mod panels;
mod people;
pub(crate) use people::PeopleMenu;
mod plots;
mod proxies;
mod resolution;
mod retime;
mod sequences;
pub use sequences::TabStrip;
mod timeline;

pub use panels::{InspectorScrolls, VisibleThumbnails};

use crate::{
  control::Action,
  library::{BrowserPage, ShotList, ShotSide},
  model::{LayerMode, LayerScope, Mode, ReferenceSource, Scope},
  preview::{Overlay, Still},
  review::Review,
};
use gpui::{
  Bounds, Context, Div, ElementId, FontWeight, MouseButton, PathBuilder, Pixels, SharedString,
  Stateful, Window, canvas, div, fill, point, prelude::*, px, rgb, rgba, size,
};
use icons::{Icon, button, clickable, icon, picture_button};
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
const MIN_INSPECTOR_WIDTH: f32 = 223.;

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
  txt(label, color, points).font_family(if cfg!(windows) { "Consolas" } else { "Menlo" })
}
fn card(label: impl Into<SharedString>, color: u32, bg: u32) -> Div {
  strong(label, color, 10.)
    .bg(rgb(bg))
    .rounded(px(4.))
    .px(px(6.))
    .py(px(2.))
    .flex_none()
}
// Keep the two endpoints unambiguous when the last frame is just
// inside a transition and both cameras still contribute.
fn blend_progress(progress: f64) -> String {
  if progress > 0. && progress < 0.01 {
    "<1%".into()
  } else if progress > 0.99 && progress < 1. {
    ">99%".into()
  } else {
    format!("{:.0}%", progress * 100.)
  }
}

fn blend_name(blend: review_core::Blend) -> &'static str {
  use review_core::{Blend, Direction};
  match blend {
    Blend::Dissolve => "Dissolve",
    Blend::DisplayDissolve => "Display dissolve",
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
  frame_stamp(time.index_of(step).unwrap_or_default(), step)
}

// Count all starts inside the edit, including a shortened final frame.
// The current playhead between two frames still uses the floor.
fn sequence_frames(end: Time, step: Time) -> u64 {
  end.index_ceil(step).unwrap_or_default()
}

fn frame_stamp(n: u64, step: Time) -> String {
  let rate = (1. / step.as_seconds()).round().max(1.) as u64;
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
  fn header(&self, width: f32, left: f32, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let mut library = row().gap(px(7.)).flex_none().child(button(
      cx,
      "library",
      Icon::PanelLeft,
      "Toggle library    ⌘1",
      self.show_library,
      Action::LibraryPanel {
        open: !self.show_library,
      },
    ));
    if self.show_library {
      library = library
        .w(px(left - 21.))
        .when(self.files.open || left >= 221., |r| {
          r.child(
            strong(
              if self.files.open {
                "Media files"
              } else {
                "Library"
              },
              TEXT,
              13.,
            )
            .flex_none(),
          )
        })
        .child(space())
        .when(!self.files.open, |r| r.child(self.browser_tools(left, cx)));
    }
    let mut bar = row()
      .flex_none()
      .h(px(50.))
      .bg(rgb(HEADER))
      .px(px(11.))
      .gap(px(if width < 1030. { 7. } else { 10. }))
      .border_b_1()
      .border_color(rgb(DARK))
      .child(library)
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
      .child(self.sequence_strip(width, cx));
    if width >= 1190.
      && let Some(id) = &m.sequence
      && let Ok(seq) = m.sequence_project().sequence(id)
    {
      bar = bar.child(txt(sequences::format_label(seq), SOFT, 12.).flex_none());
    }
    let agent = if self.server.is_some() { MINT } else { DIM };
    let agent_label = if let Some(import) = self
      .files
      .import_progress()
      .filter(|p| p.actor == review_store::Actor::Agent)
    {
      format!(
        "Import {}%",
        import.checked.saturating_mul(100) / import.total.max(1)
      )
    } else if self.server.is_some() {
      "Agent ready".to_owned()
    } else {
      "Local".to_owned()
    };
    let saved = !m.status.dirty && m.info.is_some();
    let state = if saved {
      "Published"
    } else if m.status.dirty {
      "Working copy"
    } else {
      "Detached"
    };
    bar
      .when(width > 1080., |b| {
        b.child(row().gap_1().child(Icon::Agent.draw(agent, 16.)).child(txt(
          agent_label,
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
          .child(
            strong(m.revision_name(m.status.base), TEXT, 12.).max_w(px(if width < 1030. {
              84.
            } else {
              135.
            })),
          )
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

  fn keyboard(&mut self, event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
    let key = event.keystroke.key.as_str();
    if key == "escape" && self.cancel_grade_drag() {
      cx.notify();
      return;
    }
    let cmd = event.keystroke.modifiers.secondary(cx) && !event.keystroke.modifiers.alt;
    let shift_only = event.keystroke.modifiers.shift
      && !event.keystroke.modifiers.alt
      && !event.keystroke.modifiers.control;
    if self.people_menu.take().is_some() {
      cx.notify();
      if key == "escape" {
        return;
      }
    }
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
    if self.sequence_menu && key == "escape" {
      self.sequence_menu = false;
      cx.notify();
      return;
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
    #[cfg(windows)]
    if self
      .folders
      .address
      .as_ref()
      .is_some_and(|address| address.input.read(cx).focus.is_focused(window))
    {
      return;
    }
    if self.comment_focused(window, cx)
      || ((!self.cinema || (cmd && key == "f")) && self.find_key(key, cmd, window, cx))
    {
      return;
    }
    if cmd
      && (key == "z" || (cfg!(windows) && key == "y"))
      && (self.history_open() || self.coloring())
      && self.inspector_visible()
      && self.model.reference.is_none()
    {
      let redo = event.keystroke.modifiers.shift || key == "y";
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
    if key == "tab"
      && event.keystroke.modifiers.control
      && !event.keystroke.modifiers.platform
      && !event.keystroke.modifiers.alt
      && let Some(action) = self.cycle_sequence(event.keystroke.modifiers.shift)
    {
      window.prevent_default();
      self.apply(action, window, cx);
      return;
    }
    let action = match (cmd, key) {
      (true, "1") => Action::LibraryPanel {
        open: !self.library_visible(),
      },
      (true, "3") => Action::InspectorPanel {
        open: !self.inspector_visible(),
      },
      (false, "f" | "F")
        if event.keystroke.modifiers.shift
          && !event.keystroke.modifiers.alt
          && !event.keystroke.modifiers.control =>
      {
        if event.is_held || self.drag.is_some() {
          return;
        }
        Action::Cinema { open: !self.cinema }
      }
      (false, "escape") if self.cinema => {
        if self.drag.is_some() {
          return;
        }
        Action::Cinema { open: false }
      }
      (false, "c") if !event.keystroke.modifiers.alt && !event.keystroke.modifiers.control => {
        window.prevent_default();
        self.new_comment(false, window, cx);
        return;
      }
      (false, "escape" | "z") if self.model.point_scale().is_some() => {
        if event.is_held || self.drag.is_some() {
          return;
        }
        Action::FollowPoint {
          enabled: false,
          scale: None,
        }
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
      (false, "0" | ")") if shift_only && !self.cinema => {
        if self.model.repeat_candidate().is_none() || event.is_held || self.drag.is_some() {
          return;
        }
        Action::FitShot {}
      }
      (false, "-" | "=" | "+" | "0") if !self.cinema => {
        let factor = match key {
          "-" => 0.5,
          "0" => 0.,
          _ => 2.,
        };
        let next = self
          .model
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
      (false, "x") if self.can_spread() => self.toggle_stack(),
      (false, "p" | "P")
        if shift_only
          && self.model.motion_point.is_some()
          && (self.model.observing() || self.model.picture_point()) =>
      {
        Action::ClearMotionPoint {}
      }
      (false, "p") if !shift_only && self.can_show_trails() => Action::MotionTrails {
        enabled: !self.model.motion_trails || !self.model.guides,
      },
      (false, "f")
        if self.model.picture_point()
          && self.can_zoom_monitor()
          && !event.keystroke.modifiers.alt
          && !event.keystroke.modifiers.control =>
      {
        if event.is_held || self.drag.is_some() {
          return;
        }
        Action::FollowPoint {
          enabled: self.model.point_scale().is_none(),
          scale: None,
        }
      }
      (false, "f")
        if self.model.observing() && self.preview.inspected_part(&self.model).is_some() =>
      {
        Action::FrameLayer {
          enabled: !self.model.frame_layer,
        }
      }
      (false, "g") if self.model.guide_view() => Action::Guides {
        visible: !self.model.visible_guides(),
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
      (false, "l" | "L") if shift_only => {
        if event.is_held || self.model.repeat_candidate().is_none() {
          return;
        }
        Action::LoopShot {
          enabled: self.model.shot_loop().is_none(),
        }
      }
      (false, "l") if !event.is_held => Action::Loop {
        enabled: !self.transport.looping || self.model.shot_loop().is_some(),
      },
      (false, "escape") if self.show_library && self.files.open && self.folders.open => {
        self.leave_folders(window, cx);
        return;
      }
      (false, "escape") if self.showing_order().is_some() && self.library.order.choosing => {
        self.library.order.choosing = false;
        cx.notify();
        return;
      }
      (false, "escape") if self.model.source.is_none() && self.showing_order().is_some() => {
        Action::ShotOrder {
          open: false,
          side: None,
        }
      }
      (false, "escape")
        if self.model.source.is_none()
          && self.showing_frame_inputs()
          && self.library.page.order().is_some() =>
      {
        Action::FrameInputs { open: false }
      }
      (false, "escape") if self.model.reference.is_some() => Action::Compare { revision: None },
      (false, "escape") if self.files.open && self.show_library => {
        Action::MediaPanel { open: false }
      }
      (false, "escape") if self.model.source.is_some() => Action::SourceBack {},
      (false, "escape") if self.showing_frame_inputs() => Action::FrameInputs { open: false },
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
    if matches!(action, Action::FrameLayer { .. }) {
      self.apply_displayed(action, window, cx)
    } else {
      self.apply(action, window, cx)
    }
  }
}

impl Render for Review {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    #[cfg(windows)]
    if self.folders.address.is_some()
      && !(self.library_visible() && self.files.open && self.folders.open)
    {
      self.leave_network_address(window, cx);
    }
    if self.sequence_menu
      && self.library.sequences.len() + usize::from(self.model.reference_only()) <= 4
    {
      self.sequence_menu = false;
    }
    if let Some(side) = self.showing_order() {
      // The project may have changed or a comparison may have ended.
      // Fall back to the remaining film without opening a different tab.
      if let Some(list) = ShotList::open(&self.model, side)
        .or_else(|| ShotList::open(&self.model, ShotSide::primary(&self.model)))
      {
        self.library.page = BrowserPage::Order(list.side);
        self.library.order.prepare(&list);
      } else {
        self.library.page = BrowserPage::Collections;
      }
    }
    self.inspector_thumbnails.begin_frame();
    self.overlay_thumbnails.begin_frame();
    #[cfg(feature = "visual-tests")]
    for monitor in &self.monitor_bounds {
      monitor.set(None);
    }
    if self.image_zoom.scale != crate::magnify::Scale::Fit && !self.can_zoom_monitor() {
      self.image_zoom = Default::default();
      self.cancel_pan();
    }
    if self.people_menu.is_some() && self.people_menu != self.people_at_frame() {
      self.people_menu = None;
    }
    if self.quality_menu && !self.can_choose_quality() {
      self.quality_menu = false;
    }
    let w = f32::from(window.viewport_size().width);
    let h = f32::from(window.viewport_size().height);
    let left = if self.library_visible() && self.files.open {
      (w * 0.22).clamp(237., 320.)
    } else if self.library_visible() {
      (w * 0.18).clamp(190., 258.)
    } else {
      0.
    };
    let right = if self.inspector_visible() {
      (w * 0.20).clamp(MIN_INSPECTOR_WIDTH, 302.)
    } else {
      0.
    };
    let compact = h < 730.;
    let mut split = row().flex_1().min_h_0().items_stretch().overflow_hidden();
    if self.library_visible() {
      split = split.child(self.browser(left, compact, cx));
    }
    split = split.child(self.monitor(left, w - left - right, cx));
    if self.inspector_visible() {
      split = split.child(self.inspector(right, window, cx));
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
      .on_mouse_move(cx.listener(Self::drag_pointer))
      .on_mouse_up(MouseButton::Left, cx.listener(Self::release_pointer))
      .on_mouse_up_out(MouseButton::Left, cx.listener(Self::release_pointer))
      .when(!self.cinema, |parent| {
        parent.child(self.header(w, left, cx))
      })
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
      .when(!self.cinema, |parent| parent.child(self.timeline(cx)))
      .when_some(self.people_menu.as_ref(), |el, menu| {
        el.child(self.people_choices(menu, left, w - left - right, h, cx))
      })
      .when(self.sequence_menu, |el| el.child(self.sequences(cx)))
      .when(self.proxies.open, |el| {
        el.child(self.proxy_choices(right, cx))
      })
      .when(self.quality_menu, |el| {
        el.child(self.resolution_choices(right, cx))
      })
  }
}

// An unwrapped path crosses the rear seam without a jump. Show its compass
// bearing on both readouts while leaving authored turn counts intact.
fn panorama_yaw(camera: review_core::Camera) -> f64 {
  if camera.panorama().is_some_and(|v| v.follow.is_some()) {
    (camera.yaw + 180.).rem_euclid(360.) - 180.
  } else {
    camera.yaw
  }
}

#[cfg(test)]
mod tests {
  #[test]
  fn only_automatic_and_person_readouts_wrap_the_azimuth() {
    let camera = review_core::Camera {
      yaw: 412.,
      ..Default::default()
    }
    .for_panorama(false);
    assert_eq!(super::panorama_yaw(camera), 412.);
    for follow in [
      review_core::PanoramaFollow::Ahead,
      review_core::PanoramaFollow::Person(5),
    ] {
      assert_eq!(super::panorama_yaw(camera.with_follow(Some(follow))), 52.);
    }
  }

  use super::*;
  #[test]
  fn transition_endpoints_mean_only_one_shot_contributes() {
    for (fraction, label) in [
      (0., "0%"),
      (1. / 900., "<1%"),
      (0.01, "1%"),
      (0.614, "61%"),
      (0.99, "99%"),
      (899. / 900., ">99%"),
      (1., "100%"),
    ] {
      assert_eq!(blend_progress(fraction), label);
    }
  }

  #[test]
  fn sequence_length_and_pointer_share_one_ruler() {
    let step = Time::new(1, 30).unwrap();
    for (end, expected) in [
      (Time::ZERO, 0),
      (Time::millis(1), 1),
      (Time::millis(100), 3),
      (Time::millis(101), 4),
      (Time::new(184, 3).unwrap(), 1840),
    ] {
      assert_eq!(sequence_frames(end, step), expected);
    }
    assert_eq!(frame_stamp(1840, step), "01:01:10");
    assert_eq!(timecode(Time::millis(101), step), "00:00:03");
    let ntsc = Time::new(1001, 30000).unwrap();
    assert_eq!(sequence_frames(Time::millis(1001), ntsc), 30);
    assert_eq!(sequence_frames(Time::millis(1002), ntsc), 31);
  }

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
