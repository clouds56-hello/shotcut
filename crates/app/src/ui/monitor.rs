mod comparison;
mod framing;
mod scopes;
mod selections;
mod trails;
use crate::magnify::{Frame, Pan, Scale, Zoom};
use std::{cell::Cell, rc::Rc};
type PointerFrame = Rc<Cell<Option<Frame>>>;
use super::*;
use crate::model::{Alignment, Audition, ClipView, Gap};
use review_render::{Observer, Outline, Point};

pub(super) type Rect = Bounds<Pixels>;
pub(super) fn pos(rect: Rect, [x, y]: Point) -> gpui::Point<Pixels> {
  rect.origin + point(rect.size.width * x, rect.size.height * y)
}

pub(super) fn path(
  window: &mut Window,
  rect: Rect,
  lines: impl IntoIterator<Item = (Point, Point)>,
  color: u32,
  width: f32,
) {
  let mut path = PathBuilder::stroke(px(width));
  let mut any = false;
  for (a, b) in lines {
    path.move_to(pos(rect, a));
    path.line_to(pos(rect, b));
    any = true;
  }
  if any && let Ok(p) = path.build() {
    window.paint_path(p, rgba(color))
  }
}
fn ring(outline: Outline) -> impl Iterator<Item = (Point, Point)> {
  outline.into_iter().zip(outline.into_iter().cycle().skip(1))
}

fn marker(window: &mut Window, rect: Rect, [x, y]: Point, color: u32, radius: f32) {
  if !(0.0..=1.).contains(&x) || !(0.0..=1.).contains(&y) {
    return;
  }
  let dx = radius / f32::from(rect.size.width).max(1.);
  let dy = radius / f32::from(rect.size.height).max(1.);
  let vertices = [[x, y - dy], [x + dx, y], [x, y + dy], [x - dx, y]];
  path(window, rect, ring(vertices), 0x101821ce, 3.5);
  path(window, rect, ring(vertices), color, 1.5);
}

fn lamp(window: &mut Window, rect: Rect, l: &review_render::GuideLight) {
  let [x, y] = l.center;
  if !(0.0..=1.).contains(&x) || !(0.0..=1.).contains(&y) {
    return;
  }
  let [w, h] = [rect.size.width, rect.size.height].map(|v| f32::from(v).max(1.));
  let [r, g, b] = l
    .color
    .map(|c| (c.clamp(0., 1.).powf(1. / 2.2) * 203. + 52.).round() as u32);
  let color = (r << 24) | (g << 16) | (b << 8) | 255;
  let offset = |a: f32, r: f32| [x + r * a.cos() / w, y + r * a.sin() / h];
  let mut points = vec![];
  for i in 0..12 {
    let a = std::f32::consts::TAU * i as f32 / 12.;
    points.push((offset(a, 3.8), offset(a + std::f32::consts::TAU / 12., 3.8)));
    if i % 2 == 0 && l.tip.is_none() {
      points.push((offset(a, 6.4), offset(a, 9.)));
    }
  }
  if let Some([u, v]) = l.tip {
    let (dx, dy) = ((u - x) * w, (v - y) * h);
    if dx.hypot(dy) > 12. {
      let a = dy.atan2(dx);
      points.push((offset(a, 4.), [u, v]));
      for b in [a - 0.52, a + 0.52] {
        points.push(([u, v], [u - 7. * b.cos() / w, v - 7. * b.sin() / h]));
      }
    }
  }
  path(window, rect, points.iter().copied(), 0x0b1325ce, 3.4);
  path(window, rect, points, color, 1.45);
}

