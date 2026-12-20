//! Draw the raster and its guides into exactly the same fitted rectangle.
use super::*;
use crate::render::observer::{Ink, Line};
use crate::review::source_viewer::Pane;
use gpui::{PathBuilder, point, rgba};

const START: u32 = 0xffcd82;
const END: u32 = 0xff8c80;
const FRAME: u32 = 0x53efda;

fn stroke(
  window: &mut Window,
  rect: Bounds<Pixels>,
  lines: &[Line],
  color: u32,
  weight: f32,
  show: impl Fn(Ink) -> bool,
) {
  let mut path = PathBuilder::stroke(px(weight));
  let pos = |[x, y]: [f32; 2]| rect.origin + point(rect.size.width * x, rect.size.height * y);
  let mut any = false;
  for line in lines.iter().filter(|l| show(l.ink)) {
    path.move_to(pos(line.from));
    path.line_to(pos(line.to));
    any = true;
  }
  if any && let Ok(path) = path.build() {
    window.paint_path(path, rgba(color))
  }
}

fn paint_grid(window: &mut Window, rect: Bounds<Pixels>, drawing: &Drawing) {
  let lines = &drawing.lines;
  for (ink, color) in [
    (Ink::Grid, 0x9fb4c21c),
    (Ink::GridMajor, 0xaac4ce43),
    (Ink::FloorX, 0xff95896c),
    (Ink::FloorZ, 0x73abff80),
  ] {
    stroke(window, rect, lines, color, 1., |i| i == ink);
  }
}

fn paint_overlay(
  window: &mut Window,
  rect: Bounds<Pixels>,
  drawing: &Drawing,
  selected: Option<usize>,
  endpoints: bool,
) {
  let lines = &drawing.lines;
  let scene = drawing.lens.perspective == Perspective::Scene;
  if scene {
    if drawing.lens.spread {
      stroke(
        window,
        rect,
        lines,
        0x9acbff88,
        1.,
        |i| matches!(i, Ink::Link(n) if Some(n) != selected),
      );
      stroke(
        window,
        rect,
        lines,
        0xbadaffff,
        1.5,
        |i| matches!(i, Ink::Link(n) if Some(n) == selected),
      );
    }
    for (world, color) in [(false, 0x9acbff83), (true, 0xb7a4ffb0)] {
      stroke(
        window,
        rect,
        lines,
        color,
        1.,
        |ink| matches!(ink, Ink::Plane(n, spatial) if Some(n) != selected && spatial == world && (world || n > 1)),
      )
    }
  }
  if let Some(slot) = selected {
    stroke(
      window,
      rect,
      lines,
      0x13172290,
      3.,
      |i| matches!(i, Ink::Plane(n, _) if n == slot),
    );
    stroke(
      window,
      rect,
      lines,
      0x92b8ffff,
      1.5,
      |i| matches!(i, Ink::Plane(n, _) if n == slot),
    );
  }
  for (ink, color, weight) in [
    (Ink::Source, 0xe1e6f08f, 1.),
    (Ink::Focus, 0xd6afffe0, 1.3),
    (Ink::Ray, 0xffc372ba, 1.),
    (Ink::Motion, END << 8 | 0xff, 1.8),
    (Ink::Start, START << 8 | 0xff, 1.8),
    (Ink::End, END << 8 | 0xff, 1.8),
    (Ink::Frame, FRAME << 8 | 0xff, 1.7),
    (Ink::Camera, 0xffc978ff, 1.5),
  ] {
    if !endpoints && matches!(ink, Ink::Start | Ink::End) {
      continue;
    }
    if !matches!(ink, Ink::Source | Ink::Focus | Ink::Ray) {
      stroke(window, rect, lines, 0x090e1399, weight + 2., |i| i == ink);
    }
    stroke(window, rect, lines, color, weight, |i| i == ink);
  }
}

