//! Inspect the order in the same window as the film. Only the visible
//! rows ask for a composited sample. A repeated shot has distinct links.
mod features;
use super::*;
use crate::library::CARD_HEIGHT;

impl Review {
  pub(super) fn sequence_order_link(&self, width: f32, cx: &mut Context<Self>) -> Option<Div> {
    let side = ShotSide::primary(&self.model);
    let list = ShotList::open(&self.model, side)?;
    let count = list.cuts.len();
    let label = if self.model.shared_timeline() {
      format!("{} · Shot order", side.named())
    } else {
      "Shot order".to_owned()
    };
    let hint = format!(
      "Show {} in sequence order, including repeated shots\nThe library below lists all shot definitions and internal cameras.",
      count_label(count, "placement")
    );
    let tint = if side == ShotSide::A { BLUE } else { MINT };
    let link = clickable("library-shot-order", hint)
      .w_full()
      .h(px(30.))
      .px(px(8.))
      .gap(px(5.))
      .bg(rgb(RAISED))
      .hover(|s| s.bg(rgb(HOVER)))
      .when(width >= 185., |s| s.child(Icon::Shot.draw(tint, 14.)))
      .child(strong(label, tint, 11.))
      .child(space())
      .child(mono(count.to_string(), tint, 11.).flex_none())
      .child(Icon::Arrow.draw(tint, 13.))
      .on_click(cx.listener(move |v, _, w, c| {
        v.apply(
          Action::ShotOrder {
            open: true,
            side: Some(side),
          },
          w,
          c,
        )
      }));
    Some(self.trace_control("library-shot-order", div().flex_none().child(link)))
  }

  pub(in crate::ui) fn order_track(
    &self,
    side: ShotSide,
    name: &'static str,
    height: f32,
    cx: &mut Context<Self>,
  ) -> Div {
    let label = if side == ShotSide::A { BLUE } else { MINT };
    let id = if side == ShotSide::A {
      "order-a"
    } else {
      "order-b"
    };
    let active = self.showing_order() == Some(side);
    let content = row()
      .gap_2()
      .child(Icon::Shot.draw(label, 15.))
      .child(strong(name, if active { label } else { SOFT }, 11.));
    if ShotList::open(&self.model, side).is_none() {
      return content.h(px(height)).opacity(0.55);
    }
    let choice = if self.model.shared_timeline() {
      format!("{} · ", side.named())
    } else {
      String::new()
    };
    let title = if active {
      "Close shot order".into()
    } else {
      format!("Show {choice}shots in sequence order")
    };
    let control = clickable(id, title)
      .w(px(self.layout.label - 5.))
      .h(px(height))
      .rounded(px(4.))
      .when(active, |s| {
        s.bg(rgb(if side == ShotSide::A {
          0x22314a
        } else {
          SELECTED
        }))
      })
      .hover(|s| s.bg(rgb(HOVER)))
      .child(content)
      .on_click(cx.listener(move |v, _, w, c| {
        v.apply(
          Action::ShotOrder {
            open: !active,
            side: Some(side),
          },
          w,
          c,
        )
      }));
    self.trace_control(id, div().flex_none().child(control))
  }