fn draw_overlay(
  window: &mut Window,
  rect: Rect,
  overlay: &Overlay,
  active: Option<&(Id, Id)>,
  trail: Option<&crate::preview::Trail>,
) {
  match overlay {
    Overlay::None => (),
    Overlay::Framing(frame) => framing::draw(window, rect, frame),
    Overlay::Subject(guide) => framing::subject(window, rect, guide),
    Overlay::Original(gate) => {
      framing::gate(window, rect, gate.corners, gate.source_margins_px.outside())
    }
    Overlay::Gate { ratio: k, target } => {
      let a = (1. - k) * 0.5;
      let b = 1. - a;
      for (x, y, w, h) in [
        (0., 0., a, 1.),
        (b, 0., a, 1.),
        (a, 0., *k, a),
        (a, b, *k, a),
      ] {
        window.paint_quad(fill(
          Bounds::new(
            pos(rect, [x, y]),
            size(rect.size.width * w, rect.size.height * h),
          ),
          rgba(0x080b1277),
        ));
      }
      let frame = [[a, a], [b, a], [b, b], [a, b]];
      path(window, rect, ring(frame), 0x0c1516a0, 3.);
      path(window, rect, ring(frame), 0x97fae5ff, 1.4);
      let mut segments = vec![];
      for (i, [x, y]) in frame.into_iter().enumerate() {
        let dx = if i == 1 || i == 2 { -0.02 } else { 0.02 };
        let dy = if i < 2 { 0.035 } else { -0.035 };
        segments.push(([x, y], [x + dx, y]));
        segments.push(([x, y], [x, y + dy]));
      }
      path(window, rect, segments, 0xafffecff, 3.);
      if let Some(p) = target {
        marker(window, rect, *p, 0xffcb80ff, 7.);
      }
    }
    Overlay::Scene(guides, _) => {
      path(
        window,
        rect,
        guides.planes.iter().flat_map(|p| ring(*p)),
        0xb6c6df68,
        0.8,
      );
      if guides.include_camera {
        path(window, rect, ring(guides.gate), 0x0e1819cc, 3.);
        path(window, rect, ring(guides.gate), 0x63e6cbff, 1.5);
        if let Some(rear) = guides.rear {
          path(window, rect, ring(rear), 0xffb467cc, 1.2);
        }
        let from = guides.rear.unwrap_or([guides.eye; 4]);
        path(
          window,
          rect,
          from.into_iter().zip(guides.gate),
          0xffbf76bd,
          1.1,
        );
        if let Some(focus) = guides.focal_plane {
          // Short strokes leave the green frame visible when focus crosses it.
          let dashes = ring(focus)
            .flat_map(|(a, b)| {
              (0..18).map(move |j| {
                let at = |fraction: f32| {
                  std::array::from_fn(|axis| a[axis] + (b[axis] - a[axis]) * fraction)
                };
                (at(j as f32 / 18.), at((j as f32 + 0.61) / 18.))
              })
            })
            .collect::<Vec<_>>();
          path(window, rect, dashes.iter().copied(), 0x170d26ce, 3.);
          path(window, rect, dashes, 0xdba4ffff, 1.6);
        }
      }
      // Keep a deep hierarchy readable. Selection changes only the
      // GPUI overlay, without rerendering any frame or resetting audio.
      // A selected but hidden part must not turn every other subject's
      // rig back on. Another scene on A has no corresponding selection.
      let selected = active.filter(|(scene, _)| {
        guides.layers.iter().any(|l| l.scene == *scene)
          || guides.links.iter().any(|l| l.scene == *scene)
      });
      if selected.is_none() {
        for light in &guides.lights {
          lamp(window, rect, light);
        }
      }
      for link in &guides.links {
        if selected.is_some_and(|(scene, layer)| link.scene != *scene || link.layer != *layer) {
          continue;
        }
        use review_core::LinkKind::*;
        let (color, weight) = match link.kind {
          Bone => (0x71eddaff, 2.6),
          LookAt => (0x9bbdffff, 1.5),
          Parent | Follow => (0xe3eaf6dc, 1.2),
          Unreachable => (0xff775fff, 2.5),
        };
        let line = [(link.from, link.to)];
        path(window, rect, line, 0x151826a0, weight + 1.8);
        path(window, rect, line, color, weight);
        marker(window, rect, link.to, color, 3.5);
      }
      if let Some((scene, layer)) = selected {
        for item in &guides.layers {
          if item.scene == *scene && item.layer == *layer {
            if let Some(grid) = item.grid_lines() {
              path(window, rect, grid.interior.iter().copied(), 0x111929b4, 2.9);
              path(window, rect, grid.interior, 0x75d8fff8, 1.5);
              path(window, rect, grid.boundary.iter().copied(), 0x121a28ed, 4.);
              path(window, rect, grid.boundary, 0xf4f9ffff, 1.65);
              continue;
            }
            if let Some(back) = item.back {
              let sides = ring(back).chain(back.into_iter().zip(item.outline));
              let sides: Vec<_> = sides.collect();
              path(window, rect, sides.iter().copied(), 0x121a28ae, 2.8);
              path(window, rect, sides, 0xc5dcf7c4, 1.3);
            }
            path(window, rect, ring(item.outline), 0x121a28ed, 4.);
            path(window, rect, ring(item.outline), 0xf4f9ffff, 1.6);
          }
        }
      }
      if let Some(path) = trail {
        trails::draw(window, rect, guides, path);
      }
      if let Some(p) = guides.target {
        path(window, rect, [(guides.eye, p)], 0xffcb80c4, 1.5);
        marker(window, rect, p, 0xffcb80ff, 7.);
      }
      if !guides.include_camera {
        return;
      }
      let [x, y] = guides.eye;
      let camera = [
        [x - 0.017, y - 0.017],
        [x + 0.017, y - 0.017],
        [x + 0.017, y + 0.017],
        [x - 0.017, y + 0.017],
      ];
      path(window, rect, ring(camera), 0xffbd74ff, 2.);
      let sign = if guides.gate[0][0] < x { -1. } else { 1. };
      let x1 = x + sign * 0.017;
      let x2 = x + sign * 0.032;
      path(
        window,
        rect,
        ring([
          [x1, y - 0.009],
          [x2, y - 0.022],
          [x2, y + 0.022],
          [x1, y + 0.009],
        ]),
        0xffbd74ff,
        2.,
      );
    }
  }
}

pub(super) fn still(image: Still) -> impl IntoElement {
  surface(image, false)
}

pub(super) fn surface(image: Still, cover: bool) -> impl IntoElement {
  selected_surface(image, cover, None, None, Zoom::default(), None, None)
}

fn selected_surface(
  image: Still,
  cover: bool,
  active: Option<(Id, Id)>,
  paint: Option<crate::preview::Paint>,
  zoom: Zoom,
  hit: Option<PointerFrame>,
  trail: Option<crate::preview::Trail>,
) -> impl IntoElement {
  canvas(
    |_, _, _| (),
    move |bounds, _, window, _| {
      let Some(layout) = zoom.frame(bounds, image.size, window.scale_factor(), cover) else {
        return;
      };
      if let Some(hit) = hit {
        hit.set(Some(layout));
      }
      let frame = layout.picture;
      window.paint_surface(frame, image.surface.buffer());
      if let Some(event) = paint {
        event.submit();
      }
      if !matches!(&image.overlay, Overlay::None) {
        window.with_content_mask(Some(gpui::ContentMask { bounds: frame }), |window| {
          draw_overlay(
            window,
            frame,
            &image.overlay,
            active.as_ref(),
            trail.as_ref(),
          );
        });
      }
    },
  )
  .size_full()
}

impl Review {
  pub(super) fn clip_tabs(&self, width: f32, cx: &mut Context<Self>) -> Div {
    let mut tabs = row()
      .bg(rgb(BG))
      .rounded(px(7.))
      .p(px(3.))
      .gap(px(2.))
      .flex_none();
    for (mode, glyph, label, id, help) in [
      (
        ClipView::Original,
        Icon::Image,
        "Full frame",
        "clip-view-original",
        "Show the full frame without a camera crop    1",
      ),
      (
        ClipView::Gate,
        Icon::Guides,
        "Gate",
        "clip-gate",
        "Show the camera gate and measured guide on the full frame    2",
      ),
      (
        ClipView::Framed,
        Icon::Camera,
        "Framed",
        "clip-framed",
        "Preview the suggested camera    3",
      ),
    ] {
      let filmed = self.model.viewpoints() == crate::model::Viewpoints::Film;
      let help = if filmed {
        help.split("    ").next().unwrap_or(help)
      } else {
        help
      };
      let active = self.model.view_mode() == Mode::Camera && self.model.clip_view == mode;
      let target = clickable(id, help)
        .h(px(25.))
        .gap(px(6.))
        .px(px(if width > 550. { 9. } else { 7. }))
        .rounded(px(5.))
        .when(active, |b| b.bg(rgb(HOVER)))
        .hover(|s| s.bg(rgb(HOVER)))
        .child(
          self.trace_control(
            id,
            div()
              .size(px(15.))
              .child(glyph.draw(if active { MINT } else { DIM }, 15.)),
          ),
        )
        .when(width > 550., |b| {
          b.child(strong(label, if active { TEXT } else { SOFT }, 12.))
        })
        .on_click(cx.listener(move |v, _, w, c| v.apply(Action::ClipView { mode }, w, c)));
      tabs = tabs.child(target);
    }
    tabs
  }

