use super::*;
use gpui::{fill, point};
use std::{cell::Cell, rc::Rc};

impl Review {
  pub(super) fn exposure_button(&self, p: &Panel, cx: &Context<Self>) -> Stateful<Div> {
    let ready = p.exposure_allowed();
    let running = p.exposure_request().is_some();
    let no_peak = p.exposure.is_some() && !running && p.exposure_peak().is_none();
    let tip = if let Err(reason) = ready {
      reason
    } else if running {
      "Cancel visible area measurement"
    } else if no_peak {
      "Hide visible area graph"
    } else if p.exposure.is_some() {
      "Go to largest visible area    V"
    } else {
      "Find the frame with the largest visible area    V"
    };
    action_button(
      self,
      "mesh-find-part",
      if running {
        Icon::Pending
      } else {
        Icon::FindPart
      },
      p.exposure.is_some(),
      tip,
    )
    .size(px(22.))
    .when(ready.is_err(), |b| b.opacity(0.4).cursor_default())
    .when(ready.is_ok(), |b| {
      b.on_click(cx.listener(move |v, _, w, cx| {
        v.apply_mesh(
          if running || no_peak {
            Action::ClearExposure
          } else {
            Action::FindPart
          },
          w,
          cx,
        )
      }))
    })
  }

  pub(super) fn exposure_row(&self, p: &Panel, at: f32, cx: &Context<Self>) -> Option<Div> {
    let scan = p.exposure.as_ref()?;
    let n = p.shot().frames;
    let progress = scan.samples.len();
    let ready = n == progress;
    let peak = p.exposure_peak();
    let caption = if !ready {
      format!("Scanning  {progress}/{n}")
    } else if let Some(peak) = peak {
      format!("Visible  ·  F{}", peak + 1)
    } else {
      scan.status(n, peak).1.to_string()
    };
    let area = scan
      .samples
      .get(p.current_frame())
      .map(|h| h.exposed as f64 / 255.);
    let readout = area.map(|a| {
      if a > 0. && a < 0.1 {
        "<0.1 px²".to_owned()
      } else {
        format!("{a:.1} px²")
      }
    });
    let label = div()
      .id("mesh-exposure-peak")
      .relative()
      .truncate()
      .w_full()
      .flex_none()
      .text_color(rgb(if peak.is_some() { ACCENT } else { TEXT }))
      .child(caption)
      .when_some(peak, |r, frame| {
        let tip = format!("Go to frame {} · Largest visible area    V", frame + 1);
        r.role(gpui::Role::Button)
          .aria_label(tip.clone())
          .tooltip(hint(tip))
          .cursor_pointer()
          .hover(|b| b.text_color(rgb(TEXT)))
          .on_click(cx.listener(|v, _, w, cx| v.apply_mesh(Action::FindPart, w, cx)))
      });
    #[cfg(feature = "visual-tests")]
    let label = label.child(self.measure_monitor("mesh-exposure-peak"));
    let limit = scan
      .samples
      .iter()
      .map(|s| s.total)
      .max()
      .unwrap_or(0)
      .max(1) as f32;
    let columns = scan
      .samples
      .iter()
      .enumerate()
      .map(|(i, k)| {
        (
          k.total as f32 / limit,
          k.exposed as f32 / limit,
          p.in_placement(i),
        )
      })
      .collect::<Vec<_>>();
    let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
    let measure = bounds.clone();
    let tip = if ready {
      "Cue a frame · Teal shows exposed area, amber shows overlap and gray marks frames outside the edit. Measured before focus blur."
    } else {
      "Measuring the selected part · Scrub to cancel"
    };
    let chart = div()
      .id("mesh-exposure-graph")
      .relative()
      .flex_1()
      .min_w(px(0.))
      .h(px(18.))
      .bg(rgb(BASE))
      .role(gpui::Role::Button)
      .aria_label(tip)
      .tooltip(hint(tip))
      .cursor_pointer()
      .child(
        canvas(
          move |b, _, _| measure.set(Some(b)),
          move |b, (), w, _| {
            // Center each column on the matching sample of the parameter graphs.
            let end = (n - 1).max(1) as f32;
            let x = |u: f32| b.left() + b.size.width * u;
            let y = |a: f32| b.bottom() - b.size.height * a;
            for (i, (total, open, used)) in columns.into_iter().enumerate() {
              let l = x(((i as f32 - 0.5) / end).max(0.));
              let r = if i + 1 == n {
                b.right()
              } else {
                x(((i as f32 + 0.5) / end).min(1.))
              };
              let bar = |hi, lo| Bounds::from_corners(point(l, y(hi)), point(r, y(lo)));
              if !used {
                w.paint_quad(fill(bar(1., 0.), rgb(0x282c31)));
              }
              if total > open {
                w.paint_quad(fill(
                  bar(total, open),
                  rgb(if used { 0xcc8849 } else { 0x50555d }),
                ));
              }
              if open > 0. {
                w.paint_quad(fill(
                  bar(open, 0.),
                  rgb(if used { 0x45c7af } else { 0x737a80 }),
                ));
              }
            }
            let line = |x| Bounds::from_corners(point(x, b.top()), point(x + px(1.), b.bottom()));
            if let Some(frame) = peak {
              w.paint_quad(fill(line(x(frame as f32 / end)), rgb(TEXT)));
            }
            w.paint_quad(fill(line(x(at)), rgb(PLAYHEAD)));
          },
        )
        .size_full(),
      )
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, e: &gpui::MouseDownEvent, _, cx| {
          if let Some(b) = bounds.get() {
            let fraction = (e.position.x - b.left()) / b.size.width.max(px(1.));
            v.mesh_slider(None, Some(fraction), cx);
            cx.stop_propagation();
          }
        }),
      );
    #[cfg(feature = "visual-tests")]
    let chart = chart.child(self.measure_monitor("mesh-exposure-graph"));
    let value = div().flex().gap_2().items_center().children(readout).child(
      action_button(
        self,
        "mesh-clear-exposure",
        Icon::Close,
        false,
        if ready {
          "Hide visible area graph"
        } else {
          "Cancel visible area measurement"
        },
      )
      .size(px(20.))
      .on_click(cx.listener(|v, _, w, cx| v.apply_mesh(Action::ClearExposure, w, cx))),
    );
    Some(
      time_row(p, label, chart, value)
        .text_color(rgb(MUTED))
        .text_size(px(11.)),
    )
  }
}