  pub(super) fn order_browser(&self, side: ShotSide, width: f32, cx: &mut Context<Self>) -> Div {
    let Some(list) = ShotList::open(&self.model, side) else {
      return column();
    };
    let state = &self.library.order;
    let count = list.cuts.len();
    let shown = list.rows(state.feature);
    let matches = shown.len();
    let outside = state.feature.is_some() && list.active.is_some_and(|i| shown.row(i).is_none());
    let color = if side == ShotSide::A { BLUE } else { MINT };
    let short = width < 215. || count > 999;
    let title = match (self.model.shared_timeline(), short) {
      (true, true) => format!("{} · Shots", side.named()),
      (true, false) => format!("{} · Order", side.named()),
      (false, true) => "Shots".to_owned(),
      (false, false) => "Shot order".to_owned(),
    };
    let count_label = if let Some(i) = list.active {
      format!("{:02} / {count}", i + 1)
    } else {
      count_label(count, "shot")
    };
    let header = row()
      .h(px(40.))
      .flex_none()
      .px(px(6.))
      .gap(px(5.))
      .border_b_1()
      .border_color(rgb(EDGE))
      .child(
        self.trace_control(
          "order-close",
          div().flex_none().child(
            button(
              cx,
              "order-close",
              Icon::Back,
              if state.opened_hidden {
                "Close shot order"
              } else {
                "Return to the library"
              },
              false,
              Action::ShotOrder {
                open: false,
                side: None,
              },
            )
            .size(px(24.)),
          ),
        ),
      )
      .child(strong(title, color, 12.))
      .child(space())
      .child(mono(count_label, SOFT, 11.).flex_none())
      .child(
        self.trace_control(
          "order-follow",
          div().flex_none().child(
            button(
              cx,
              "order-follow",
              Icon::Locate,
              if outside {
                "Show the current shot and resume following the full order"
              } else {
                "Center the current shot and follow playback"
              },
              !state.manual && !outside,
              Action::ShotOrder {
                open: true,
                side: Some(side),
              },
            )
            .size(px(24.)),
          ),
        ),
      );
    let mut body = column().flex_1().overflow_hidden().p(px(5.));
    if state.choosing {
      body = body.child(self.order_filter_options(&list, cx));
    } else if count == 0 {
      body = body.child(div().p_2().child(detail("This sequence has no shots.")));
    } else if matches == 0 {
      body = body.child(
        div()
          .p_2()
          .child(detail("No matching shots in this sequence.")),
      );
    } else {
      body = body
        .on_scroll(cx.listener(|v, e: &gpui::ScrollEvent, w, c| {
          if v.library.order.scroll.is_scrollable()
            && e.delta.pixel_delta(w.line_height()).y != px(0.)
          {
            v.library.order.manual = true;
            c.notify();
          }
        }))
        .child(
          gpui::uniform_list(
            "shot-order",
            matches,
            cx.processor(move |v, range: std::ops::Range<usize>, _, c| {
              v.library.order.visible = range.clone();
              let Some(list) = ShotList::open(&v.model, side) else {
                return Vec::new();
              };
              let shown = list.rows(v.library.order.feature);
              range
                .filter_map(|row| shown.index(row))
                .filter_map(|i| v.order_card(&list, i, width, c))
                .collect::<Vec<_>>()
            }),
          )
          .track_scroll(&state.scroll)
          .size_full(),
        );
    }
    column()
      .w(px(width))
      .flex_none()
      .bg(rgb(PANEL))
      .border_r_1()
      .border_color(rgb(DARK))
      .child(header)
      .when_some(state.feature.filter(|_| !state.choosing), |b, f| {
        b.child(self.order_filter_label(f, matches, cx))
      })
      .child(body)
  }

  fn order_peak(
    &self,
    list: &ShotList<'_>,
    i: usize,
    width: f32,
    cx: &mut Context<Self>,
  ) -> Option<Div> {
    if list.side != ShotSide::B {
      return None;
    }
    let id = &list.cuts[i].placement;
    let outside = self.order_guide(list.sequence, id)?;
    let hit = outside.peak;
    let selected = hit.peak_at == self.model.at && list.active == Some(i);
    let time = elapsed(hit.peak_at);
    let count = count_label(outside.count, "interval");
    let title = format!(
      "Inspect guide at {time}    {count} · largest distance {:.1} px past {}",
      hit.pixels, hit.edge
    );
    let pixels = if hit.pixels < 1. {
      "<1px".to_owned()
    } else {
      format!("{:.0}px", hit.pixels)
    };
    let show_value = width >= 230. && pixels.len() <= 7;
    let sequence = list.sequence.clone();
    let placement = id.clone();
    let target = clickable(SharedString::from(format!("guide-peak-{id}")), title)
      .h(px(21.))
      .min_w(px(23.))
      .px(px(4.))
      .gap(px(3.))
      .justify_center()
      .rounded(px(4.))
      .bg(rgb(if selected { 0x664525 } else { 0x382b22 }))
      .hover(|s| s.bg(rgb(0x584027)))
      .child(Icon::FrameAlert.draw(AMBER, 14.))
      .when(show_value, |s| {
        s.child(mono(pixels, AMBER, 10.5).flex_none())
      })
      .on_click(cx.listener(move |v, _, w, c| {
        // The guide scan can be replaced while the pointer is down.
        if v.order_guide(&sequence, &placement).is_some() {
          v.apply(
            Action::VisitFramingPeak {
              sequence: sequence.clone(),
              placement: placement.clone(),
            },
            w,
            c,
          );
        }
      }));
    Some(self.trace_control(format!("order-peak-{i}"), div().flex_none().child(target)))
  }

  fn order_change(&self, list: &ShotList<'_>, i: usize, cx: &mut Context<Self>) -> Option<Div> {
    let id = &list.cuts[i].placement;
    let side = list.side;
    let n = self
      .versions
      .shot_change_count(&self.model, id, side == ShotSide::A)?;
    let title = format!(
      "Go to affected frame on {}    {}",
      side.named(),
      count_label(n, "change")
    );
    let key = format!("order-change-{i}");
    let target = self
      .changed_shot_link(
        SharedString::from(format!("order-change-{id}")),
        title,
        id,
        side,
        cx,
      )
      .w(px(23.))
      .h(px(21.))
      .justify_center()
      .rounded(px(4.))
      .bg(rgb(0x382b22))
      .hover(|s| s.bg(rgb(0x584027)))
      .child(Icon::Compare.draw(AMBER, 14.));
    Some(self.trace_control(key, div().flex_none().child(target)))
  }

