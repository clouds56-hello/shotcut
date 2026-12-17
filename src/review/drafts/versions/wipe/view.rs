use super::*;
use gpui::{ContentMask, RenderImage, rgba};

impl Review {
  pub(in crate::review::drafts::versions) fn comparison_tools(
    &self,
    session: &Session,
    compact: bool,
    cx: &Context<Self>,
  ) -> Div {
    let width = px(if compact { 25. } else { 30. });
    let tool = |id: &'static str, icon, active, tip: SharedString| {
      let button = icon_button(id, icon, active, tip).w(width);
      #[cfg(feature = "visual-tests")]
      let button = button.child(self.measure_monitor(id));
      button
    };
    let split = session.layout == Layout::Split;
    let wiping = session.layout == Layout::Wipe;
    let divider = session.wipe;
    let mut tools = div().flex_none().flex().items_center().gap(px(1.)).child(
      tool(
        "version-layout",
        Icon::Compare,
        split,
        if split {
          "Show only the active version    D"
        } else {
          "Show both versions side by side    D"
        }
        .into(),
      )
      .on_click(cx.listener(|v, _, _, cx| v.toggle_version_layout(false, cx))),
    );
    for (axis, id, icon, tip) in [
      (
        Axis::Vertical,
        "wipe-vertical",
        Icon::WipeVertical,
        "Compare left and right with a vertical wipe",
      ),
      (
        Axis::Horizontal,
        "wipe-horizontal",
        Icon::WipeHorizontal,
        "Compare top and bottom with a horizontal wipe",
      ),
    ] {
      let selected = wiping && divider.axis == axis;
      let tip = if selected {
        "Return to side by side    ⇧D".into()
      } else if axis == divider.axis && !wiping {
        format!("{tip}    ⇧D").into()
      } else {
        tip.into()
      };
      tools = tools.child(tool(id, icon, selected, tip).on_click(cx.listener(
        move |v, _, _, cx| {
          if let Some(s) = &v.versions {
            let layout = if selected {
              Layout::Split
            } else {
              Layout::Wipe
            };
            let _ = v.configure_versions(s.active, s.mode, layout, Wipe { axis, ..s.wipe }, cx);
          }
        },
      )));
    }
    if !wiping {
      return tools;
    }
    let reverse = tool(
      "wipe-reverse",
      Icon::Swap,
      divider.reversed,
      "Swap pictures without switching audio".into(),
    )
    .on_click(cx.listener(|v, _, _, cx| {
      if let Some(s) = &mut v.versions {
        s.wipe.reversed = !s.wipe.reversed;
        cx.notify();
      }
    }));
    let reset = button(
      "wipe-reset",
      format!("{:.0}%", divider.fraction() * 100.),
      false,
    )
    .role(gpui::Role::Button)
    .aria_label("Center the wipe divider")
    .tooltip(hint("Center the wipe divider    Double-click the divider"))
    .px_0()
    .w(px(39.))
    .text_size(px(11.))
    .on_click(cx.listener(|v, _, _, cx| {
      if let Some(s) = &mut v.versions {
        s.wipe.position = Position::default();
        cx.notify();
      }
    }));
    #[cfg(feature = "visual-tests")]
    let reset = reset.child(self.measure_monitor("wipe-reset"));
    tools.child(reverse).child(reset)
  }

  pub(in crate::review::drafts::versions) fn wipe_surface(
    &self,
    session: &Session,
    current: &Arc<RenderImage>,
    other: &Arc<RenderImage>,
    cx: &Context<Self>,
  ) -> Div {
    let wipe = session.wipe;
    let first = wipe.first();
    let images = if first == session.active {
      [current.clone(), other.clone()]
    } else {
      [other.clone(), current.clone()]
    };
    // Give both images an identical full-picture transform. Only the paint
    // mask changes at the divider, even when zoomed or panned off center.
    let surface = canvas(
      |_, _, _| {},
      move |bounds, (), window, _| {
        let visible = bounds.intersect(&window.content_mask().bounds);
        for (image, mask) in images.into_iter().zip(wipe.masks(visible)) {
          if mask.size.width <= px(0.) || mask.size.height <= px(0.) {
            continue;
          }
          let fit = gpui::ObjectFit::Contain.get_bounds(bounds, image.size(0));
          window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
            let _ = window.paint_image(bounds, fit, Default::default(), image, 0, false);
          });
        }
      },
    )
    .size_full();
    let tags = [first, first.other()].map(|side| {
      let before = side == first;
      let active = side == session.active;
      let label = side.label();
      let color = side.color();
      let version = session.version(side);
      let frame = self.version_frame();
      let target = session.picture(frame, side);
      let end = target.is_ok_and(|f| f.time == version.timeline.duration());
      let hidden = frame.view == render::View::Program
        && target.is_ok_and(|f| session.all_hidden(&self.tape, side, f));
      let status = if hidden { " · All layers hidden" } else { "" };
      let tip = format!(
        "{}{status}    Activate {label}",
        session.pair.label(self, side, false)
      );
      let tag = div()
        .id(("wipe-side", side as usize))
        .role(gpui::Role::Button)
        .aria_label(format!("Activate version {label}{status}"))
        .tooltip(hint(tip))
        .absolute()
        .occlude()
        .when_else(
          before || wipe.axis == Axis::Horizontal,
          |d| d.left_2(),
          |d| d.right_2(),
        )
        .when_else(
          before || wipe.axis == Axis::Vertical,
          |d| d.top_2(),
          |d| d.bottom_2(),
        )
        .h(px(21.))
        .min_w(px(23.))
        .px(px(5.))
        .rounded(px(3.))
        .border_1()
        .border_color(if active { rgb(color) } else { rgba(0xffffff40) })
        .bg(rgba(0x11151ae8))
        .text_color(rgb(color))
        .text_size(px(12.))
        .font_weight(gpui::FontWeight::BOLD)
        .flex()
        .items_center()
        .justify_center()
        .gap_1()
        .child(label)
        .when(hidden, |d| d.child(Icon::Hidden.glyph(GOLD).size(px(14.))))
        .when(active, |d| {
          d.child(
            if self.muted {
              Icon::Muted
            } else {
              Icon::Volume
            }
            .glyph(color)
            .size(px(14.)),
          )
        })
        .when(end, |d| {
          d.child(div().text_color(rgb(0xffc660)).child("End"))
        })
        .when(!active, |d| {
          d.cursor_pointer()
            .hover(move |s| s.border_color(rgb(color)))
            .on_click(cx.listener(move |v, _, window, cx| {
              v.focus_player(window, cx);
              v.switch_version(side, false, cx);
            }))
        });
      #[cfg(feature = "visual-tests")]
      let tag = tag.child(self.measure_monitor(if side == Side::A {
        "wipe-side-a"
      } else {
        "wipe-side-b"
      }));
      let width = 23. + if active { 18. } else { 0. } + if end { 30. } else { 0. };
      (tag, px(width))
    });
    let handle = self.wipe_handle(wipe, cx);
    let overlay = self.viewer.picture_overlay(move |visible| {
      let mut layer = div().relative().size_full().overflow_hidden();
      // Leave room for the eight-point margin and the divider hit target.
      for ((tag, width), mask) in tags.into_iter().zip(wipe.masks(visible)) {
        if mask.size.width >= width + px(20.) && mask.size.height >= px(41.) {
          layer = layer.child(tag);
        }
      }
      layer.child(handle)
    });
    self.viewer_picture(surface, 16. / 9., cx).child(overlay)
  }

  fn wipe_handle(&self, wipe: Wipe, cx: &Context<Self>) -> Stateful<Div> {
    let vertical = wipe.axis == Axis::Vertical;
    let dragging = self.dragging_wipe();
    let color = if dragging { ACCENT } else { 0xffffff };
    let line = div()
      .absolute()
      .bg(rgb(color))
      .border_color(rgba(0x00000088))
      .when_else(
        vertical,
        |d| d.left(px(10.)).w(px(3.)).h_full().border_x_1(),
        |d| d.top(px(10.)).h(px(3.)).w_full().border_y_1(),
      );
    let grip = div()
      .absolute()
      .size(px(23.))
      .rounded_full()
      .bg(rgba(0x161b22ed))
      .border_1()
      .border_color(rgb(color))
      .when_else(
        vertical,
        |d| d.top(relative(0.15)),
        |d| d.left(relative(0.15)),
      )
      .flex()
      .items_center()
      .justify_center()
      .child(
        if vertical {
          Icon::GripVertical
        } else {
          Icon::GripHorizontal
        }
        .glyph(color),
      );
    let handle = div()
      .id("wipe-divider")
      .absolute()
      .occlude()
      .role(gpui::Role::Slider)
      .aria_label(format!(
        "Wipe divider at {:.0} percent",
        wipe.fraction() * 100.
      ))
      .tooltip(hint(
        "Drag the wipe divider    Double-click to center, Esc to cancel",
      ))
      .when_else(
        vertical,
        |d| {
          d.cursor_col_resize()
            .h_full()
            .w(px(23.))
            .left(relative(wipe.fraction()))
            .ml(px(-11.5))
            .top_0()
        },
        |d| {
          d.cursor_row_resize()
            .w_full()
            .h(px(23.))
            .top(relative(wipe.fraction()))
            .mt(px(-11.5))
            .left_0()
        },
      )
      .child(line)
      .child(grip)
      .on_mouse_down(MouseButton::Left, cx.listener(Self::begin_wipe));
    #[cfg(feature = "visual-tests")]
    let handle = handle.child(self.measure_monitor("wipe-divider"));
    handle
  }
}
