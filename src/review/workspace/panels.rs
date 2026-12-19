//! Resolve preferences against the available space once for both GPUI and the agent.
use super::*;
use gpui::{MouseDownEvent, MouseMoveEvent, MouseUpEvent};
use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::review) enum Panel {
  MediaPool,
  Inspector,
  Notes,
}

use Panel::*;

impl Panel {
  fn title(self) -> &'static str {
    match self {
      MediaPool => "Media Pool",
      Inspector => "Inspector",
      Notes => "Notes",
    }
  }

  fn default_width(self, sequence: bool) -> u16 {
    match (self, sequence) {
      (MediaPool, true) => 227,
      (MediaPool, false) => 302,
      (Inspector, true) => 262,
      (Inspector, false) => 250,
      (Notes, _) => 292,
    }
  }

  pub(in crate::review) fn bounds(self, sequence: bool) -> [u16; 2] {
    let minimum = match (self, sequence) {
      (MediaPool, true) => 200,
      (MediaPool, false) => 292,
      (Inspector, true) => 250,
      (Inspector, false) => 240,
      (Notes, _) => 292,
    };
    [minimum, 640]
  }

  fn width(self, widths: PanelWidths) -> u16 {
    match self {
      MediaPool => widths.media_pool,
      Inspector => widths.inspector,
      Notes => widths.notes,
    }
  }

  fn preferred(self, widths: PanelWidths, sequence: bool) -> u16 {
    match self.width(widths) {
      0 => self.default_width(sequence),
      px => px,
    }
  }
}

impl PanelWidths {
  pub(in crate::review) fn sanitized(mut self, sequence: bool) -> Self {
    for panel in [MediaPool, Inspector, Notes] {
      let [min, max] = panel.bounds(sequence);
      if !(min..=max).contains(&panel.width(self)) {
        self = self.resized(panel, 0);
      }
    }
    self
  }

  // The most recently adjusted side has priority when preferences conflict.
  // Resizing Notes should not change the split when the Inspector returns.
  fn resized(mut self, panel: Panel, width: u16) -> Self {
    match panel {
      MediaPool => {
        self.media_pool = width;
        self.pool_before_inspector = width != 0;
        self.pool_before_notes = width != 0;
      }
      Inspector => {
        self.inspector = width;
        self.pool_before_inspector = width == 0 && self.media_pool != 0;
      }
      Notes => {
        self.notes = width;
        self.pool_before_notes = width == 0 && self.media_pool != 0;
      }
    }
    self
  }

  pub(in crate::review) fn with_width(
    self,
    panel: Panel,
    width: u16,
    sequence: bool,
  ) -> Result<Self, String> {
    let [min, max] = panel.bounds(sequence);
    if width != 0 && !(min..=max).contains(&width) {
      return Err(format!(
        "Use 0 or {min} to {max} px for the {} width.",
        panel.title()
      ));
    }
    Ok(self.resized(panel, width))
  }
}

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq, Serialize)]
pub(in crate::review) struct PanelLayout {
  pub(in crate::review) media_pool: u16,
  pub(in crate::review) inspector: u16,
  pub(in crate::review) notes: u16,
  pub(in crate::review) viewer: u16,
  pub(in crate::review) notes_below: bool,
}

fn minimum_viewer(sequence: bool, compare: bool) -> u16 {
  match (sequence, compare) {
    (true, true) => 820,
    (true, false) => 485,
    _ => 476,
  }
}

impl PanelLayout {
  fn drag_limit(self, panel: Panel, sequence: bool, compare: bool) -> u16 {
    let other_min = match panel {
      MediaPool if self.notes > 0 => Notes.bounds(sequence)[0],
      MediaPool if self.inspector > 0 => Inspector.bounds(sequence)[0],
      Inspector | Notes if self.media_pool > 0 => MediaPool.bounds(sequence)[0],
      _ => 0,
    };
    let total = self.viewer + self.media_pool + self.inspector + self.notes;
    let [min, max] = panel.bounds(sequence);
    total
      .saturating_sub(minimum_viewer(sequence, compare) + other_min)
      .clamp(min, max)
  }
}