impl Review {
  pub(in crate::review::studio) fn perspective_controls(
    &self,
    width: Pixels,
    cx: &Context<Self>,
  ) -> Div {
    let current = self.review_settings();
    let program = self.monitor_view() == View::Program;
    let button = |id: &'static str,
                  icon: Icon,
                  label: &'static str,
                  perspective: Perspective,
                  tip: &'static str| {
      let active = program && current.perspective == perspective;
      let reset = active && perspective == Perspective::Camera && !self.layer_filter().is_empty();
      let tip = if reset {
        "Restore all layers in Camera"
      } else {
        tip
      };
      let button = icon_button(id, icon, active && !reset, tip)
        .aria_label(label)
        .w(px(if width < px(540.) { 25. } else { 28. }))
        .when(width >= px(790.), |b| {
          b.w_auto()
            .px(px(6.))
            .gap(px(4.))
            .text_size(px(11.))
            .child(label)
        });
      #[cfg(feature = "visual-tests")]
      let button = button.child(self.measure_monitor(id));
      button.on_click(cx.listener(move |v, _, w, cx| {
        if reset {
          v.tape.layers.filter = Default::default();
          v.tape.layers.picker = Default::default();
          v.set_monitor_view(View::Program, cx);
        } else {
          let next = Settings {
            perspective,
            ..v.review_settings()
          };
          v.apply_review_settings(next, true, cx);
        }
        v.focus_player(w, cx);
      }))
    };
    div()
      .flex()
      .flex_none()
      .items_center()
      .gap(px(1.))
      .pr(px(3.))
      .border_r_1()
      .border_color(rgb(BORDER))
      .child(button(
        "studio-program",
        Icon::Camera,
        "Camera",
        Perspective::Camera,
        "Camera · Watch the edited sequence",
      ))
      .child(button(
        "studio-canvas",
        Icon::FrameArtwork,
        "Canvas",
        Perspective::Canvas,
        "Canvas · See beyond the camera frame and follow its movement",
      ))
      .child(button(
        "studio-scene",
        Icon::Scene,
        "Scene",
        Perspective::Scene,
        "Scene · Orbit around the camera and its layers",
      ))
      .when(program && (px(540.)..px(790.)).contains(&width), |d| {
        d.child(
          div()
            .pl(px(3.))
            .w(px(51.))
            .text_size(px(11.))
            .text_color(rgb(ACCENT))
            .child(match current.perspective {
              Perspective::Camera => "Camera",
              Perspective::Canvas => "Canvas",
              Perspective::Scene => "Scene",
            }),
        )
      })
  }

  fn observer_controls(&self, width: Pixels, lens: Lens, cx: &Context<Self>) -> Div {
    let settings = self.review_settings();
    let scene = lens.perspective == Perspective::Scene;
    let button = |id: &'static str, icon: Icon, active: bool, tip: &'static str, change: Change| {
      let b = icon_button(id, icon, active, tip).w(px(27.)).h(px(25.));
      #[cfg(feature = "visual-tests")]
      let b = b.child(self.measure_monitor(id));
      b.on_click(cx.listener(move |v, _, w, cx| {
        v.adjust_observer(change, cx);
        v.focus_player(w, cx);
        cx.stop_propagation()
      }))
    };
    let value = if scene && width >= px(600.) {
      format!(
        "{:.0}%   {:+.0}°  {:+.0}°",
        lens.zoom * 100.,
        lens.yaw_deg,
        lens.pitch_deg
      )
    } else {
      format!("{:.0}%", lens.zoom * 100.)
    };
    div()
      .absolute()
      .left(px(10.))
      .top(px(10.))
      .flex()
      .items_center()
      .gap(px(2.))
      .bg(rgba(0x10161bf1))
      .border_1()
      .border_color(rgb(BORDER))
      .rounded(px(5.))
      .p(px(3.))
      .occlude()
      .child(button(
        "observer-reset",
        Icon::Reset,
        false,
        "Reset observer position    ⌘0",
        Change {
          reset: true,
          ..Default::default()
        },
      ))
      .child(
        timecode(value)
          .id("observer-position")
          .tooltip(hint(if scene {
            "Observer zoom, yaw and pitch · Drag to orbit, Shift-drag to pan"
          } else {
            "Observer zoom · Drag to pan, scroll or pinch to zoom"
          }))
          .mx(px(4.))
          .text_size(px(11.))
          .text_color(rgb(TEXT)),
      )
      .child(button(
        "observer-guides",
        Icon::GuideVisibility,
        !settings.hide_guides,
        "Show camera, frame and guides    ⌥G",
        Change {
          guides: Some(settings.hide_guides),
          ..Default::default()
        },
      ))
      .when(scene, |d| {
        d.child(button(
          "observer-spread",
          Icon::Layers,
          lens.spread,
          "Separate screen layers for inspection. World positions stay fixed.",
          Change {
            spread: Some(!lens.spread),
            ..Default::default()
          },
        ))
      })
      .child(button(
        "observer-inset",
        Icon::Inset,
        !settings.hide_inset,
        "Show the synchronized Camera picture",
        Change {
          camera_inset: Some(settings.hide_inset),
          ..Default::default()
        },
      ))
  }

  pub(in crate::review::studio) fn observer_surface(
    &self,
    width: Pixels,
    m: &Monitor,
    cx: &Context<Self>,
  ) -> Div {
    let settings = self.review_settings();
    let Some(lens) = settings.lens() else {
      return div();
    };
    let mut stage = div()
      .absolute()
      .inset_0()
      .overflow_hidden()
      .bg(rgb(0x12181e));
    let endpoints = self.show_viewer_tools()
      && self.tool_pane() == Pane::Timeline
      && m.drawing.as_ref().is_some_and(|d| {
        d.lines
          .iter()
          .any(|l| matches!(l.ink, Ink::Start | Ink::End))
      });
    if let (Some(image), Some(drawing)) = (&m.other_image, &m.drawing) {
      let selected = self
        .sampled_observer()
        .and_then(|d| self.observer_track(d.at_ms));
      let picture = self.studio.navigation.picture.clone();
      let image = image.clone();
      let drawing = drawing.clone();
      stage = stage.child(
        canvas(
          |_, _, _| (),
          move |bounds, (), window, _| {
            let fit = gpui::ObjectFit::Contain.get_bounds(bounds, image.size(0));
            picture.set(Some(fit));
            if !settings.hide_guides {
              paint_grid(window, fit, &drawing)
            }
            let _ = window.paint_image(bounds, fit, Default::default(), image, 0, false);
            if !settings.hide_guides {
              paint_overlay(window, fit, &drawing, selected, endpoints)
            }
          },
        )
        .absolute()
        .inset_0()
        .size_full(),
      );
    } else if let Some(camera) = &m.image {
      // Frames already in flight may have been decoded for Camera. Keep
      // that picture moving while the first external projection arrives.
      stage = stage.child(still_image(camera.clone()));
    } else {
      stage = stage.child(player_message("Preparing layers…"));
    }
    let scene = lens.perspective == Perspective::Scene;
    let show_inset = !settings.hide_inset && m.drawing.is_some() && m.image.is_some();
    let (tips_right, room) =
      inset::guide_room(width, show_inset.then(|| settings.inset_position()));
    let tips = match (scene, f32::from(room)) {
      (true, 395.0..) => {
        "Drag to orbit   ·   ⇧ drag to pan   ·   Scroll to zoom   ·   ⌥ click a layer"
      }
      (true, 282.0..) => "Drag to orbit   ·   ⇧ drag to pan   ·   ⌥ click a layer",
      (true, 185.0..) => "Drag to orbit   ·   ⇧ drag to pan",
      (true, _) => "Drag to orbit",
      (false, 282.0..) => "Drag to pan   ·   Scroll to zoom   ·   ⌥ click a plane",
      (false, 185.0..) => "Drag to pan   ·   Scroll to zoom",
      (false, _) => "Drag to pan",
    };
    stage = stage
      .child(self.observer_input(cx))
      .child(self.observer_controls(width, lens, cx))
      .when(
        !settings.hide_guides && room >= px(122.) && (width > px(515.) || endpoints),
        |d| {
          d.child(
            div()
              .absolute()
              .bottom(px(9.))
              .when_else(tips_right, |d| d.right(px(11.)), |d| d.left(px(11.)))
              .rounded(px(3.))
              .bg(rgba(0x10161bca))
              .px(px(6.))
              .py(px(3.))
              .text_size(px(11.))
              .text_color(rgb(0xbac6d4))
              .when_else(
                endpoints,
                |d| {
                  let (first, last) = if room < px(185.) {
                    ("Start", "End")
                  } else {
                    ("Shot start", "Shot end")
                  };
                  d.flex().items_center().gap(px(10.)).children(
                    [(first, START), ("Now", FRAME), (last, END)]
                      .map(|(name, color)| div().text_color(rgb(color)).child(name)),
                  )
                },
                |d| d.child(tips),
              ),
          )
        },
      );
    let seeking = m
      .drawing
      .as_ref()
      .is_some_and(|d| d.at_ms != self.scene_time());
    // A few already-queued frames can still use the previous perspective.
    // Keep their images and guides together until the requested view arrives.
    let switching = m
      .drawing
      .as_ref()
      .is_some_and(|d| d.lens.perspective != lens.perspective || d.lens.spread != lens.spread);
    if seeking
      || switching
      || (m.drawing.is_none() && m.image.is_some())
      || (m.pending && m.show_wait)
    {
      let status = if seeking && width >= px(425.) {
        format!("Seeking {}", playhead::format(self.tape_position()))
      } else if width >= px(425.) {
        "Preparing layers…".to_owned()
      } else {
        "Waiting…".to_owned()
      };
      stage = stage.child(
        div()
          .absolute()
          .top(px(11.))
          .right(px(11.))
          .rounded(px(4.))
          .bg(rgba(0x12171feb))
          .text_color(rgb(if seeking { GOLD } else { TEXT }))
          .text_size(px(11.))
          .px_2()
          .py_1()
          .child(status),
      );
    } else if scene
      && !settings.hide_guides
      && let Some(drawing) = self.sampled_observer()
    {
      stage = stage.children(self.observer_layers(drawing, width, cx));
    }
    if show_inset && let Some(image) = &m.image {
      stage = stage.child(self.camera_inset(image.clone(), settings, cx));
    }
    stage
  }
}
