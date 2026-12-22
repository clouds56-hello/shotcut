//! Monitor detail is a viewing choice. It never changes a shot or export.
mod marked;
use super::*;
use crate::{magnify::Scale, preview::Quality};
pub(super) use marked::radius_label;
use review_core::Size;

fn dimensions(s: Size) -> String {
  format!("{} × {}", s.width, s.height)
}

impl Review {
  pub(crate) fn can_choose_quality(&self) -> bool {
    let m = &self.model;
    match &m.source {
      Some(id) => crate::model::is_picture(&m.project, id),
      None => m.total() > Time::ZERO,
    }
  }

  pub(crate) fn can_zoom_monitor(&self) -> bool {
    self.can_choose_quality() && !self.model.observing()
  }

  fn display_scale(&self) -> Scale {
    self.model.point_scale().unwrap_or(self.image_zoom.scale)
  }

  fn monitor_dimensions(&self) -> Option<String> {
    let a = self.preview.monitor_size(true);
    let b = self.preview.monitor_size(false);
    match (a, b) {
      (Some(a), Some(b)) if a != b => Some(format!("A {}   B {}", dimensions(a), dimensions(b))),
      (None, Some(b)) if self.model.reference.is_some() => Some(format!("B {}", dimensions(b))),
      (Some(s), None) => Some(format!("A {}", dimensions(s))),
      (_, Some(s)) => Some(dimensions(s)),
      _ => None,
    }
  }

  pub(super) fn quality_button(&self, width: f32, cx: &mut Context<Self>) -> Stateful<Div> {
    let actual = self.monitor_dimensions();
    let label = self.preview.quality.label();
    let caption = actual.as_deref().unwrap_or("Preparing picture");
    let active = self.quality_menu;
    // The menu keeps the preferred follow scale. When the mark leaves
    // both pictures they temporarily fit the screen instead.
    let displayed = match self.preview.point_follow(&self.model) {
      Some(f) if f.a.is_none() && f.b.is_none() => Scale::Fit,
      _ => self.display_scale(),
    };
    let magnified = displayed != Scale::Fit;
    let updating = self.preview.held_token().is_some();
    let color = if updating {
      AMBER
    } else if active || magnified || self.preview.quality != Quality::Standard {
      MINT
    } else {
      SOFT
    };
    let hint = if updating {
      "Updating · Showing the previous picture and its readings"
    } else {
      "Preview resolution"
    };
    let icon = if updating {
      Icon::Refresh
    } else {
      Icon::Monitor
    };
    icons::menu_trigger(
      "monitor-resolution",
      format!("{hint} · {label} · {caption} · {}", displayed.label()),
      self.quality_menu,
    )
    .h(px(29.))
    .flex_none()
    .gap(px(5.))
    .px(px(6.))
    .rounded(px(5.))
    .when(active, |b| b.bg(rgb(SELECTED)))
    .hover(|s| s.bg(rgb(HOVER)))
    .child(self.trace_control("quality", div().size(px(16.)).child(icon.draw(color, 16.))))
    .when(
      width
        > if magnified || self.model.picture_point() {
          815.
        } else {
          640.
        }
        && self.model.source.is_none()
        && !self.preview.showing_transition()
        && !self.model.observing()
        && actual.as_ref().is_some_and(|v| v.len() < 18),
      |b| {
        b.child(mono(
          if updating { "Updating…" } else { caption }.to_owned(),
          color,
          11.,
        ))
      },
    )
    .when(magnified, |b| {
      b.child(mono(displayed.label(), color, 11.).flex_none())
    })
    .when(width > 510., |b| b.child(Icon::Down.draw(color, 11.)))
    .on_click(cx.listener(|v, _, _, c| {
      v.sequence_menu = false;
      v.quality_menu = true;
      c.notify();
    }))
  }

