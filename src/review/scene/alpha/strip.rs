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

fn index_at(fraction: f32, n: usize) -> usize {
  ((fraction.clamp(0., 1.) * n as f32) as usize).min(n - 1)
}

fn plot(
  data: &Readings,
  current: Option<usize>,
  area: Rc<Cell<Option<Bounds<Pixels>>>>,
) -> impl IntoElement + use<> {
  let samples = data.values.clone();
  let gaps = data.gaps.clone();
  let peak = samples.iter().copied().fold(0.02, f32::max);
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
      for gap in gaps {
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
  Gap(bool),
}

impl Review {
  fn visit_alpha(
    &mut self,
    scan_id: &Arc<AtomicBool>,
    destination: Destination,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let Some(target) = self.alpha_target() else {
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
      Destination::Gap(forward) => {
        data.gap(span.index(self.scene_time()).unwrap_or_default(), forward)
      }
    };
    if let Some(i) = index.filter(|&i| i < data.values.len()) {
      self.select_timeline(cx);
      self.seek_tape(span.time(i), 0., cx);
      self.focus_player(w, cx);
      cx.notify()
    }
  }

  pub(in crate::review::scene) fn alpha_header(
    &self,
    title: String,
    track: usize,
    width: Pixels,
    cx: &Context<Self>,
  ) -> Div {
    let Some(target) = self.alpha_target() else {
      return view::info(title);
    };
    let label = if width < px(300.) {
      "α".into()
    } else {
      format!("α · V{track}")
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
      .map(|i| opacity(data.values[i]))
      .unwrap_or_else(|| "—".into());
    let area = Rc::new(Cell::new(None::<Bounds<Pixels>>));
    let count = data.values.len();
    let jumps = data.gaps.len();
    let job = scan.cancel.clone();
    let zone = if span.clipped { "Excerpt" } else { "Placement" };
    let gap_label = format!("{jumps} gap{}", if jumps == 1 { "" } else { "s" });
    let summary = if data.values.iter().all(|&v| v == 0.) {
      "Transparent throughout".into()
    } else if jumps == 0 {
      "No internal gaps".into()
    } else {
      format!("{gap_label} in gold")
    };
    let sample = current
      .map(|i| format_time(span.time(i)))
      .unwrap_or_else(|| "—".into());
    let tooltip = format!(
      "{title}\n{zone}  {} – {}  ·  {count} frames\nMean alpha on frame {sample}  ·  {value}\n{summary}  ·  Click to inspect a frame",
      format_time(span.time(0)),
      format_time(span.time(count - 1))
    );
    let graph = div()
      .id("alpha-strip")
      .role(gpui::Role::Slider)
      .aria_label("Seek in input alpha")
      .aria_description(tooltip.clone())
      .tooltip(hint(tooltip))
      .flex_1()
      .min_w(px(0.))
      .h(px(18.))
      .relative()
      .overflow_hidden()
      .bg(rgb(RAISED))
      .cursor_pointer()
      .child(plot(data, current, area.clone()))
      .on_click(cx.listener(move |v, e: &gpui::ClickEvent, w, cx| {
        let Some(b) = area.get().filter(|b| b.size.width > px(0.)) else {
          return;
        };
        let i = index_at((e.position().x - b.left()) / b.size.width, count);
        v.visit_alpha(&job, Destination::Frame(i), w, cx)
      }));
    let compact = width < px(330.);
    let blank = current.is_some_and(|i| data.values[i] == 0.);
    div()
      .flex()
      .flex_1()
      .min_w(px(0.))
      .items_center()
      .gap_1()
      .pr_1()
      .child(div().flex_none().child(label))
      .child(measured(self, "alpha-strip", graph))
      .when(!compact, |d| {
        d.child(
          div()
            .flex_none()
            .w(px(40.))
            .text_right()
            .text_color(rgb(if blank { GOLD } else { TEXT }))
            .child(value),
        )
      })
      .when(jumps > 0, |d| {
        let job = scan.cancel.clone();
        let count_label = format!(
          "{jumps} internal gap{} in input alpha",
          if jumps == 1 { "" } else { "s" }
        );
        let tip = format!("{count_label}\nGo to the next gap · Shift-click for previous");
        let button = div()
          .id("alpha-next")
          .role(gpui::Role::Button)
          .aria_label("Go to next gap in input alpha")
          .aria_description(tip.clone())
          .tooltip(hint(tip))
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
          .child(if width >= px(385.) {
            gap_label
          } else {
            jumps.to_string()
          })
          .child(Icon::Next.glyph(GOLD).size(px(14.)))
          .on_click(cx.listener(move |v, e: &gpui::ClickEvent, w, cx| {
            v.visit_alpha(&job, Destination::Gap(!e.modifiers().shift), w, cx)
          }));
        d.child(measured(self, "alpha-next", button))
      })
  }
}
