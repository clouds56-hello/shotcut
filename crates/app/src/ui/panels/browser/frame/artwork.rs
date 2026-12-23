//! Identify small inputs in the list. Show their original framing on
//! hover, using the same cached sample. Neither step moves a camera.
use super::*;
use crate::preview::Tile;
use review_core::Size;
use review_render::AlphaBounds;

// Give the magnifier its own column so even a mark in a corner stays visible.
const MARK: f32 = 12.;
const INSET: f32 = 1.;

#[derive(Clone, Copy, Debug)]
struct Detail {
  left: f32,
  top: f32,
  width: f32,
  height: f32,
  scale: f32,
  factor: f32,
}

impl Detail {
  fn fit(source: Size, bounds: Option<AlphaBounds>, width: f32, height: f32) -> Option<Self> {
    let Some(AlphaBounds::Rect {
      left,
      top,
      right,
      bottom,
    }) = bounds
    else {
      return None;
    };
    let (w, h) = (source.width as f32, source.height as f32);
    let fit = (width / w).min(height / h);
    let width = width - MARK - INSET * 2.;
    let height = height - INSET * 2.;
    // Retain a margin and all nonzero alpha. Black parts of opaque art
    // belong to the picture. Avoid magnifying tiny traces without limit.
    let scale = ((width - 3.) / (right - left) as f32)
      .min((height - 3.) / (bottom - top) as f32)
      .min(fit * 6.)
      .min(1.25);
    if scale < fit * 1.5 {
      return None;
    }
    let crop = |canvas: f32, room: f32, start: u32, end: u32| {
      let length = (room / scale).min(canvas);
      let origin = ((start + end) as f32 * 0.5 - 0.5 * length).clamp(0., canvas - length);
      (origin / canvas, length / canvas)
    };
    let (left, x) = crop(w, width, left, right);
    let (top, y) = crop(h, height, top, bottom);
    Some(Self {
      left,
      top,
      width: x,
      height: y,
      scale,
      factor: scale / fit,
    })
  }

  fn within(self, picture: Bounds<Pixels>) -> Bounds<Pixels> {
    let w = picture.size.width;
    let h = picture.size.height;
    Bounds::new(
      picture.origin + point(w * self.left, h * self.top),
      size(w * self.width, h * self.height),
    )
  }
}

fn picture(sample: Still, detail: Option<Detail>, overview: bool) -> impl IntoElement {
  canvas(
    |_, _, _| (),
    move |area, _, window, _| {
      let Some(layout) = crate::magnify::Zoom::default().frame(
        area,
        sample.size,
        window.scale_factor(),
        crate::magnify::Align::Inside,
      ) else {
        return;
      };
      let frame = layout.picture;
      match detail {
        Some(d) if !overview => {
          let painted = size(
            px(sample.size.width as f32 * d.scale),
            px(sample.size.height as f32 * d.scale),
          );
          let center = point(
            painted.width * (d.left + d.width * 0.5),
            painted.height * (d.top + d.height * 0.5),
          );
          let magnified = Bounds::new(area.center() - center, painted);
          window.paint_surface(magnified, sample.surface.buffer());
        }
        _ => {
          window.paint_surface(frame, sample.surface.buffer());
          if let Some(d) = detail {
            window.paint_quad(gpui::outline(
              d.within(frame).dilate(px(1.)),
              rgb(MINT),
              gpui::BorderStyle::Solid,
            ));
          }
        }
      }
    },
  )
  .size_full()
}

struct FullInput {
  sample: Still,
  region: Option<Detail>,
  empty: bool,
  name: SharedString,
  at: Option<Time>,
}