impl Panels {
  fn arrange(&self, width: u16, sequence: bool, compare: bool, notes: bool) -> PanelLayout {
    let available = width.saturating_sub(minimum_viewer(sequence, compare));
    let hide = self.cinema || (sequence && compare);
    let notes_below = notes && sequence && available < Notes.bounds(sequence)[0];
    let mut pool = !hide && self.pool;
    let mut show_right = if notes {
      !notes_below
    } else {
      !hide && self.inspector
    };
    let right = if notes { Notes } else { Inspector };
    let left_min = MediaPool.bounds(sequence)[0];
    let right_min = right.bounds(sequence)[0];
    if pool && show_right && available < left_min + right_min {
      pool = !notes && !self.prefer_inspector;
      show_right = !pool;
    }
    let mut left = if pool {
      MediaPool.preferred(self.widths, sequence).min(available)
    } else {
      0
    };
    let mut side = if show_right {
      right.preferred(self.widths, sequence).min(available)
    } else {
      0
    };
    if left + side > available {
      let pool_first = if notes {
        self.widths.pool_before_notes
      } else {
        self.widths.pool_before_inspector
      };
      if pool_first {
        left = left.min(available.saturating_sub(right_min));
        side = available - left;
      } else {
        side = side.min(available.saturating_sub(left_min));
        left = available - side;
      }
    }
    PanelLayout {
      media_pool: left,
      inspector: if notes { 0 } else { side },
      notes: if notes { side } else { 0 },
      notes_below,
      viewer: width - left - side,
    }
  }
}

#[derive(Clone, Copy)]
pub(in crate::review) struct PanelDrag {
  panel: Panel,
  sequence: bool,
  original: PanelWidths,
  start: Pixels,
  initial: u16,
  max: u16,
}

impl Review {
  pub(in crate::review) fn panel_layout(&self, width: Pixels) -> PanelLayout {
    let width = f32::from(width).round() as u16;
    let panels = self.active_panels();
    if self.current().is_none() && !self.files.active() {
      let empty = Panels {
        pool: self.preview.is_none() && panels.pool,
        inspector: false,
        ..*panels
      };
      return empty.arrange(width, self.preview.is_some(), false, false);
    }
    // Borrow the pool's space while browsing. Keep the user's saved panel
    // preferences intact, including a previously hidden Media Pool.
    if self.showing_storyboard() {
      let mut review = Panels {
        pool: true,
        ..*panels
      };
      if review.widths.media_pool == 0 {
        review.widths.media_pool = 300;
      }
      return review.arrange(width, true, false, false);
    }
    if self.assets.docked() && self.can_dock_assets() {
      let dock = Panels {
        pool: true,
        prefer_inspector: false,
        ..*panels
      };
      return dock.arrange(width, true, false, self.notes.open);
    }
    panels.arrange(
      width,
      self.preview.is_some(),
      self.comparison.active(),
      self.notes.open && !self.comparison.playing(),
    )
  }

  pub(in crate::review) fn active_panels_mut(&mut self) -> &mut Panels {
    if self.preview.is_some() {
      &mut self.studio.panels
    } else {
      &mut self.panels
    }
  }

  pub(in crate::review) fn cancel_panel_drag(&mut self, cx: &mut Context<Self>) -> bool {
    let Some(drag) = self.panel_drag.take() else {
      return false;
    };
    if drag.sequence == self.preview.is_some() {
      self.active_panels_mut().widths = drag.original;
    }
    cx.notify();
    true
  }

