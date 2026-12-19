//! Occupy the input title's space. Changing swatches must leave Program
//! in precisely the same position, including while zoomed in.
use super::*;
use crate::review::scene::layers::measured;
use gpui::{fill, point};
use std::{cell::Cell, rc::Rc};

fn opacity(fraction: f32) -> String {
  match fraction {
    0. => "0%".into(),
    x if x < 0.001 => "<0.1%".into(),
    x if x >= 1. => "100%".into(),
    x => format!("{:.1}%", x * 100.),
  }
}

fn plot(
  data: &Readings,
  current: Option<usize>,
  area: Rc<Cell<Option<Bounds<Pixels>>>>,
) -> impl IntoElement + use<> {
  let samples = data.values.clone();
  let markers = data.markers.clone();
  let floor = if data.report.is_some() { 3. } else { 0.02 };
  let peak = samples.iter().copied().fold(floor, f32::max);
  canvas(
    move |bounds, _, _| area.set(Some(bounds)),
    move |bounds, (), window, _| {
      let count = samples.len();
      let px_at =
        |i: usize| bounds.left() + (bounds.size.width * (i as f32 / count as f32)).round();
      let column = |x: Pixels, end: Pixels, height: Pixels, color: u32, window: &mut Window| {
        let left = x.min(bounds.right() - px(1.)).max(bounds.left());
        let right = end.max(left + px(1.)).min(bounds.right());
        let r = Bounds::from_corners(
          point(left, bounds.bottom() - height),
          point(right, bounds.bottom()),
        );
        window.paint_quad(fill(r, rgb(color)));
      };
      for (i, value) in samples.iter().enumerate() {
        if *value > 0. {
          let h = (bounds.size.height * (*value / peak)).round().max(px(1.));
          column(px_at(i), px_at(i + 1), h, ACCENT, window);
        }
      }
      for gap in markers {
        let x = px_at(gap.start);
        column(
          x,
          px_at(gap.end).max(x + px(2.)),
          bounds.size.height,
          GOLD,
          window,
        );
      }
      if let Some(i) = current {
        let x = (px_at(i) + px_at(i + 1)) * 0.5;
        column(x - px(1.), x + px(1.), bounds.size.height, PLAYHEAD, window);
      }
    },
  )
  .absolute()
  .inset_0()
  .size_full()
}

enum Destination {
  Frame(usize),
  Marker(bool),
}

impl Review {
  fn visit_input_sample(
    &mut self,
    scan_id: &Arc<AtomicBool>,
    destination: Destination,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let Some(target) = self.input_target() else {
      return;
    };
    let Some(scan) = self
      .scan_for(&target)
      .filter(|s| Arc::ptr_eq(&s.cancel, scan_id))
    else {
      return;
    };
    let Some(Ok(data)) = &scan.result else { return };
    let span = &target.span;
    let index = match destination {
      Destination::Frame(i) => Some(i),
      Destination::Marker(forward) => {
        data.marker(span.index(self.scene_time()).unwrap_or_default(), forward)
      }
    };
    if let Some(i) = index.filter(|&i| i < data.values.len()) {
      self.select_timeline(cx);
      self.seek_tape(span.time(i), 0., cx);
      self.focus_player(w, cx);
      cx.notify()
    }
  }