impl Render for FullInput {
  fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
    let title = row()
      .w_full()
      .gap(px(5.))
      .child(strong(self.name.clone(), TEXT, 12.))
      .child(space())
      .when_some(self.at, |r, t| {
        r.child(mono(elapsed(t), SOFT, 11.).flex_none())
      });
    let mut tip = column()
      .w(px(246.))
      .p(px(8.))
      .gap(px(6.))
      .bg(rgb(PANEL))
      .border_1()
      .border_color(rgb(EDGE))
      .rounded(px(6.))
      .child(title)
      .child(
        div()
          .w_full()
          .h(px(140.))
          .p(px(2.))
          .overflow_hidden()
          .bg(rgb(DARK))
          .child(picture(self.sample.clone(), self.region, true)),
      );
    if let Some(detail) = self.region {
      tip = tip.child(
        row()
          .gap(px(5.))
          .child(Icon::ZoomIn.draw(MINT, 13.))
          .child(txt(
            format!("Shown at {:.1}× in the list", detail.factor),
            MINT,
            11.,
          )),
      );
    } else if self.empty {
      tip = tip.child(txt("No visible pixels in this sample", SOFT, 11.));
    }
    tip
  }
}

impl Review {
  pub(super) fn frame_artwork(
    &self,
    input: &FrameInput,
    path: &str,
    name: &str,
    width: f32,
  ) -> Div {
    let height = width * 0.6;
    let moving = self.moving_thumbnails();
    if moving && let Some(at) = input.at {
      return self.sample_thumbnail(&input.id, at, width, height);
    }
    let tile = Tile::live(input.id.clone(), input.at);
    let base = row()
      .relative()
      .w(px(width))
      .h(px(height))
      .flex_none()
      .bg(rgb(DARK))
      .rounded(px(3.))
      .justify_center()
      .overflow_hidden();
    let content = match self.preview.tile(&tile) {
      Some(Ok(tile)) => {
        let still = &tile.image;
        let empty = tile.artwork == Some(AlphaBounds::Empty);
        let region = Detail::fit(still.size, tile.artwork, width, height);
        let mut content = if region.is_some() {
          base
            .child(
              row()
                .w(px(MARK))
                .h_full()
                .flex_none()
                .justify_center()
                .child(Icon::ZoomIn.draw(MINT, 11.)),
            )
            .child(
              div().min_w_0().flex_1().h_full().p(px(INSET)).child(
                div()
                  .size_full()
                  .overflow_hidden()
                  .child(picture(still.clone(), region, false)),
              ),
            )
        } else {
          base.child(monitor::still(still.clone()))
        };
        if !moving {
          let name = SharedString::from(name.to_owned());
          let at = input.at;
          let sample = still.clone();
          // Invalidate the hover, not the press target, on every new sample.
          let key = SharedString::from(format!("art{path}/{at:?}/{}", self.model.status.token));
          content = content.child(div().absolute().inset_0().id(key).tooltip(move |_, cx| {
            cx.new(|_| FullInput {
              sample: sample.clone(),
              region,
              empty,
              name: name.clone(),
              at,
            })
            .into()
          }));
        }
        content
      }
      Some(Err(_)) => base.child(Icon::Hidden.draw(AMBER, 13.)),
      None => base.child(div().size_full()),
    };
    self
      .inspector_thumbnails
      .observe_sample(tile, content, !moving)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use review_render::AlphaBounds::{Empty, Rect};

  #[test]
  fn only_magnify_compact_visible_artwork() {
    let source = Size {
      width: 224,
      height: 100,
    };
    let fit = |b| Detail::fit(source, b, 50., 30.);
    assert!(fit(None).is_none());
    assert!(fit(Some(Empty)).is_none());
    assert!(
      fit(Some(Rect {
        left: 0,
        top: 0,
        right: 224,
        bottom: 100
      }))
      .is_none()
    );
    assert!(
      fit(Some(Rect {
        left: 2,
        top: 50,
        right: 216,
        bottom: 56
      }))
      .is_none()
    );
    for (x, y) in [(0, 0), (130, 45), (216, 96)] {
      let detail = fit(Some(Rect {
        left: x,
        top: y,
        right: x + 8,
        bottom: y + 4,
      }))
      .unwrap();
      assert!((1.5..=6.01).contains(&detail.factor));
      assert!(detail.left >= 0. && detail.left * 224. <= x as f32 + 0.001);
      assert!(detail.top >= 0. && detail.top * 100. <= y as f32 + 0.001);
      assert!((detail.left + detail.width) * 224. + 0.001 >= (x + 8) as f32);
      assert!((detail.top + detail.height) * 100. + 0.001 >= (y + 4) as f32);
      assert!(detail.left + detail.width <= 1.0001 && detail.top + detail.height <= 1.0001);
    }
  }
}