  pub(super) fn divider(
    &self,
    panel: Panel,
    layout: PanelLayout,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let sequence = self.preview.is_some();
    let width = match panel {
      MediaPool => layout.media_pool,
      Inspector => layout.inspector,
      Notes => layout.notes,
    };
    let resizing = self.panel_drag.is_some_and(|drag| drag.panel == panel);
    let title = panel.title();
    div()
      .id(("panel-divider", panel as usize))
      .role(gpui::Role::Slider)
      .aria_label(format!("{title} width {width} px"))
      .tooltip(hint(format!("Resize {title}   ·   Double-click to reset")))
      .absolute()
      .top_0()
      .bottom_0()
      .when_else(
        panel == MediaPool,
        |d| d.left(px(f32::from(width) - 4.)),
        |d| d.right(px(f32::from(width) - 4.)),
      )
      .w(px(8.))
      .occlude()
      .cursor_col_resize()
      .flex()
      .items_center()
      .justify_center()
      .when(resizing, |d| d.bg(gpui::rgba(0x73d6ce38)))
      .hover(|s| s.bg(gpui::rgba(0x73d6ce45)))
      .child(
        div()
          .h(px(28.))
          .w(px(2.))
          .rounded_full()
          .bg(rgb(if resizing { ACCENT } else { 0x555a62 })),
      )
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, e: &MouseDownEvent, w, cx| {
          cx.stop_propagation();
          if v.scrub.is_some() || v.tape.dragging() || v.notes.composing() {
            return;
          }
          v.clear_skim(cx);
          v.focus_player(w, cx);
          let original = v.active_panels().widths;
          if e.click_count == 2 {
            v.active_panels_mut().widths = original.resized(panel, 0);
          } else {
            let max = layout.drag_limit(panel, sequence, v.comparison.active());
            v.panel_drag = Some(PanelDrag {
              panel,
              sequence,
              original,
              start: e.position.x,
              initial: width,
              max,
            });
          }
          cx.notify();
        }),
      )
  }

  fn resize_panel(&mut self, x: Pixels, cx: &mut Context<Self>) {
    let Some(drag) = self.panel_drag else { return };
    if drag.sequence != self.preview.is_some() {
      self.panel_drag = None;
      return;
    }
    let direction = if drag.panel == MediaPool { 1. } else { -1. };
    let min = drag.panel.bounds(drag.sequence)[0];
    let delta = direction * f32::from(x - drag.start);
    let requested = ((f32::from(drag.initial) + delta).round() as u16).clamp(min, drag.max);
    let next = if requested == drag.initial {
      drag.original
    } else {
      drag.original.resized(drag.panel, requested)
    };
    if self.active_panels().widths != next {
      self.active_panels_mut().widths = next;
      cx.notify();
    }
  }

  // A fast release can precede the first redraw after mouse down. Always
  // capture it at the root, even when the pointer is outside the window.
  pub(super) fn finish_resize(
    &mut self,
    event: &MouseUpEvent,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if event.button != MouseButton::Left || self.panel_drag.is_none() {
      return;
    }
    self.resize_panel(event.position.x, cx);
    self.panel_drag = None;
    cx.stop_propagation();
    cx.notify();
  }

  pub(super) fn resize_layer(&self, cx: &Context<Self>) -> Stateful<Div> {
    div()
      .id("resizing-panel")
      .absolute()
      .inset_0()
      .occlude()
      .cursor_col_resize()
      .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| {
        if e.pressed_button == Some(MouseButton::Left) {
          v.resize_panel(e.position.x, cx);
        } else {
          v.panel_drag = None;
          cx.notify();
        }
        cx.stop_propagation();
      }))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn compressed_panels_expand_again_without_overwriting_preferences() {
    let mut panels = Panels::default();
    let library = panels.arrange(1200, false, false, false);
    assert_eq!(
      (library.media_pool, library.inspector, library.viewer),
      (302, 250, 648)
    );
    panels.widths = panels
      .widths
      .resized(MediaPool, 640)
      .resized(Inspector, 640);
    let tight = panels.arrange(1200, true, false, false);
    assert_eq!(
      (tight.media_pool, tight.inspector, tight.viewer),
      (200, 515, 485)
    );
    let limit = tight.drag_limit(MediaPool, true, false);
    assert_eq!(limit, 465);
    panels.widths = panels.widths.resized(MediaPool, limit);
    let resized = panels.arrange(1200, true, false, false);
    assert_eq!(
      (resized.media_pool, resized.inspector, resized.viewer),
      (465, 250, 485)
    );
    panels.widths = panels.widths.resized(Notes, 370);
    assert_eq!(panels.arrange(1200, true, false, false), resized);
    assert_eq!(panels.arrange(1720, true, false, false).inspector, 640);
    panels.widths = panels
      .widths
      .resized(MediaPool, 0)
      .resized(Inspector, 0)
      .resized(Notes, 0);
    assert_eq!(panels.widths, PanelWidths::default());
  }

  #[test]
  fn narrow_layout_protects_the_single_or_split_viewer() {
    let mut panels = Panels::default();
    assert_eq!(panels.arrange(820, true, false, false).media_pool, 227);
    panels.prefer_inspector = true;
    assert_eq!(panels.arrange(820, true, false, false).inspector, 262);
    panels.widths = panels.widths.resized(Notes, 600);
    let notes = panels.arrange(820, true, false, true);
    assert_eq!(
      (notes.notes, notes.inspector, notes.media_pool, notes.viewer),
      (335, 0, 0, 485)
    );
    assert!(!notes.notes_below);
    let split = panels.arrange(820, true, true, true);
    assert!(split.notes_below);
    assert_eq!((split.viewer, split.notes), (820, 0));
    let wide = panels.arrange(1200, true, true, true);
    assert_eq!((wide.viewer, wide.notes), (820, 380));
    assert_eq!(wide.drag_limit(Notes, true, true), 380);
    panels.cinema = true;
    assert_eq!(panels.arrange(1200, true, false, false).viewer, 1200);
  }

  #[test]
  fn invalid_widths_are_rejected_on_input_and_reset_on_resume() {
    let prefs = PanelWidths::default();
    assert!(prefs.with_width(MediaPool, 240, true).is_ok());
    assert!(prefs.with_width(MediaPool, 240, false).is_err());
    assert!(prefs.with_width(Inspector, 641, true).is_err());
    let saved = prefs
      .resized(MediaPool, 240)
      .resized(Inspector, 1)
      .resized(Notes, 360);
    assert_eq!(saved.sanitized(false), prefs.resized(Notes, 360));
    assert_eq!(saved.sanitized(true).inspector, 0);
  }
}