  fn order_card(
    &self,
    list: &ShotList<'_>,
    i: usize,
    width: f32,
    cx: &mut Context<Self>,
  ) -> Option<Div> {
    let item = list.card(i)?;
    let name = item.name;
    let caption = timeline::shot_caption(name, Some(list.sequence), item.number);
    let reference = list.side == ShotSide::A;
    let tint = if reference { BLUE } else { MINT };
    let selected = list.active == Some(i);
    let small = width < 215.;
    let w = if small { 55. } else { 75. };
    let tile = Tile {
      reference,
      ..Tile::live(list.sequence.clone(), Some(item.at))
    };
    let picture = div()
      .relative()
      .flex_none()
      .child(self.detail_tile(tile, w, w * 9. / 16.))
      .children(features::input_chip(item.setup));
    let zoom = item
      .zoom
      .map(camera::zoom_label)
      .unwrap_or_else(|| "—".into());
    let speed = item.timing.map(retime::label).unwrap_or_else(|| "—".into());
    let jump = |from_start: bool, cx: &mut Context<Self>| {
      let side = list.side;
      let sequence = list.sequence.clone();
      let placement = item.placement.clone();
      let at = if from_start { item.start } else { item.at };
      let time = elapsed(at);
      let (key, help) = if from_start {
        ("order-start", format!("Go to the start of {name} · {time}"))
      } else {
        (
          "order-picture",
          format!(
            "View {name} at {time}    Camera {zoom} · Speed {speed}\n{}",
            features::setup_tip(item.setup)
          ),
        )
      };
      clickable(SharedString::from(format!("{key}-{placement}")), help)
        .rounded(px(4.))
        .hover(|s| s.bg(rgb(HOVER)))
        .on_click(cx.listener(move |v, _, w, c| {
          // Re-resolve by placement if the agent reorders shots while
          // the pointer is down. A vanished row has no destination.
          let Some(list) = ShotList::open(&v.model, side).filter(|l| l.sequence == &sequence)
          else {
            return;
          };
          let Some(row) = list
            .index(&placement)
            .filter(|&index| list.rows(v.library.order.feature).row(index).is_some())
            .and_then(|index| list.card(index))
          else {
            return;
          };
          let at = if from_start { row.start } else { row.at };
          let action = if reference {
            Action::VisitReference {
              sequence: sequence.clone(),
              at,
            }
          } else {
            Action::Visit {
              sequence: sequence.clone(),
              placement: Some(placement.clone()),
              at,
              scene_lanes: None,
              scene_branch: None,
              layer: None,
              grade: None,
            }
          };
          v.apply(action, w, c);
          if reference
            && v.model.reference_only()
            && v
              .model
              .timeline_overlap()
              .is_some_and(|p| p.outgoing.placement == placement)
          {
            v.apply(
              Action::InspectTransition {
                placement: placement.clone(),
              },
              w,
              c,
            );
          }
        }))
    };
    let title = row()
      .w_full()
      .gap(px(5.))
      .child(
        mono(
          format!("{:02}", item.number),
          if selected { tint } else { DIM },
          11.,
        )
        .flex_none(),
      )
      .child(strong(
        caption.to_owned(),
        if selected { tint } else { TEXT },
        12.,
      ));
    let sample = features::sample(item.setup, item.at, width);
    let readings = row()
      .w_full()
      .gap(px(3.))
      .child(Icon::Camera.draw(tint, 12.))
      .child(mono(zoom.clone(), tint, 10.5))
      .child(space())
      .child(Icon::Clock.draw(AMBER, 12.))
      .child(mono(speed.clone(), AMBER, 10.5));
    let summary = jump(false, cx)
      .h(px(48.))
      .w_full()
      .gap(px(7.))
      .child(picture)
      .child(
        column()
          .flex_1()
          .line_height(px(14.))
          .gap(px(1.))
          .child(title)
          .child(sample)
          .child(readings),
      );
    let start = jump(true, cx)
      .h(px(22.))
      .w_full()
      .gap(px(5.))
      .child(Icon::Prev.draw(SOFT, 12.))
      .child(mono(elapsed(item.start), SOFT, 10.5))
      .child(space())
      .when(list.cuts[i].transition.is_some(), |r| {
        r.child(Icon::Blend.draw(BLUE, 12.))
      })
      .child(mono(brief_duration(item.duration), SOFT, 10.5).flex_none());
    Some(
      column().h(px(CARD_HEIGHT)).w_full().py(px(2.)).child(
        column()
          .px(px(6.))
          .justify_center()
          .flex_1()
          .rounded(px(6.))
          .when(selected, |s| {
            s.bg(rgb(if reference { 0x22314a } else { SELECTED }))
          })
          .child(self.trace_control(format!("order-picture-{i}"), div().w_full().child(summary)))
          .child(
            row()
              .w_full()
              .gap(px(4.))
              .child(self.trace_control(
                format!("order-start-{i}"),
                div().min_w_0().flex_1().child(start),
              ))
              .when_some(self.order_peak(list, i, width, cx), |s, peek| s.child(peek))
              .when_some(self.order_change(list, i, cx), |s, changed| {
                s.child(changed)
              }),
          ),
      ),
    )
  }
}