  fn solo_notice(&self, reference: bool) -> Option<&'static str> {
    use crate::model::SoloFrame;
    let scope = self.model.visibility.solo.as_ref()?.scope();
    Some(match self.preview.solo_frame(reference)? {
      SoloFrame::Applied => return None,
      SoloFrame::Outside if self.model.source.is_some() => "Other input",
      SoloFrame::Outside => "Other shot",
      SoloFrame::Missing if scope == LayerScope::Branch => "Group absent",
      SoloFrame::Missing => "Layer absent",
      SoloFrame::Empty if scope == LayerScope::Branch => "No active parts",
      SoloFrame::Empty => "Layer inactive",
    })
  }

  fn view_toolbar(&self, width: f32, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let views = m.viewpoints();
    let multiple = views.modes().len() > 1;
    let narrow = width
      < if m.source.is_some() && multiple {
        890.
      } else if m.observing() {
        585.
      } else {
        500.
      };
    let mut bar = row()
      .flex_none()
      .h(px(45.))
      .px(px(if narrow { 7. } else { 12. }))
      .gap(px(if narrow { 4. } else { 8. }))
      .bg(rgb(PANEL))
      .border_b_1()
      .border_color(rgb(DARK));
    if let Some(id) = &m.source {
      let parent = m.parent_id().map(|p| m.label(p));
      let back = m
        .back_target()
        .map(|(target, time)| {
          let label = m.label(target);
          match time {
            Some(at) => format!("{label} at {}", elapsed(at)),
            None => label,
          }
        })
        .unwrap_or_else(|| "library".into());
      bar = bar
        .child(button(
          cx,
          "return",
          Icon::Back,
          if m.reference.is_some() {
            format!("Back to {back}")
          } else {
            format!("Back to {back}    Esc")
          },
          false,
          Action::SourceBack {},
        ))
        .when(
          width
            > if m.suggestion().is_some() || multiple {
              900.
            } else {
              460.
            },
          |b| {
            b.child(
              txt(parent.unwrap_or_else(|| "Source".into()), SOFT, 12.).max_w(px(width * 0.26)),
            )
            .child(Icon::Arrow.draw(DIM, 12.))
          },
        )
        .child(
          strong(m.label(id), TEXT, 13.).when(multiple, |s| s.max_w(px((width * 0.25).min(210.)))),
        );
      if m.suggestion().is_some() && !multiple {
        bar = bar.child(self.clip_tabs(width, cx));
      }
    }
    if multiple {
      let mut tabs = row()
        .bg(rgb(BG))
        .rounded(px(7.))
        .p(px(3.))
        .gap(px(2.))
        .flex_none();
      for (mode, glyph, text, key) in [
        (Mode::Camera, Icon::Camera, "Camera", "1"),
        (Mode::Canvas, Icon::Canvas, "Canvas", "2"),
        (Mode::Scene, Icon::Scene, "Scene", "3"),
      ] {
        if !views.modes().contains(&mode) {
          continue;
        }
        let active = m.view_mode() == mode;
        let color = if active { TEXT } else { SOFT };
        tabs = tabs.child(
          clickable(text, format!("{text} view    {key}"))
            .h(px(25.))
            .gap(px(6.))
            .px(px(if narrow { 7. } else { 11. }))
            .rounded(px(5.))
            .when(active, |b| b.bg(rgb(HOVER)))
            .hover(|s| s.bg(rgb(HOVER)))
            .child(
              self.trace_control(
                format!("view-{key}"),
                div()
                  .size(px(15.))
                  .child(glyph.draw(if active { MINT } else { DIM }, 15.)),
              ),
            )
            .when(!narrow && width > 515., |b| {
              b.child(strong(text, color, 12.))
            })
            .on_click(cx.listener(move |v, _, w, c| v.apply(Action::Mode { mode }, w, c))),
        );
      }
      bar = bar.child(tabs);
      if m.source.is_none()
        && let Some(pair) = m.timeline_overlap()
        && width > if m.observing() { 736. } else { 654. }
      {
        let text = if m.mode == Mode::Camera {
          format!(
            "{}   {}",
            blend_name(pair.transition.blend),
            blend_progress(pair.progress)
          )
        } else if m.inspect_outgoing.is_some() {
          format!("Outgoing · {}", m.timeline_label(&pair.outgoing.shot))
        } else {
          format!("Incoming · {}", m.timeline_label(&pair.incoming.shot))
        };
        bar = bar
          .child(Icon::Blend.draw(BLUE, 15.))
          .child(txt(text, BLUE, 12.));
      }
    }
    if multiple
      && m.view_mode() == Mode::Camera
      && m.suggestion().is_some()
      && m.clip_view != ClipView::Original
    {
      let label = if m.clip_view == ClipView::Framed {
        "Framed"
      } else {
        "Gate"
      };
      bar = bar.child(
        clickable("clear-clip-view", format!("{label} · Return to full frame"))
          .h(px(25.))
          .gap_1()
          .px_1()
          .rounded(px(5.))
          .bg(rgb(SELECTED))
          .hover(|s| s.bg(rgb(HOVER)))
          .child(self.trace_control("clear-clip-view", strong(label, MINT, 11.)))
          .child(Icon::Reset.draw(MINT, 13.))
          .on_click(cx.listener(|v, _, w, c| {
            v.apply(
              Action::ClipView {
                mode: ClipView::Original,
              },
              w,
              c,
            )
          })),
      );
    }
    bar = bar.child(space());
    if self.proxies.busy()
      || !self.proxies.local.summary.pieces.is_empty()
      || self.can_choose_quality()
    {
      bar = bar.child(self.proxy_button(width, cx));
    }
    if self.can_choose_quality() {
      bar = bar.child(self.quality_button(width, cx));
    }
    if self.can_show_trails() {
      let active = self.model.motion_trails && m.guides;
      bar = bar.child(self.trace_control(
        "motion-trails",
        div().flex_none().child(button(
          cx,
          "motion-trails",
          Icon::Trail,
          if active {
            "Hide motion paths    P"
          } else {
            "Show motion paths    P"
          },
          active,
          Action::MotionTrails { enabled: !active },
        )),
      ));
    }
    if m.observing() && m.selected_part().is_some() {
      bar = bar.child(button(
        cx,
        "frame-part",
        Icon::Fit,
        if m.frame_layer {
          "Show whole scene    F"
        } else {
          "Frame selected layer    F"
        },
        m.frame_layer,
        Action::FrameLayer {
          enabled: !m.frame_layer,
        },
      ));
    }
    if m.guide_view() {
      let on = m.visible_guides();
      let title = match (m.shot_camera_pair(), on) {
        (true, true) => "Hide recorded guides    G",
        (true, false) => "Show the recorded guide through both cameras    G",
        (false, true) if m.shot_original_pair() => "Hide the shot frame on the original    G",
        (false, false) if m.shot_original_pair() => "Show the shot frame on the original    G",
        (false, true) => "Hide guides    G",
        (false, false) => "Show guides    G",
      };
      bar = bar.child(self.trace_control(
        "guides",
        div().flex_none().child(button(
          cx,
          "guides",
          Icon::Guides,
          title,
          on,
          Action::Guides { visible: !on },
        )),
      ));
    }
    if let Some(solo) = &m.visibility.solo {
      let (owner, layer) = solo.key();
      let scope = solo.scope();
      let name = crate::model::part_name(&m.project, owner, layer);
      let context = if scope == LayerScope::Branch {
        let count = m
          .project
          .scene_parts(owner)
          .ok()
          .and_then(|p| p.branch(layer))
          .map_or(0, |b| b.len());
        count_label(count, "part")
      } else {
        "Layer".to_owned()
      };
      let notice = self.solo_notice(false);
      let color = if notice.is_some() { AMBER } else { MINT };
      let label = format!(
        "End solo · {name} · {context} in {}    {}",
        m.label(owner),
        notice.unwrap_or("Keep other preview settings")
      );
      let action = Action::PreviewLayer {
        owner: owner.clone(),
        layer: layer.clone(),
        scope,
        mode: LayerMode::ClearSolo,
      };
      let show_name = width
        > if m.source.is_some() {
          1020.
        } else if m.observing() {
          900.
        } else {
          700.
        };
      let exit = clickable("end-layer-solo", label)
        .h(px(27.))
        .px(px(6.))
        .gap_1()
        .flex_none()
        .rounded(px(5.))
        .bg(rgb(SELECTED))
        .hover(|s| s.bg(rgb(HOVER)))
        .child(Icon::Solo.draw(color, 15.))
        .when(show_name && m.timeline_overlap().is_none(), |b| {
          b.child(txt(name, color, 11.).max_w(px(101.)))
            .when(notice.is_none(), |b| b.child(txt(context, SOFT, 10.)))
        })
        .when_some(
          notice.filter(|_| {
            m.reference.is_none()
              && width
                > if m.observing() || m.source.is_some() {
                  620.
                } else {
                  400.
                }
          }),
          |b, notice| b.child(strong(notice, AMBER, 10.5)),
        )
        .child(Icon::Close.draw(color, 12.))
        .on_click(cx.listener(move |v, _, w, c| v.apply(action.clone(), w, c)));
      bar = bar.child(self.trace_control("end-layer-solo", div().flex_none().child(exit)));
    }
    let overrides = self.preview.warnings || m.visibility != crate::model::Visibility::default();
    if overrides || m.observing() {
      if overrides
        && m.visibility.solo.is_none()
        && width > 730.
        && m.timeline_overlap().is_none()
        && m.source.is_none()
      {
        bar = bar.child(txt("Preview only", AMBER, 11.));
      }
      bar = bar.child(button(
        cx,
        "clear",
        Icon::Reset,
        if m.source.is_some() {
          "Reset observer and visibility"
        } else {
          "Reset observer and visibility    Esc"
        },
        overrides,
        Action::ResetPreview {},
      ));
    }
    if m.source.is_none() && m.cuts.is_empty() && m.reference.is_none() {
      return bar;
    }
    let comparing = m.reference.is_some();
    if m.offer_original() {
      bar = bar.child(self.trace_control(
        "compare-framing",
        div().flex_none().child(button(
          cx,
          "compare-framing",
          Icon::Compare,
          "Compare the suggested camera with the full frame    B",
          false,
          Action::CompareFraming {},
        )),
      ));
    } else if comparing || m.comparison_choice().is_some() {
      let target = if comparing {
        None
      } else {
        m.comparison_choice()
      };
      let name = target.map_or("End A/B comparison    B".to_owned(), |id| {
        format!("Compare with {}    B", m.revision_name(id))
      });
      bar = bar.child(button(
        cx,
        "compare",
        Icon::Compare,
        name,
        comparing,
        Action::Compare { revision: target },
      ));
    }
    bar
  }

  fn pane(
    &self,
    reference: bool,
    width: f32,
    pair_width: Option<f32>,
    cx: &mut Context<Self>,
  ) -> Div {
    let m = &self.model;
    let mut pane = column()
      .map(|p| match pair_width {
        Some(w) => p.flex_none().w(px(w)),
        None => p.flex_1(),
      })
      .h_full()
      .overflow_hidden()
      .justify_center()
      .items_center();
    let scene_caption = pair_width.is_some() && m.observing();
    let lens = pair_width
      .and_then(|_| comparison::LensLabel::from_values(self.preview.shown_zoom(reference)));
    let reading = |value: &comparison::LensLabel| {
      let key = if reference {
        "monitor-zoom-a"
      } else {
        "monitor-zoom-b"
      };
      self.trace_control(key, value.draw(reference))
    };
    if let Some(other) = &m.reference {
      let choice = match (&other.source, reference) {
        (ReferenceSource::ShotCameras { .. }, side) => self.shot_camera_label(side),
        (ReferenceSource::ShotOriginal { .. }, side) => self.original_label(side),
        (ReferenceSource::ClipFraming { .. }, true) => if m.clip_view == ClipView::Framed {
          "Full frame · Gate"
        } else {
          "Full frame"
        }
        .into(),
        (ReferenceSource::ClipFraming { .. }, false) => if m.clip_view == ClipView::Framed {
          "Framed"
        } else {
          "Gate"
        }
        .into(),
        (ReferenceSource::BeforeGrade { owner, pass }, side) => self.grade_label(owner, pass, side),
        (ReferenceSource::Candidate { path, .. }, true) => format!("Candidate  ·  {path}"),
        (ReferenceSource::Candidate { id, .. }, false) => self
          .files
          .link(id)
          .map(|source| format!("Current  ·  {}", source.path))
          .unwrap_or_else(|| "Current path".to_owned()),
        (ReferenceSource::Working { name, status }, true) => {
          format!("{name}  ·  Snapshot {}", status.generation)
        }
        (ReferenceSource::Working { .. }, false) => {
          format!("{}  ·  Live", self.alternatives.active_name())
        }
        (ReferenceSource::Thread { point, .. }, true) => {
          if m.source.is_none() && m.sequence.as_ref() == Some(&point.sequence) {
            "Saved cut".into()
          } else {
            "Comment snapshot".into()
          }
        }
        (ReferenceSource::Thread { .. } | ReferenceSource::Delivery { .. }, false)
          if m.visibility != crate::model::Visibility::default() =>
        {
          "Live · Preview changes".into()
        }
        (ReferenceSource::Thread { .. }, false) if m.time_compare() && !m.reference_only() => {
          "Live · Same time".into()
        }
        (ReferenceSource::Delivery { id, sequence, .. }, true) => {
          let label = if m.source.is_none() && m.sequence.as_ref() == Some(sequence) {
            "Export"
          } else {
            "Snapshot"
          };
          format!("{label}  ·  {}", &id.simple().to_string()[..8])
        }
        (ReferenceSource::Delivery { .. } | ReferenceSource::Thread { .. }, false) => {
          format!("{}  ·  Live", self.alternatives.active_name())
        }
        (ReferenceSource::Revision { revision }, true) => m.revision_name(*revision),
        (ReferenceSource::Base { revision }, true) => {
          format!("Base · {}", m.revision_name(*revision))
        }
        (ReferenceSource::Update { target, combined }, true) => {
          if *combined {
            "Combined preview".to_owned()
          } else {
            format!("{} · {}", target.branch, m.revision_name(target.head))
          }
        }
        (ReferenceSource::Update { .. }, false) => {
          if self.versions.stale(m).is_some() {
            format!("Frozen · Snapshot {}", m.status.generation)
          } else {
            format!("Working · Snapshot {}", m.status.generation)
          }
        }
        (_, false) if m.status.dirty => self.alternatives.active_name(),
        (_, false) => m.revision_name(m.status.base),
      };
      let choice = if reference
        && let Some(id) = &m.source
        && m.plot_source().is_none()
        && m.gap_at(true, self.preview.monitor_slot(m)).is_none()
        && let Some(actual) =
          crate::model::Viewpoints::of(&other.project, id).fallback(m.view_mode())
      {
        let fallback = match actual {
          Mode::Camera => "Full frame",
          Mode::Canvas => "Canvas",
          Mode::Scene => "Scene",
        };
        format!("{choice} · {fallback}")
      } else if reference
        && m.view_mode() == Mode::Camera
        && !m.framing_pair()
        && m.clip_view != ClipView::Original
        && let Some(id) = &m.source
        && other
          .project
          .clip(id)
          .is_ok_and(|c| c.suggested_camera.is_none())
      {
        format!("{choice} · Full frame")
      } else {
        choice
      };
      let notice = self.solo_notice(reference);
      let title = if let Some(reason) = notice {
        if width < 585. {
          reason.to_owned()
        } else {
          format!("{reason} · {choice}")
        }
      } else {
        choice.clone()
      };
      let title_id = if reference {
        "pane-title-a"
      } else {
        "pane-title-b"
      };
      let time = if reference && m.shot_original_pair() {
        self
          .preview
          .shown_original()
          .and_then(|input| input.source_at)
      } else {
        self.preview.shown_time(m, reference)
      };
      let compact = width < 650.;
      let role = comparison::badge(&other.source, reference, false);
      let listen = format!("Listen to {role} · {choice}");
      let mut help = match notice {
        Some(reason) => format!("{choice}  ·  {reason}"),
        None => choice,
      };
      let proxy = self.proxy_label(reference);
      if let Some(reading) = &lens {
        help.push_str("    ");
        help.push_str(&reading.help);
      }
      let badge = comparison::badge(&other.source, reference, compact);
      let visible = lens.as_ref().filter(|value| {
        !scene_caption
          && value.fits(
            pair_width.unwrap_or_default(),
            m.audio_pair(),
            proxy.is_some(),
            compact,
            badge,
          )
      });
      pane = pane.child(
        row()
          .flex_none()
          .w_full()
          .justify_center()
          .h(px(30.))
          .gap(px(if compact { 4. } else { 8. }))
          .child(card(
            badge,
            if reference { BLUE } else { MINT },
            if reference { 0x2c3a55 } else { SELECTED },
          ))
          .child(icons::hinted(
            strong(
              title,
              if notice.is_some() { AMBER } else { TEXT },
              if width < 585. { 11. } else { 12. },
            ),
            title_id,
            help,
          ))
          .when_some(proxy, |row, label| row.child(label))
          .when_some(visible, |row, value| row.child(reading(value)))
          .when_some(time, |row, at| {
            let label = if let Some((_, local)) = self.preview.shown_filming(m, reference) {
              format!("Shot {}", elapsed(local))
            } else {
              elapsed(at)
            };
            let time = mono(label, SOFT, 10.5).flex_none();
            if let Some(reading) = lens
              .as_ref()
              .filter(|_| !scene_caption && visible.is_none())
            {
              let id = if reference {
                "clock-zoom-a"
              } else {
                "clock-zoom-b"
              };
              row.child(
                icons::hinted(time, id, reading.help.clone()).aria_label(reading.help.clone()),
              )
            } else {
              row.child(time)
            }
          })
          .when(m.audio_pair(), |row| {
            let side = if reference { Audition::A } else { Audition::B };
            let active = self.audition == side;
            let key = if reference { "listen-a" } else { "listen-b" };
            row.child(
              self.trace_control(
                key,
                div().flex_none().child(
                  button(
                    cx,
                    key,
                    if active && !self.transport.muted {
                      Icon::Volume
                    } else {
                      Icon::Muted
                    },
                    listen,
                    active,
                    Action::Audition { side },
                  )
                  .size(px(25.)),
                ),
              ),
            )
          }),
      );
    }
    let mut surface = column()
      .w_full()
      .flex_1()
      .justify_center()
      .items_center()
      .overflow_hidden();
    if let Some(location) = self.missing_original(reference) {
      let name = self.folder_label(&location.folder);
      let path = self.file_location(Some(&location.folder), &location.path);
      let id = if reference {
        "locate-reference-folder"
      } else {
        "locate-working-folder"
      };
      surface = surface
        .px_3()
        .gap_2()
        .child(Icon::Folder.draw(AMBER, 24.))
        .child(strong("Original offline", AMBER, 14.))
        .child(panels::detail(path).max_w_full().text_center())
        .when(
          !self.show_library || !self.files.open || !self.folders.open,
          |s| {
            s.child(
              clickable(id, format!("Show source folder · {name}"))
                .gap_2()
                .px_2()
                .h(px(30.))
                .rounded(px(5.))
                .bg(rgb(RAISED))
                .hover(|s| s.bg(rgb(HOVER)))
                .child(Icon::Link.draw(MINT, 16.))
                .child(self.trace_control(id, strong("Show source folder", MINT, 12.)))
                .on_click(
                  cx.listener(|v, _, w, c| v.apply(Action::FolderPanel { open: true }, w, c)),
                ),
            )
          },
        );
    } else if let Some(id) = m.plot_source()
      && m.gap(reference) != Some(Gap::NoSource)
    {
      surface = surface.child(self.plot(id, reference));
    } else if let Some(gap) = self.preview.shown_gap(m, reference) {
      surface = surface.child(self.gap_panel(gap, reference, cx));
    } else {
      surface = match self.preview.image(reference) {
        Some(Ok(frame)) => {
          let mut image = frame.clone();
          if reference && m.shot_original_pair() {
            if m.visible_guides()
              && let Some(gate) = self
                .preview
                .shown_original()
                .and_then(|input| input.outline)
            {
              image.overlay = Overlay::Original(Box::new(gate));
            }
          } else if m.shot_camera_pair() {
            if let Some(guide) = self
              .preview
              .guide_sample(m)
              .and_then(|s| s.guide(reference, image.size))
            {
              image.overlay = Overlay::Subject(Box::new(guide));
            }
          } else if !m.guides && !matches!(&image.overlay, Overlay::Framing(_)) {
            image.overlay = Overlay::None;
          }
          let hit: Option<PointerFrame> = self.can_zoom_monitor().then(Default::default);
          if let Some(hit) = hit.clone() {
            surface = surface
              .when(self.image_zoom.scale != Scale::Fit, |s| s.cursor_grab())
              .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, e: &gpui::MouseDownEvent, w, c| {
                  let Some(layout) = hit.get() else {
                    return;
                  };
                  let Some(center) = layout.subject(e.position) else {
                    return;
                  };
                  if e.click_count == 2 {
                    v.apply(
                      Action::MonitorZoom {
                        scale: v.image_zoom.scale.toggle(),
                        center: Some(center),
                      },
                      w,
                      c,
                    );
                  } else {
                    v.drag = Pan::begin(layout, e.position, v.image_zoom).map(Drag::Pan);
                  }
                }),
              );
          }
          surface.child(selected_surface(
            image,
            false,
            m.expanded_layer.clone(),
            self.preview.monitor_paint(m, &self.transport, reference),
            self.image_zoom,
            hit,
            self.trails.get(m, &self.preview, reference),
          ))
        }
        Some(Err(err)) => surface
          .gap_2()
          .child(Icon::Hidden.draw(AMBER, 24.))
          .child(strong("Preview unavailable", AMBER, 14.))
          .child(
            div()
              .px_5()
              .text_size(px(12.))
              .text_color(rgb(SOFT))
              .child(err.message.clone()),
          )
          .when(
            !reference && (!self.show_library || !self.files.open),
            |s| s.child(self.locate_file(cx)),
          )
          .when(!reference && self.files.open && m.source.is_none(), |s| {
            if let Some((id, _)) = m.candidate() {
              s.child(button(
                cx,
                "view-candidate",
                Icon::Link,
                "Review matching file",
                false,
                Action::SelectSource {
                  layer: None,
                  at: None,
                  id: Some(id.clone()),
                },
              ))
            } else {
              s
            }
          }),
        None => {
          let caption = if let Some(error) = &self.preview.error {
            txt(error.clone(), SOFT, 13.)
          } else if m.picture_cuts().is_empty() && m.source.is_none() {
            txt("Choose a source or add a shot", SOFT, 13.)
          } else {
            txt("Loading frame…", SOFT, 13.).when_some(
              self.preview.loading_paint(reference),
              |label, record| {
                label.relative().child(
                  canvas(
                    |_, _, _| (),
                    move |bounds, _, _, _| {
                      if bounds.size.width > px(0.) && bounds.size.height > px(0.) {
                        record();
                      }
                    },
                  )
                  .absolute()
                  .inset_0(),
                )
              },
            )
          };
          surface.child(caption)
        }
      };
    }
    pane
      .child(surface)
      .when(scene_caption, |b| {
        // The reading stays below the picture with guides on or off.
        // Both sides keep their image bounds when a path appears.
        let available = pair_width.unwrap_or_default() - if lens.is_some() { 70. } else { 0. };
        b.child(
          row()
            .h(px(trails::READING_HEIGHT))
            .flex_none()
            .w_full()
            .overflow_hidden()
            .justify_center()
            .gap_2()
            .when_some(lens.as_ref(), |r, value| r.child(reading(value)))
            .when(self.show_paths(), |r| {
              r.child(self.path_reading(reference, available.max(0.)))
            }),
        )
      })
      .when(self.coloring() && self.scopes_open, |parent| {
        parent.child(self.scope_chart(reference))
      })
  }

  fn still_info(&self) -> Div {
    let m = &self.model;
    let Some(obj) = m
      .source
      .as_ref()
      .and_then(|id| m.project.get(id).ok())
      .map(|entry| &entry.object)
    else {
      return div();
    };
    let (icon, size) = match obj {
      Object::Media(media) => {
        let MediaKind::Image { size } = media.media else {
          return div();
        };
        (Icon::Image, size)
      }
      Object::Title(t) => (Icon::Title, t.size),
      _ => return div(),
    };
    row()
      .flex_none()
      .h(px(34.))
      .px_3()
      .gap_2()
      .bg(rgb(PANEL))
      .child(icon.draw(SOFT, 15.))
      .child(mono(
        format!("{} × {} px", size.width, size.height),
        TEXT,
        12.,
      ))
      .child(space())
      .when_some(m.occurrences.as_ref().ok(), |bar, uses| {
        bar.child(txt(count_label(uses.len(), "use"), SOFT, 12.))
      })
  }

  fn controls(&self, width: f32, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    if m.duration() == Time::ZERO {
      return self.still_info();
    }
    let t = &self.transport;
    let stamp = |time| {
      if m.source.is_some() {
        elapsed(time)
      } else {
        timecode(time, m.step())
      }
    };
    let mut bar = row()
      .flex_none()
      .gap(px(3.))
      .px(px(12.))
      .h(px(46.))
      .bg(rgb(PANEL))
      .child(if (t.buffering || t.video_buffering) && width <= 525. {
        strong("Buffering…", AMBER, 12.)
      } else {
        // The playhead or source handle follows the pointer immediately.
        // Keep this counter on the picture, including during a slow seek.
        let shown = self.preview.monitor_slot(m);
        self.trace_control("monitor-time", mono(stamp(shown), MINT, 13.))
      });
    if width > 525. {
      bar = bar.child(if t.buffering {
        strong("Buffering audio…", AMBER, 12.).ml(px(6.))
      } else if t.video_buffering {
        strong(
          if t.preparing() {
            "Preparing video…"
          } else {
            "Buffering video…"
          },
          AMBER,
          12.,
        )
        .ml(px(6.))
      } else {
        let length = if m.source.is_some() {
          elapsed(m.duration())
        } else {
          frame_stamp(sequence_frames(m.duration(), m.step()), m.step())
        };
        mono(format!(" / {length}"), DIM, 12.)
      });
    }
    bar = bar.child(space());
    let filming = (width >= 405. && m.reference.is_none())
      .then(|| self.preview.shown_filming(m, false))
      .flatten();
    let source_jumps = m.occurrences.as_ref().ok().filter(|uses| {
      m.source.is_some() && uses.has_ranges() && width > if filming.is_some() { 590. } else { 428. }
    });
    let nav = |forward: bool, cx: &mut Context<Review>| {
      let cuts = m.picture_cuts();
      let adjacent = if forward {
        cuts.get(cuts.partition_point(|c| c.span.start <= m.at))
      } else {
        let before = cuts.partition_point(|c| c.span.start < m.at);
        cuts[..before].last()
      };
      let action = if let Some(cut) = adjacent {
        Action::SelectShot {
          placement: cut.placement.clone(),
        }
      } else {
        Action::Seek {
          at: if forward { m.duration() } else { Time::ZERO },
        }
      };
      let (id, icon, title) = if forward {
        ("next-shot", Icon::Next, "Next shot")
      } else {
        ("prev-shot", Icon::Prev, "Previous cut")
      };
      self.trace_control(
        id,
        div()
          .flex_none()
          .child(button(cx, id, icon, title, false, action)),
      )
    };
    if m.source.is_none() && width > 428. {
      bar = bar.child(nav(false, cx));
    } else if let Some(ranges) = source_jumps {
      bar = bar.child(self.use_jump(ranges, false, cx));
    }
    bar = bar.child(button(
      cx,
      "step-back",
      Icon::StepBack,
      "Previous frame    ←",
      false,
      Action::Step { forward: false },
    ));
    let toggle = if t.playing() {
      button(
        cx,
        "pause",
        Icon::Pause,
        "Pause    Space",
        true,
        Action::Pause {},
      )
    } else {
      button(
        cx,
        "play",
        Icon::Play,
        "Play    Space",
        false,
        Action::Play {},
      )
    };
    bar = bar.child(toggle.bg(rgb(HOVER)).rounded(px(16.)).size(px(32.)));
    bar = bar.child(button(
      cx,
      "step-forward",
      Icon::StepForward,
      "Next frame    →",
      false,
      Action::Step { forward: true },
    ));
    if m.source.is_none() && width > 428. {
      bar = bar.child(nav(true, cx));
    } else if let Some(ranges) = source_jumps {
      bar = bar.child(self.use_jump(ranges, true, cx));
    }
    bar = bar.child(space());
    if let Some((shot, local)) = filming {
      let title = m.label(shot);
      let id = shot.clone();
      let time = elapsed(local);
      bar = bar.child(
        clickable("open-filming", format!("Open {title} at {time}"))
          .h(px(28.))
          .px_1()
          .gap_1()
          .rounded(px(4.))
          .hover(|s| s.bg(rgb(HOVER)))
          .child(self.trace_control(
            "open-filming",
            div().size(px(15.)).child(Icon::Shot.draw(BLUE, 15.)),
          ))
          .when(width >= 485., |s| {
            s.child(
              txt(
                if width > 750. {
                  title
                } else {
                  "Shot".to_owned()
                },
                SOFT,
                11.,
              )
              .max_w(px(108.)),
            )
          })
          .child(mono(time, BLUE, 11.))
          .on_click(cx.listener(move |v, _, w, c| {
            v.apply(
              Action::InspectInput {
                id: id.clone(),
                at: local,
              },
              w,
              c,
            )
          })),
      );
    } else if width > 535. {
      bar = bar.child(div().w(px(44.)));
    }
    bar
      .child(button(
        cx,
        "loop",
        Icon::Loop,
        "Loop playback    L",
        t.looping,
        Action::Loop {
          enabled: !t.looping,
        },
      ))
      .child(button(
        cx,
        "volume",
        if t.muted { Icon::Muted } else { Icon::Volume },
        if t.muted { "Unmute    M" } else { "Mute    M" },
        t.muted,
        Action::Mute { muted: !t.muted },
      ))
  }

  fn source_scrubber(&self, left: f32, width: f32, cx: &mut Context<Self>) -> Stateful<Div> {
    let m = &self.model;
    let duration = m.duration().as_seconds();
    let extent = width - 28.;
    let progress = (m.current().as_seconds() / duration) as f32;
    let mut track = div()
      .relative()
      .w_full()
      .h(px(4.))
      .rounded(px(2.))
      .bg(rgb(HOVER))
      .child(
        div()
          .h_full()
          .w(px(extent * progress))
          .rounded(px(2.))
          .bg(rgb(MINT)),
      );
    if let Some(id) = &m.source
      && let Ok(Object::Clip(clip)) = m.project.get(id).map(|e| &e.object)
    {
      if let Some(path) = &clip.suggested_camera {
        // Coalesce dense paths to at most one tick per four pixels.
        let mut previous = -4.;
        for key in &path.keys {
          let x = (key.at.as_seconds() / duration) as f32 * extent;
          if x - previous < 4. {
            continue;
          }
          previous = x;
          track = track.child(
            div()
              .absolute()
              .left(px(x - 1.))
              .top(px(-5.))
              .w(px(2.))
              .h(px(5.))
              .bg(rgb(BLUE)),
          );
        }
      }
      for moment in &clip.moments {
        let x = (moment.at.as_seconds() / duration) as f32 * extent;
        track = track.child(
          div()
            .absolute()
            .left(px(x))
            .top(px(-3.))
            .w(px(2.))
            .h(px(10.))
            .bg(rgb(AMBER)),
        );
      }
    }
    let clips = m
      .source
      .as_ref()
      .and_then(|id| self.library.clip_inputs.get(id));
    let ranges = m.occurrences.as_ref().ok().filter(|uses| uses.has_ranges());
    if clips.is_some() || ranges.is_some() {
      track = track.child(selections::marks(
        clips.map(|trims| trims.coverage.clone()),
        ranges,
        duration,
        m.current(),
      ));
    }
    let knob = div()
      .absolute()
      .left(px(extent * progress - 5.))
      .top(px(-3.))
      .size(px(10.))
      .rounded(px(5.))
      .bg(rgb(TEXT));
    let mut help = String::from("Seek in source");
    if self.framing.report(m).is_some_and(|r| !r.spans.is_empty()) {
      track = self.guide_marks(
        track,
        |at| (at.as_seconds() / duration) as f32 * extent,
        extent,
        -4.,
      );
      help.push_str(" · Amber marks above show guides outside the frame");
    }
    if clips.is_some() {
      help.push_str(" · Clips above");
    }
    if ranges.is_some() {
      help.push_str(" · Uses below · Green in this sequence · Gray in others");
    }
    icons::hinted(row(), "source-rail", help.clone())
      .aria_label("Seek in source")
      .aria_description(help)
      .w_full()
      .flex_none()
      .h(px(18.))
      .bg(rgb(PANEL))
      .px(px(14.))
      .cursor_pointer()
      .child(self.trace_control("source-scrubber", track.child(knob)))
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, e: &gpui::MouseDownEvent, w, c| {
          v.start_scrub(e.position.x, left + 14., extent, w, c)
        }),
      )
  }

  fn displayed_angle(&self) -> crate::preview::ViewAngle {
    self
      .preview
      .shown_observer()
      .unwrap_or_else(|| self.model.pose().into())
  }

  pub(super) fn monitor(
    &self,
    left: f32,
    width: f32,
    compact: bool,
    cx: &mut Context<Self>,
  ) -> Div {
    let m = &self.model;
    let observing = m.observing();
    let mut monitor = column()
      .flex_1()
      .bg(rgb(DARK))
      .child(self.view_toolbar(width, cx));
    let inset = if compact { 6. } else { 13. };
    let gap = 5.;
    let divider = 1.;
    // Each pane must start at the same subpixel phase. Sharing a
    // fractional remainder between two flex items shifts the second
    // picture by half a pixel. Leave that space around the pair instead.
    let pair_width = m.reference.as_ref().map(|_| {
      ((width - 2. * inset - 2. * gap - divider) * 0.5)
        .floor()
        .max(0.)
    });
    // In a Scene comparison spend the vertical margin on the per-pane
    // reading before reducing the image. Preserve horizontal registration.
    let vertical = if pair_width.is_some() && observing {
      (inset - 0.5 * trails::READING_HEIGHT).max(0.).floor()
    } else {
      inset
    };
    let mut display = row()
      .w_full()
      .justify_center()
      .flex_1()
      .min_h_0()
      .items_stretch()
      .px(px(inset))
      .py(px(vertical))
      .gap(px(gap))
      .overflow_hidden();
    if pair_width.is_some() {
      display = display
        .child(self.pane(true, width, pair_width, cx))
        .child(div().flex_none().h_full().w(px(divider)).bg(rgb(EDGE)));
    }
    display = display.child(self.pane(false, width, pair_width, cx));
    if observing {
      display = display
        .cursor_grab()
        .on_mouse_down(
          MouseButton::Left,
          cx.listener(|v, e: &gpui::MouseDownEvent, _, _| {
            let Observer { yaw, pitch, .. } = v.model.pose();
            v.drag = Some(Drag::Orbit {
              start: e.position,
              yaw,
              pitch,
            })
          }),
        )
        .on_scroll(cx.listener(|v, e: &gpui::ScrollEvent, w, c| {
          let Observer {
            yaw, pitch, zoom, ..
          } = v.model.pose();
          let amount = f64::from(f32::from(e.delta.pixel_delta(px(18.)).y));
          v.apply(
            Action::Orbit {
              yaw,
              pitch,
              zoom: (zoom * (amount * 0.008).exp()).clamp(0.1, 8.),
            },
            w,
            c,
          );
        }));
    }
    monitor = monitor.child(display);
    if self.show_paths() {
      monitor = monitor.child(self.trail_legend(width));
    } else if observing {
      let pose = self.displayed_angle();
      let has_focus = [false, true].into_iter().any(|reference| {
        (!reference || m.reference.is_some()) && matches!(self.preview.image(reference),
          Some(Ok(frame)) if matches!(&frame.overlay, Overlay::Scene(guides, _) if guides.focal_plane.is_some()))
      });
      monitor = monitor.child(
        row()
          .flex_none()
          .h(px(24.))
          .gap_2()
          .justify_center()
          .when(!pose.include_camera, |b| {
            b.child(txt("Asset view", MINT, 11.))
          })
          .when(m.guides && pose.include_camera, |b| {
            b.child(txt("Taking camera", AMBER, 11.))
              .child(txt("Frame", MINT, 11.))
              .when(has_focus, |b| b.child(txt("Focus", 0xdba4ff, 11.)))
          })
          .when(!m.guides, |b| b.child(txt("Guides hidden", SOFT, 11.)))
          .child(rule())
          .child(mono(
            format!(
              "{:.0}°  {:.0}°   {:.0}%",
              pose.yaw,
              pose.pitch,
              pose.zoom * 100.
            ),
            SOFT,
            11.,
          ))
          .when_some(
            m.expanded_layer
              .as_ref()
              .filter(|(scene, _)| m.guides && width > 390. && m.inspected_scene() == Some(scene)),
            |b, (scene, part)| {
              b.child(
                txt(crate::model::part_name(&m.project, scene, part), TEXT, 11.).max_w(px(165.)),
              )
            },
          )
          .when(width > 555., |b| {
            b.child(txt("Drag to orbit  ·  Scroll to zoom", DIM, 11.))
          }),
      );
    }
    if m.source.is_some() && m.duration() > Time::ZERO {
      monitor = monitor.child(self.source_scrubber(left, width, cx));
    }
    monitor.child(self.controls(width, cx))
  }
}
