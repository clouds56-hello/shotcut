use super::Settings;
use gpui::{Bounds, Pixels, Point, point, px, size};

/// Picture coordinates include the full image, even outside the visible stage.
#[derive(Clone, Copy, Debug)]
pub(super) struct Frame {
  pub stage: Bounds<Pixels>,
  pub picture: Bounds<Pixels>,
}

impl Frame {
  pub fn new(stage: Bounds<Pixels>, aspect: f32, settings: Settings) -> Self {
    let aspect = if aspect.is_finite() && aspect > 0. {
      aspect
    } else {
      1.
    };
    let width = stage.size.width.min(stage.size.height * aspect) * settings.zoom;
    let picture = Bounds {
      origin: stage.origin,
      size: size(width, width / aspect),
    };
    Self { stage, picture }.centered(settings.center)
  }

  fn centered(mut self, [x, y]: [f32; 2]) -> Self {
    let center = self.stage.center();
    let size = self.picture.size;
    let offset = |span: Pixels, extent: Pixels, target: f32| {
      let margin = (span / extent.max(px(0.001))).min(1.) / 2.;
      extent * target.clamp(margin, 1. - margin)
    };
    self.picture.origin = center
      - point(
        offset(self.stage.size.width, size.width, x),
        offset(self.stage.size.height, size.height, y),
      );
    self
  }

  pub(super) fn normalized(self, position: Point<Pixels>) -> [f32; 2] {
    let delta = position - self.picture.origin;
    let fraction = |d: Pixels, extent: Pixels| (d / extent.max(px(0.001))).clamp(0., 1.);
    [
      fraction(delta.x, self.picture.size.width),
      fraction(delta.y, self.picture.size.height),
    ]
  }

  // Reveal a selected note cropped out by viewer zoom. The temporary pan
  // disappears with the marker and never overwrites a working bookmark.
  pub fn show_point(self, [x, y]: [f32; 2]) -> Self {
    let location =
      self.picture.origin + point(self.picture.size.width * x, self.picture.size.height * y);
    let inset = px(15.);
    if location.x < self.stage.left() + inset
      || location.x > self.stage.right() - inset
      || location.y < self.stage.top() + inset
      || location.y > self.stage.bottom() - inset
    {
      self.centered([x, y])
    } else {
      self
    }
  }

  pub fn region(self) -> [f32; 4] {
    self.normalized_rect(self.stage)
  }

  pub fn normalized_rect(self, bounds: Bounds<Pixels>) -> [f32; 4] {
    let [left, top] = self.normalized(bounds.origin);
    let [right, bottom] = self.normalized(bounds.bottom_right());
    [left, top, right, bottom]
  }

  // More than one wheel or pinch event can arrive before the next prepaint.
  pub fn projected(self, settings: Settings) -> Self {
    let size = self.picture.size;
    Self::new(
      self.stage,
      size.width / size.height.max(px(0.001)),
      settings,
    )
  }

  fn center(self) -> [f32; 2] {
    self.normalized(self.stage.center())
  }

  pub fn pan(self, delta: Point<Pixels>) -> [f32; 2] {
    let target = self.normalized(self.stage.center() - delta);
    self.centered(target).center()
  }

  pub fn magnify(self, anchor: Point<Pixels>, factor: f32) -> [f32; 2] {
    let [x, y] = self.normalized(anchor);
    let size = self.picture.size;
    // The anchor stays over the same pixel, including when a margin disappears.
    let anchor = self.picture.origin + point(size.width * x, size.height * y);
    let new_size = size.map(|extent| extent * factor);
    let origin = anchor - point(new_size.width * x, new_size.height * y);
    let next = Self {
      picture: Bounds {
        origin,
        size: new_size,
      },
      ..self
    };
    next.centered(next.center()).center()
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn stage() -> Bounds<Pixels> {
    Bounds {
      origin: point(px(105.), px(66.)),
      size: size(px(640.), px(480.)),
    }
  }

  fn close(a: &[f32], b: &[f32]) {
    for (x, y) in a.iter().zip(b) {
      assert!((x - y).abs() < 1e-5, "{a:?} vs {b:?}");
    }
  }

  #[test]
  fn fit_excludes_bars_and_small_zoom_keeps_short_axis_centered() {
    for ratio in [16. / 9., 9. / 16.] {
      let fit = Frame::new(stage(), ratio, Settings::default());
      close(&fit.region(), &[0., 0., 1., 1.]);
      close(&fit.pan(point(px(-500.), px(800.))), &[0.5, 0.5]);
    }
    let landscape = Frame::new(
      stage(),
      16. / 9.,
      Settings {
        zoom: 1.25,
        center: [0., 1.],
        ..Settings::default()
      },
    );
    close(&landscape.region(), &[0., 0., 0.8, 1.]);
    let portrait = Frame::new(
      stage(),
      9. / 16.,
      Settings {
        zoom: 2.,
        center: [1., 0.],
        ..Settings::default()
      },
    );
    close(&portrait.region(), &[0., 0., 1., 0.5]);
  }

  #[test]
  fn note_reveal_preserves_zoom_and_leaves_visible_points_alone() {
    let zoomed = Frame::new(
      stage(),
      16. / 9.,
      Settings {
        zoom: 4.,
        center: [0., 1.],
        ..Settings::default()
      },
    );
    let before = zoomed.region();
    let visible = zoomed.show_point([0.12, 0.85]);
    close(&before, &visible.region());
    let revealed = zoomed.show_point([0.8, 0.2]);
    assert_eq!(revealed.picture.size, zoomed.picture.size);
    let [l, t, r, b] = revealed.region();
    assert!(l < 0.8 && r > 0.8 && t < 0.2 && b > 0.2);
    close(&before, &zoomed.region());
  }

  #[test]
  fn pointer_is_stable_when_zooming_in_and_back_out() {
    let fit = Frame::new(stage(), 16. / 9., Settings::default());
    let pointer = point(px(308.), px(236.));
    let center = fit.magnify(pointer, 2.5);
    let zoomed = Frame::new(
      stage(),
      16. / 9.,
      Settings {
        zoom: 2.5,
        center,
        ..Settings::default()
      },
    );
    close(&zoomed.normalized(pointer), &fit.normalized(pointer));
    close(&zoomed.magnify(pointer, 0.4), &[0.5, 0.5]);
    let batched = fit.projected(Settings {
      zoom: 2.5,
      center,
      ..Settings::default()
    });
    close(&batched.magnify(pointer, 2.), &fit.magnify(pointer, 5.));
  }

  #[test]
  fn dragging_past_an_edge_never_exposes_blank_space() {
    let zoomed = Frame::new(
      stage(),
      4. / 3.,
      Settings {
        zoom: 4.,
        ..Settings::default()
      },
    );
    close(&zoomed.pan(point(px(256.), px(-240.))), &[0.4, 0.625]);
    close(&zoomed.pan(point(px(-5000.), px(9000.))), &[0.875, 0.125]);
  }
}
