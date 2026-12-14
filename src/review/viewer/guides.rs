use super::*;
use gpui::{fill, outline, point, rgba};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub(in crate::review) enum Aspect {
  #[default]
  #[serde(rename = "original")]
  Original,
  #[serde(rename = "9:16")]
  Vertical,
  #[serde(rename = "4:5")]
  Portrait,
  #[serde(rename = "1:1")]
  Square,
}

impl Aspect {
  pub const OPTIONS: [Self; 3] = [Self::Vertical, Self::Portrait, Self::Square];

  pub fn label(self) -> &'static str {
    match self {
      Self::Original => "original",
      Self::Vertical => "9:16",
      Self::Portrait => "4:5",
      Self::Square => "1:1",
    }
  }

  fn area(self, picture: Bounds<Pixels>) -> Bounds<Pixels> {
    let aspect = match self {
      Self::Original => return picture,
      Self::Vertical => 9. / 16.,
      Self::Portrait => 4. / 5.,
      Self::Square => 1.,
    };
    let size = picture.size;
    let dx = ((size.width - size.height * aspect) * 0.5).max(px(0.));
    let dy = ((size.height - size.width / aspect) * 0.5).max(px(0.));
    inset(picture, point(dx, dy))
  }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub(in crate::review) struct Guides {
  pub enabled: bool,
  pub aspect: Aspect,
  pub thirds: bool,
  pub center: bool,
  pub action_safe: bool,
  pub title_safe: bool,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::review) struct GuideChange {
  pub enabled: Option<bool>,
  pub aspect: Option<Aspect>,
  pub thirds: Option<bool>,
  pub center: Option<bool>,
  pub action_safe: Option<bool>,
  pub title_safe: Option<bool>,
}

impl Guides {
  pub fn updated(self, change: GuideChange) -> Self {
    let mut next = Self {
      enabled: self.enabled,
      aspect: change.aspect.unwrap_or(self.aspect),
      thirds: change.thirds.unwrap_or(self.thirds),
      center: change.center.unwrap_or(self.center),
      action_safe: change.action_safe.unwrap_or(self.action_safe),
      title_safe: change.title_safe.unwrap_or(self.title_safe),
    };
    let selected = next.aspect != Aspect::Original
      || next.thirds
      || next.center
      || next.action_safe
      || next.title_safe;
    next.enabled = change
      .enabled
      .unwrap_or(selected && (next != self || self.enabled));
    if next.enabled && !selected {
      next.thirds = true;
    }
    next
  }

  // Work in the full picture, never the visible subsection of a magnified frame.
  pub fn paint(self, picture: Bounds<Pixels>, window: &mut Window) {
    let area = self.aspect.area(picture);
    if self.aspect != Aspect::Original {
      shade_outside(picture, area, window);
      border(area, window);
    }
    for (enabled, percent) in [(self.action_safe, 0.05), (self.title_safe, 0.1)] {
      if enabled {
        let margin = point(area.size.width * percent, area.size.height * percent);
        border(inset(area, margin), window);
      }
    }
    if self.thirds {
      for part in [1. / 3., 2. / 3.] {
        let x = area.left() + area.size.width * part;
        let y = area.top() + area.size.height * part;
        line(point(x, area.top()), point(x, area.bottom()), window);
        line(point(area.left(), y), point(area.right(), y), window);
      }
    }
    if self.center {
      let c = area.center();
      let arm = px(10.)
        .min(area.size.width * 0.1)
        .min(area.size.height * 0.1);
      for delta in [point(arm, px(0.)), point(px(0.), arm)] {
        line(c - delta, c + delta, window);
      }
    }
  }

  pub(super) fn region(self, frame: Frame) -> [f32; 4] {
    frame.normalized_rect(self.aspect.area(frame.picture))
  }
}

fn inset(bounds: Bounds<Pixels>, margin: Point<Pixels>) -> Bounds<Pixels> {
  Bounds::from_corners(bounds.origin + margin, bounds.bottom_right() - margin)
}

fn shade_outside(picture: Bounds<Pixels>, area: Bounds<Pixels>, window: &mut Window) {
  let mut shade = |a, b| {
    let bounds = Bounds::from_corners(a, b);
    if !bounds.is_empty() {
      window.paint_quad(fill(bounds, rgba(0x03060994)));
    }
  };
  shade(picture.origin, point(area.left(), picture.bottom()));
  shade(point(area.right(), picture.top()), picture.bottom_right());
  shade(point(area.left(), picture.top()), area.top_right());
  shade(area.bottom_left(), point(area.right(), picture.bottom()));
}

// A dark keyline keeps the thin white marks readable on both snow and shadows.
fn border(area: Bounds<Pixels>, window: &mut Window) {
  let edge = point(px(1.), px(1.));
  window.paint_quad(outline(
    inset(area, edge),
    rgba(0x00000088),
    Default::default(),
  ));
  window.paint_quad(outline(area, rgba(0xffffffd4), Default::default()));
}

fn line(a: Point<Pixels>, b: Point<Pixels>, window: &mut Window) {
  let delta = if a.x == b.x {
    point(px(1.), px(0.))
  } else {
    point(px(0.), px(1.))
  };
  window.paint_quad(fill(Bounds::from_corners(a - delta, b), rgba(0x00000080)));
  window.paint_quad(fill(Bounds::from_corners(a, b + delta), rgba(0xffffffcc)));
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::size;

  #[test]
  fn masks_stay_on_the_picture_when_panned_or_letterboxed() {
    let stage = Bounds {
      origin: point(px(33.), px(91.)),
      size: size(px(640.), px(480.)),
    };
    for zoom in [1., 2., 8.] {
      let settings = Settings {
        zoom,
        center: [0.13, 0.71],
        ..Settings::default()
      };
      let frame = Frame::new(stage, 16. / 9., settings);
      let mut guides = Guides {
        enabled: true,
        aspect: Aspect::Vertical,
        ..Guides::default()
      };
      assert_eq!(guides.region(frame), [0.34179688, 0., 0.6582031, 1.]);
      guides.aspect = Aspect::Square;
      assert_eq!(guides.region(frame), [0.21875, 0., 0.78125, 1.]);
      let portrait = Frame::new(stage, 9. / 16., settings);
      assert_eq!(guides.region(portrait), [0., 0.21875, 1., 0.78125]);
    }
  }

  #[test]
  fn hiding_preserves_selection_and_removing_the_last_guide_disables_it() {
    let toggle = |enabled| GuideChange {
      enabled: Some(enabled),
      ..Default::default()
    };
    let active = Guides::default().updated(toggle(true));
    assert!(active.enabled && active.thirds);
    let hidden = active.updated(toggle(false));
    assert!(!hidden.enabled && hidden.thirds);
    assert_eq!(active, hidden.updated(toggle(true)));
    assert_eq!(
      Guides::default(),
      active.updated(GuideChange {
        thirds: Some(false),
        ..Default::default()
      })
    );
  }
}