  pub(super) fn resolution_choices(&self, right: f32, cx: &mut Context<Self>) -> Div {
    let pair = self.model.reference.is_some();
    let mut panel = column()
      .absolute()
      .top(px(91.))
      .right(px(right + 12.))
      .w(px(244.))
      .p(px(5.))
      .bg(rgb(RAISED))
      .border_1()
      .border_color(rgb(EDGE))
      .rounded(px(8.))
      .shadow_lg()
      .occlude()
      .child(
        row()
          .px_2()
          .h(px(29.))
          .child(strong("Preview resolution", TEXT, 12.))
          .child(space())
          .child(txt("Long edge", SOFT, 11.)),
      );
    for (i, quality) in Quality::ALL.into_iter().enumerate() {
      let active = quality == self.preview.quality;
      let edge = quality.limit(pair);
      panel = panel.child(
        clickable(
          ("monitor-limit", i),
          format!("{} · Up to {edge} pixels per monitor", quality.label()),
        )
        .h(px(31.))
        .w_full()
        .px_2()
        .gap_2()
        .rounded(px(5.))
        .when(active, |row| row.bg(rgb(SELECTED)))
        .hover(|s| s.bg(rgb(HOVER)))
        .child(
          div()
            .w(px(15.))
            .when(active, |b| b.child(Icon::Check.draw(MINT, 15.))),
        )
        .child(self.trace_control(
          format!("quality-{i}"),
          txt(quality.label(), if active { MINT } else { TEXT }, 12.),
        ))
        .child(space())
        .child(mono(
          format!("{edge} px"),
          if active { MINT } else { SOFT },
          11.,
        ))
        .on_click(cx.listener(move |v, _, w, c| v.apply(Action::PreviewQuality { quality }, w, c))),
      );
    }
    if self.can_zoom_monitor() {
      let mut choices = row().w_full().gap_1().px_2().pb_1();
      for (index, scale) in Scale::ALL.into_iter().enumerate() {
        let selected = self.display_scale() == scale;
        choices = choices.child(
          clickable(("display-scale", index), scale.description())
            .h(px(26.))
            .flex_1()
            .justify_center()
            .rounded(px(4.))
            .bg(rgb(if selected { SELECTED } else { PANEL }))
            .hover(|s| s.bg(rgb(HOVER)))
            .child(self.trace_control(
              format!("display-{index}"),
              strong(scale.label(), if selected { MINT } else { TEXT }, 11.),
            ))
            .on_click(cx.listener(move |v, _, w, c| {
              v.apply(
                if v.model.point_scale().is_some() && scale != Scale::Fit {
                  Action::FollowPoint {
                    enabled: true,
                    scale: Some(scale),
                  }
                } else {
                  Action::MonitorZoom {
                    scale,
                    center: None,
                  }
                },
                w,
                c,
              )
            })),
        );
      }
      panel = panel
        .child(
          row()
            .w_full()
            .px_2()
            .h(px(29.))
            .child(strong(
              if self.model.point_scale().is_some() {
                "Follow zoom"
              } else {
                "Display"
              },
              TEXT,
              12.,
            ))
            .child(space())
            .child(txt(
              if self.model.point_scale().is_some() {
                "Stop following   F"
              } else if self.image_zoom.scale == Scale::Fit {
                "Actual pixels   Z"
              } else {
                "Drag to pan  ·  Fit   Z"
              },
              SOFT,
              11.,
            )),
        )
        .child(choices);
    }
    if self.model.picture_point() && self.model.viewpoints() == crate::model::Viewpoints::Film {
      panel = panel.child(self.point_sampling_panel());
    }
    let current = self.monitor_dimensions();
    panel = panel.child(
      column()
        .gap_1()
        .pt_2()
        .pb_1()
        .px_2()
        .when_some(current, |p, actual| p.child(mono(actual, TEXT, 11.)))
        .child(txt("Export size stays the same", SOFT, 11.)),
    );
    // The outer layer catches an outside press before a timeline scrub
    // or a click on the inspector underneath. The popup has its own hitbox.
    div()
      .absolute()
      .inset_0()
      .child(div().absolute().inset_0().occlude().on_mouse_down(
        MouseButton::Left,
        cx.listener(|v, _, _, c| {
          v.quality_menu = false;
          c.stop_propagation();
          c.notify();
        }),
      ))
      .child(panel)
  }
}
