//! Image inspection after rendering. Zoom is defined in physical display
//! pixels per delivered monitor pixel. A and B normally share a
//! normalized center. When explicitly following a marked detail each
//! displayed image supplies its own center at one common scale.
use anyhow::{Result, ensure};
use gpui::{Bounds, Pixels, Point, point, px, size};
use review_core::Size;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scale {
  #[default]
  Fit,
  Actual,
  Double,
  Quad,
}

impl Scale {
  pub const ALL: [Self; 4] = [Self::Fit, Self::Actual, Self::Double, Self::Quad];
  pub fn label(self) -> &'static str {
    match self {
      Self::Fit => "Fit",
      Self::Actual => "1:1",
      Self::Double => "2×",
      Self::Quad => "4×",
    }
  }
  pub fn description(self) -> &'static str {
    match self {
      Self::Fit => "Fit whole picture    Z",
      Self::Actual => "One display pixel per preview pixel    Z",
      Self::Double => "Two display pixels per preview pixel",
      Self::Quad => "Four display pixels per preview pixel",
    }
  }
  pub fn toggle(self) -> Self {
    if self == Self::Fit {
      Self::Actual
    } else {
      Self::Fit
    }
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Zoom {
  pub scale: Scale,
  pub center: [f32; 2],
}

impl Default for Zoom {
  fn default() -> Self {
    Self {
      scale: Scale::Fit,
      center: [0.5; 2],
    }
  }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Align {
  Inside,
  Cover,
  Point,
}

/// Only the coordinates of the two displayed pictures can supply
/// centers. Missing points use Fit in their own pane.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Follow {
  pub scale: Scale,
  pub a: Option<[f64; 2]>,
  pub b: Option<[f64; 2]>,
}

impl Follow {
  pub fn display(self, reference: bool) -> (Zoom, Align) {
    match if reference { self.a } else { self.b } {
      Some(p) => (
        Zoom {
          scale: self.scale,
          center: p.map(|n| n as f32),
        },
        Align::Point,
      ),
      None => (Zoom::default(), Align::Inside),
    }
  }
}

impl Zoom {
  pub fn select(&mut self, scale: Scale, center: Option<[f32; 2]>) -> Result<()> {
    let center = center.unwrap_or(self.center);
    ensure!(
      center.iter().all(|v| (0.0..=1.).contains(v)),
      "expected a normalized monitor center"
    );
    *self = if scale == Scale::Fit {
      Self::default()
    } else {
      Self { scale, center }
    };
    Ok(())
  }

  /// Round once in backing pixels. Prevent drift of thin lines at 1:1.
  pub fn frame(
    self,
    viewport: Bounds<Pixels>,
    source: Size,
    density: f32,
    align: Align,
  ) -> Option<Frame> {
    let w = f32::from(viewport.size.width);
    let h = f32::from(viewport.size.height);
    if w <= 0. || h <= 0. || density <= 0. || source.width == 0 || source.height == 0 {
      return None;
    }
    let x = w / source.width as f32;
    let y = h / source.height as f32;
    let ratio = match self.scale {
      Scale::Fit if align == Align::Cover && x.max(y) < 1.45 * x.min(y) => x.max(y),
      Scale::Fit => x.min(y),
      Scale::Actual => 1. / density,
      Scale::Double => 2. / density,
      Scale::Quad => 4. / density,
    };
    let iw = source.width as f32 * ratio;
    let ih = source.height as f32 * ratio;
    let axis = |offset: Pixels, space: f32, image: f32, focus: f32| {
      let centered = space * 0.5 - image * focus;
      let delta = if align == Align::Point {
        // Keep correspondence at the edges, even if that exposes some
        // surrounding matte. Never stretch a small or letterboxed picture.
        centered
      } else if self.scale != Scale::Fit && image > space {
        centered.clamp(space - image, 0.)
      } else {
        (space - image) * 0.5
      };
      let origin = f32::from(offset) + delta;
      px(if self.scale == Scale::Fit {
        origin
      } else {
        (origin * density).round() / density
      })
    };
    let left = axis(viewport.origin.x, w, iw, self.center[0]);
    let top = axis(viewport.origin.y, h, ih, self.center[1]);
    let picture = Bounds::new(point(left, top), size(px(iw), px(ih)));
    Some(Frame { viewport, picture })
  }
}

#[derive(Clone, Copy, Debug)]
pub struct Frame {
  viewport: Bounds<Pixels>,
  pub picture: Bounds<Pixels>,
}

impl Frame {
  pub fn subject(self, at: Point<Pixels>) -> Option<[f32; 2]> {
    if !self.picture.contains(&at) || !self.viewport.contains(&at) {
      return None;
    }
    let local = at - self.picture.origin;
    Some([
      (f32::from(local.x) / f32::from(self.picture.size.width)).clamp(0., 1.),
      (f32::from(local.y) / f32::from(self.picture.size.height)).clamp(0., 1.),
    ])
  }
}

#[derive(Clone, Copy)]
pub struct Pan {
  frame: Frame,
  down: Point<Pixels>,
  zoom: Zoom,
}

impl Pan {
  pub fn begin(frame: Frame, down: Point<Pixels>, zoom: Zoom) -> Option<Self> {
    frame.subject(down)?;
    (zoom.scale != Scale::Fit).then_some(Self { frame, down, zoom })
  }
  pub fn dragged(self, at: Point<Pixels>) -> bool {
    let delta = at - self.down;
    f32::from(delta.x).hypot(f32::from(delta.y)) >= 3.
  }

  pub fn moved(self, at: Point<Pixels>) -> Zoom {
    let delta = at - self.down;
    let Frame { viewport, picture } = self.frame;
    let start = picture.origin - viewport.origin;
    let axis = |offset: Pixels, space: Pixels, image: Pixels, change: Pixels, prior: f32| {
      if image <= space || change == px(0.) {
        return prior;
      }
      let left = f32::from(offset + change).clamp(f32::from(space - image), 0.);
      (f32::from(space) * 0.5 - left) / f32::from(image)
    };
    let center = [
      axis(
        start.x,
        viewport.size.width,
        picture.size.width,
        delta.x,
        self.zoom.center[0],
      ),
      axis(
        start.y,
        viewport.size.height,
        picture.size.height,
        delta.y,
        self.zoom.center[1],
      ),
    ];
    Zoom {
      center,
      ..self.zoom
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  fn viewport() -> Bounds<Pixels> {
    Bounds::new(point(px(5.5), px(8.)), size(px(520.), px(330.)))
  }
  const INPUT: Size = Size {
    width: 1920,
    height: 1080,
  };
  #[test]
  fn scale_is_per_display_pixel_including_a_high_density_screen() {
    let bounds = viewport();
    for density in [1., 1.5, 2.] {
      let mut zoom = Zoom::default();
      for (scale, multiplier) in [(Scale::Actual, 1.), (Scale::Double, 2.), (Scale::Quad, 4.)] {
        zoom.select(scale, Some([0.36, 0.7])).unwrap();
        let frame = zoom.frame(bounds, INPUT, density, Align::Inside).unwrap();
        assert_eq!(
          f32::from(frame.picture.size.width) * density,
          1920. * multiplier
        );
        assert_eq!(
          f32::from(frame.picture.size.height) * density,
          1080. * multiplier
        );
        for value in [frame.picture.origin.x, frame.picture.origin.y] {
          let px = f32::from(value) * density;
          assert!((px - px.round()).abs() < 0.001);
        }
      }
    }
    let fit = Zoom::default()
      .frame(bounds, INPUT, 2., Align::Inside)
      .unwrap();
    assert_eq!(fit.picture.size.width, bounds.size.width);
    assert!(fit.subject(bounds.origin).is_none());
    let axis = fit.subject(fit.picture.center()).unwrap();
    assert!((axis[0] - 0.5).abs() < 0.001 && (axis[1] - 0.5).abs() < 0.001);
  }
  #[test]
  fn keep_each_point_centered_even_at_an_edge_or_across_a_letterbox() {
    let vp = viewport();
    let small = Size {
      width: 180,
      height: 80,
    };
    for density in [1., 1.5, 2.] {
      for scale in [Scale::Actual, Scale::Double, Scale::Quad] {
        let follow = Follow {
          scale,
          a: Some([0.013, 0.942]),
          b: Some([0.96, 0.008]),
        };
        for (reference, input, p) in [
          (true, INPUT, follow.a.unwrap()),
          (false, small, follow.b.unwrap()),
        ] {
          let (zoom, align) = follow.display(reference);
          let layout = zoom.frame(vp, input, density, align).unwrap();
          let hit = layout.subject(vp.center()).unwrap();
          let drawn = layout.picture.size;
          for (i, pixels) in [drawn.width, drawn.height].into_iter().enumerate() {
            let error = (hit[i] - p[i] as f32).abs() * f32::from(pixels) * density;
            assert!(error < 0.501, "misaligned by {error} backing pixels");
          }
          let start = Pan::begin(layout, vp.center(), zoom).unwrap();
          assert!(!start.dragged(vp.center()));
          assert!(start.dragged(vp.center() + point(px(4.), px(0.))));
        }
        let absent = Follow { a: None, ..follow };
        assert_eq!(absent.display(true).0, Zoom::default());
        assert_eq!(absent.display(false).0, follow.display(false).0);
      }
    }
  }

  #[test]
  fn pan_reaches_both_edges_and_leaves_letterboxed_axes_centered() {
    let vp = viewport();
    let subject = Size {
      width: 1920,
      height: 180,
    };
    let mut z = Zoom::default();
    z.select(Scale::Actual, Some([0., 0.5])).unwrap();
    let left = z.frame(vp, subject, 2., Align::Inside).unwrap();
    assert_eq!(left.picture.left(), vp.left());
    let drag = Pan::begin(left, vp.center(), z).unwrap();
    let right = drag.moved(point(px(-3000.), px(2400.)));
    let frame = right.frame(vp, subject, 2., Align::Inside).unwrap();
    assert_eq!(frame.picture.right(), vp.right());
    assert_eq!(frame.picture.center().y, vp.center().y);
    let back = Pan::begin(frame, vp.center(), right)
      .unwrap()
      .moved(point(px(4000.), px(0.)));
    assert_eq!(
      back.frame(vp, subject, 2., Align::Inside).unwrap().picture,
      left.picture
    );
    assert!(z.select(Scale::Double, Some([0.5, f32::NAN])).is_err());
    z.select(Scale::Fit, None).unwrap();
    assert_eq!(z, Zoom::default());
  }
}
