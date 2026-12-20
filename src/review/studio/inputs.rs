//! Shots shows a representative input from a span. Layers follows the
//! playhead. Both sample before the placement transform, through the same
//! bounded cache. Only prepainted rows can schedule an input decode.
use super::*;
use crate::thumbnails::{LayerSample, Missing};
use gpui::{AvailableSpace, WeakEntity};
use std::{rc::Rc, sync::Arc};

pub(in crate::review) enum PictureSource {
  Primary(usize),
  Placement(usize, String),
}

enum Sample {
  Full(Arc<gpui::RenderImage>),
  Detail(Arc<gpui::RenderImage>, Bounds<f32>),
  Clear,
}

impl Review {
  fn input_picture(
    &self,
    at: u64,
    input: &PictureSource,
    window: &Window,
    cx: &App,
  ) -> Result<Sample, Missing> {
    let decode = self.transport_rate() == 0.
      && !self.tape.dragging()
      && self.scrub.is_none()
      && !self.viewer.dragging();
    let (number, id) = match input {
      PictureSource::Placement(number, id) => (*number, id),
      PictureSource::Primary(row) => {
        return self
          .primary_input_picture(*row, at, window, cx)
          .ok_or(Missing::Waiting)?
          .map(Sample::Full)
          .map_err(|_| Missing::Unavailable);
      }
    };
    let placement = self
      .tape
      .recipe
      .scene
      .as_ref()
      .and_then(|s| s.tracks.get(number.checked_sub(2)?))
      .and_then(|t| t.at(at))
      .filter(|p| &p.id == id)
      .ok_or(Missing::Unavailable)?;
    let key = self.layer_poster_key(placement);
    let (mut pictures, request) =
      self
        .thumbnails
        .layer_strip(&key, &[at], LayerSample::Exact, 256., decode);
    if let Some(batch) = request {
      self.thumbnails.schedule_layers(
        std::iter::once((batch, placement)),
        |p| self.layer_input(p),
        window,
        cx,
      );
    }
    let image = pictures.pop().ok_or(Missing::Unavailable)??;
    Ok(match self.thumbnails.layer_content(&key, at) {
      Some(area) => Sample::Detail(image, area),
      None => Sample::Clear,
    })
  }
}

// Fit the nontransparent region into the small tile, keeping all of the
// artwork and a little breathing room. The hover view uses the full frame.
fn focus(bounds: Bounds<Pixels>, size: [f32; 2], area: Bounds<f32>) -> Bounds<Pixels> {
  let [w, h] = size;
  let bw = f32::from(bounds.size.width);
  let bh = f32::from(bounds.size.height);
  let whole = (bw / w).min(bh / h);
  let detail = (bw / area.size.width).min(bh / area.size.height) * 0.9;
  let scale = detail.clamp(whole, whole * 6.);
  let axis = |start: f32, span: f32, picture: f32, side: f32| {
    let free = side - picture * scale;
    if free >= 0. {
      px(free * 0.5)
    } else {
      px((side * 0.5 - (start + span * 0.5) * scale).clamp(free, 0.))
    }
  };
  Bounds::new(
    gpui::point(
      bounds.left() + axis(area.origin.x, area.size.width, w, bw),
      bounds.top() + axis(area.origin.y, area.size.height, h, bh),
    ),
    gpui::size(px(w * scale), px(h * scale)),
  )
}

fn detail(image: Arc<gpui::RenderImage>, area: Bounds<f32>) -> impl IntoElement {
  canvas(
    |_, _, _| {},
    move |bounds, (), window, _| {
      let size = image.size(0);
      let fit = focus(bounds, [size.width.0 as f32, size.height.0 as f32], area);
      let _ = window.paint_image(bounds, fit, Default::default(), image, 0, false);
    },
  )
  .size_full()
}

#[derive(Clone)]
pub(in crate::review) struct InputPicture(Rc<TimedInput>);

struct TimedInput {
  editor: WeakEntity<Review>,
  at: u64,
  source: PictureSource,
  current: Box<dyn Fn(&Review) -> bool>,
}

impl InputPicture {
  pub(in crate::review) fn new(
    at: u64,
    source: PictureSource,
    cx: &Context<Review>,
    current: impl Fn(&Review) -> bool + 'static,
  ) -> Self {
    Self(Rc::new(TimedInput {
      editor: cx.weak_entity(),
      at,
      source,
      current: Box::new(current),
    }))
  }