  pub(in crate::review::scene) fn scan_header(
    &self,
    title: String,
    track: usize,
    width: Pixels,
    cx: &Context<Self>,
  ) -> Div {
    let Some(target) = self.input_target() else {
      return view::info(title);
    };
    let changes = target.mode == Mode::Continuity;
    let sign = if changes { "Δ" } else { "α" };
    let label = if width < px(300.) && track != 1 {
      sign.into()
    } else {
      format!("{sign} · V{track}")
    };
    let status = |message: &str| view::info(format!("{label}   {message}")).text_color(rgb(MUTED));
    let Some(scan) = self.scan_for(&target) else {
      return status(if self.snapshot.playing {
        "Pause to scan"
      } else {
        "Scanning…"
      });
    };
    let Some(result) = &scan.result else {
      return status("Scanning…");
    };
    let Ok(data) = result else {
      return status("Input unavailable").text_color(rgb(GOLD));
    };
    let span = &scan.target.span;
    let current = span.index(self.scene_time());
    let value = current
      .filter(|&i| !changes || i + span.visible().start != 0)
      .map(|i| {
        if changes {
          format!("{:.1}", data.values[i])
        } else {
          opacity(data.values[i])
        }
      })
      .unwrap_or_else(|| "—".into());
    let area = Rc::new(Cell::new(None::<Bounds<Pixels>>));
    let count = data.values.len();
    let jumps = data.markers.len();
    let job = scan.cancel.clone();
    let zone = if span.clipped {
      "Excerpt"
    } else if track == 1 {
      "Shot"
    } else {
      "Placement"
    };
    let noun = if changes { "change" } else { "gap" };
    let marker_label = format!("{jumps} {noun}{}", if jumps == 1 { "" } else { "s" });
    let summary = if changes {
      if jumps == 0 {
        "No brief returns detected".into()
      } else {
        format!("{marker_label} to check in gold")
      }
    } else if data.values.iter().all(|&v| v == 0.) {
      "Transparent throughout".into()
    } else if jumps == 0 {
      "No internal gaps".into()
    } else {
      format!("{marker_label} in gold")
    };
    let sample = current
      .map(|i| format_time(span.time(i)))
      .unwrap_or_else(|| "—".into());
    let metric = if changes {
      "Mean change from the preceding frame"
    } else {
      "Mean alpha on frame"
    };
    let tooltip = format!(
      "{title}\n{zone}  {} – {}  ·  {count} frames\n{metric}  {sample}  ·  {value}\n{summary}  ·  Click to inspect a frame",
      format_time(span.time(0)),
      format_time(span.time(count - 1))
    );
    let graph_id = if changes {
      "change-strip"
    } else {
      "alpha-strip"
    };
    let graph = div()
      .id(graph_id)
      .role(gpui::Role::Slider)
      .aria_label(if changes {
        "Seek in input frame changes"
      } else {
        "Seek in input alpha"
      })
      .aria_description(tooltip.clone())
      .when(changes, |d| {
        d.tooltip(neighbors::tip(
          cx.entity().downgrade(),
          job.clone(),
          Some(area.clone()),
          title.clone(),
          tooltip.clone(),
        ))
      })
      .when(!changes, |d| d.tooltip(hint(tooltip)))
      .flex_1()
      .min_w(px(0.))
      .h(px(18.))
      .relative()
      .overflow_hidden()
      .bg(rgb(RAISED))
      .cursor_pointer()
      .child(plot(data, current, area.clone()))
      .on_click(cx.listener(move |v, e: &gpui::ClickEvent, w, cx| {
        let Some(i) = neighbors::frame_at_pointer(&area, e.position(), count) else {
          return;
        };
        v.visit_input_sample(&job, Destination::Frame(i), w, cx)
      }));
    let compact = width < px(if track == 1 { 210. } else { 354. });
    let marked = current.is_some_and(|i| {
      if changes {
        data.markers.iter().any(|r| r.contains(&i))
      } else {
        data.values[i] == 0.
      }
    });
    div()
      .flex()
      .flex_1()
      .min_w(px(0.))
      .items_center()
      .gap_1()
      .pr_1()
      .child(div().flex_none().child(label))
      .child(measured(self, graph_id, graph))
      .when(!compact, |d| {
        d.child(
          div()
            .flex_none()
            .w(px(40.))
            .text_right()
            .text_color(rgb(if marked { GOLD } else { TEXT }))
            .child(value),
        )
      })
      .when(jumps > 0, |d| {
        let job = scan.cancel.clone();
        let (id, name, description) = if changes {
          (
            "change-next",
            "Go to next short change",
            format!("{marker_label} to check · A change may be intentional"),
          )
        } else {
          (
            "alpha-next",
            "Go to next gap in input alpha",
            format!(
              "{jumps} internal gap{} in input alpha",
              if jumps == 1 { "" } else { "s" }
            ),
          )
        };
        let tip = format!("{description}\nGo to the next {noun} · Shift-click for previous");
        let button = div()
          .id(id)
          .role(gpui::Role::Button)
          .aria_label(name)
          .aria_description(tip.clone())
          .when(changes, |d| {
            d.tooltip(neighbors::tip(
              cx.entity().downgrade(),
              job.clone(),
              None,
              title.clone(),
              tip.clone(),
            ))
          })
          .when(!changes, |d| d.tooltip(hint(tip)))
          .flex()
          .items_center()
          .justify_center()
          .flex_none()
          .cursor_pointer()
          .h(px(22.))
          .px_1()
          .bg(rgb(0x473c2d))
          .rounded(px(3.))
          .hover(|d| d.bg(rgb(0x594a34)))
          .text_color(rgb(GOLD))
          .child(if width >= px(412.) {
            marker_label
          } else {
            jumps.to_string()
          })
          .child(Icon::Next.glyph(GOLD).size(px(14.)))
          .on_click(cx.listener(move |v, e: &gpui::ClickEvent, w, cx| {
            v.visit_input_sample(&job, Destination::Marker(!e.modifiers().shift), w, cx)
          }));
        d.child(measured(self, id, button))
      })
  }

  pub(in crate::review::scene) fn continuity_button(
    &self,
    cx: &Context<Self>,
  ) -> Option<Stateful<Div>> {
    if self.layer_comparison()? != "primary" {
      let track = self.layer_comparison()?;
      let p = self
        .tape
        .recipe
        .scene
        .as_deref()?
        .tracks
        .iter()
        .find(|t| t.id == track)?
        .at(self.scene_time())?;
      if !self.moving_input(p, Mode::Continuity) {
        return None;
      }
    }
    let active = self.tape.layers.continuity;
    let button = icon_button(
      "input-changes",
      Icon::Continuity,
      active,
      if active {
        "Hide frame changes"
      } else {
        "Inspect frame changes    Pause to check for brief jumps in color or transparency"
      },
    )
    .w(px(22.))
    .h(px(22.))
    .mx(px(2.))
    .on_click(cx.listener(|v, _, w, cx| {
      v.tape.layers.continuity = !v.tape.layers.continuity;
      v.focus_player(w, cx);
      cx.notify();
    }));
    Some(measured(self, "input-changes", button))
  }
}