  fn frame(&self, w: &Window, cx: &App, small: bool) -> Option<Div> {
    let request = &self.0;
    let editor = request.editor.upgrade()?;
    let v = editor.read(cx);
    if !(request.current)(v) {
      return None;
    }
    let frame = div()
      .size_full()
      .bg(rgb(BASE))
      .flex()
      .items_center()
      .justify_center();
    Some(match v.input_picture(request.at, &request.source, w, cx) {
      Ok(Sample::Detail(image, area)) if small => frame.child(detail(image, area)),
      Ok(Sample::Full(image) | Sample::Detail(image, _)) => frame.child(fitted_frame(image)),
      Ok(Sample::Clear) => frame
        .child(Icon::Checkerboard.glyph(MUTED))
        .when(!small, |d| {
          d.gap_2().child("Fully transparent at this time")
        }),
      Err(Missing::Unavailable) => frame
        .child(Icon::ImageOff.glyph(GOLD))
        .when(!small, |d| d.gap_2().child("Input picture unavailable")),
      Err(Missing::Waiting) => frame.child(Icon::Pending.glyph(MUTED)),
    })
  }

  pub(in crate::review) fn tile(self, width: f32, height: f32) -> Div {
    div()
      .relative()
      .flex_none()
      .w(px(width))
      .h(px(height))
      .overflow_hidden()
      .child(
        canvas(
          move |bounds, w, cx| {
            let visible = bounds.intersect(&w.content_mask().bounds);
            if visible.size.width <= px(0.) || visible.size.height <= px(0.) {
              return None;
            }
            let mut image = self.frame(w, cx, true)?.into_any_element();
            image.prepaint_as_root(
              bounds.origin,
              bounds.size.map(AvailableSpace::Definite),
              w,
              cx,
            );
            Some(image)
          },
          |_, image, w, cx| {
            if let Some(mut image) = image {
              image.paint(w, cx);
            }
          },
        )
        .size_full(),
      )
  }
  pub(in crate::review) fn numbered_tile(self, number: String, color: u32) -> Div {
    self.tile(60., 34.).child(
      div()
        .absolute()
        .top_0()
        .left_0()
        .px(px(2.))
        .bg(gpui::rgba(0x101318dc))
        .text_size(px(10.))
        .text_color(rgb(color))
        .child(number),
    )
  }

  pub(in crate::review) fn hint(
    &self,
    text: String,
  ) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + use<> {
    let tip = Tip(self.clone(), text.into());
    move |_, cx| cx.new(|_| tip.clone()).into()
  }
}

#[derive(Clone)]
struct Tip(InputPicture, SharedString);

impl Render for Tip {
  fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let Some(frame) = self.0.frame(w, cx, false) else {
      return div();
    };
    div()
      .w(px(280.))
      .p_2()
      .bg(rgb(RAISED))
      .border_1()
      .border_color(rgb(BORDER))
      .rounded(px(4.))
      .text_xs()
      .text_color(rgb(TEXT))
      .child(div().w_full().h(px(148.)).mb_1().child(frame))
      .child(self.1.clone())
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::{point, size};

  #[test]
  fn small_input_fits_every_mark_including_edge_pixels_and_distant_strokes() {
    let tile = Bounds::new(point(px(5.), px(12.)), size(px(60.), px(34.)));
    for (w, h) in [(256., 144.), (384., 20.), (96., 192.)] {
      for (x, y, width, height) in [
        (0., 0., w, h),
        (0., h - 1., 1., 1.),
        (w - 1., 0., 1., 1.),
        (0.3 * w, 0.5 * h, 0.4 * w, 2.),
        (0., 0., w, 1.),
      ] {
        let fit = focus(tile, [w, h], Bounds::new(point(x, y), size(width, height)));
        let scale = f32::from(fit.size.width) / w;
        let base = (60. / w).min(34. / h);
        assert!(scale >= base - 0.001 && scale <= base * 6. + 0.001);
        assert!((f32::from(fit.size.height) / h - scale).abs() < 0.001);
        let left = f32::from(fit.left() - tile.left()) + scale * x;
        let top = f32::from(fit.top() - tile.top()) + scale * y;
        assert!(left >= -0.001 && left + width * scale <= 60.001);
        assert!(top >= -0.001 && top + height * scale <= 34.001);
      }
    }
  }
}
