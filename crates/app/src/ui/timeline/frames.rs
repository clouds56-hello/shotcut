//! At frame resolution there is one picture per output slot. Keep the
//! complete sample and its clock together, including on a cropped edge.
use super::*;
use crate::{preview::Tile, timeline::Cell};
use review_core::Project;
use std::ops::Range;

const GAP: f32 = 7.;

struct Reading {
  input: Option<(String, bool)>,
  zoom: Option<String>,
}

impl Reading {
  fn at(project: &Project, key: &Tile) -> Option<Self> {
    let shot = project.shot(&key.id).ok()?;
    let at = key.time?;
    // A bare still has no advancing input clock. A clip made from a
    // still does have its own duration and can drive a camera.
    let input = project.duration(&shot.source).ok().flatten().and_then(|_| {
      let timing = shot.timing(at).ok()?;
      Some((elapsed(timing.input), timing.holding))
    });
    let zoom = project
      .camera_zoom_at(shot, at)
      .ok()
      .map(camera::zoom_label);
    Some(Self { input, zoom })
  }

  fn caption(self, room: f32, height: f32) -> Option<(f32, Div)> {
    let stacked = height >= 28.;
    let mut lines = if stacked {
      column().justify_center().gap(px(1.))
    } else {
      row().gap(px(GAP))
    };
    let mut width = 0.;
    let measure = |v: &str| 18. + v.chars().count() as f32 * 6.2;
    if let Some((time, held)) = self.input
      && measure(&time) <= room
    {
      width = measure(&time);
      let mark = if held {
        div().child(Icon::Pause.draw(AMBER, 12.))
      } else {
        strong("In", DIM, 10.).w(px(12.)).line_height(px(12.))
      };
      lines = lines.child(
        row()
          .gap(px(4.))
          .child(mark)
          .child(mono(time, if held { AMBER } else { SOFT }, 10.).line_height(px(12.))),
      );
    }
    if let Some(zoom) = self.zoom {
      let next = if !stacked && width > 0. {
        width + GAP + measure(&zoom)
      } else {
        width.max(measure(&zoom))
      };
      if next <= room {
        width = next;
        lines = lines.child(
          row()
            .gap(px(4.))
            .child(Icon::Camera.draw(MINT, 12.))
            .child(mono(zoom, SOFT, 10.).line_height(px(12.))),
        );
      }
    }
    (width > 0.).then(|| (width, lines.w(px(width)).flex_none()))
  }
}

/// Keep the picture at its natural position when its caption drops
/// out of view. Pin only the picture against the visible edge. A single
/// frame spanning more than the screen stays centered in the viewport.
fn anchor(width: f32, photo: f32, group: f32, visible: Range<f32>, viewport: f32) -> f32 {
  let left = visible.start.min((width - photo).max(0.));
  let right = (visible.end - photo).max(left);
  let ideal = if width > viewport {
    (visible.start + visible.end - group) * 0.5
  } else {
    (width - group) * 0.5
  };
  ideal.clamp(left, right)
}

impl Review {
  pub(super) fn shot_pictures(&self, project: &Project, cell: &Cell) -> Div {
    let mut pictures = row().w_full().flex_1().overflow_hidden().relative();
    if cell.width <= 5. {
      return pictures;
    }
    let h = self.layout.track_height(&self.model) - 25.;
    let height = if cell.overlap { (h - 1.) * 0.5 } else { h };
    for tile in &cell.tiles {
      let width = (tile.width - 1.).max(1.);
      let screen = cell.left + tile.left + 1.;
      let visible = (-screen).clamp(0., width)..(self.layout.width - screen).clamp(0., width);
      let picture = |key: &Tile, y: f32| {
        let wide = width > height * 2.15;
        let frame = row()
          .absolute()
          .left(px(tile.left + 1.))
          .top(px(y))
          .h(px(height))
          .w(px(width))
          .overflow_hidden()
          .bg(rgb(if wide { 0x191d23 } else { DARK }))
          .justify_center();
        let image = match self.preview.tile(key) {
          Some(Ok(sample)) => sample,
          Some(Err(_)) => return frame.child(Icon::Hidden.draw(AMBER, 14.)),
          None => return frame,
        };
        if !cell.detailed {
          return frame.child(monitor::surface(image.clone(), !wide));
        }
        let ratio = image.size.width as f32 / image.size.height.max(1) as f32;
        let photo = (height * ratio).min(width);
        let room = width.min(self.layout.width) - photo - GAP * 2.;
        let caption = (height >= 12. && room >= 48.)
          .then(|| Reading::at(project, key)?.caption(room, height))
          .flatten();
        let content = photo + caption.as_ref().map_or(0., |(w, _)| w + GAP);
        let left = anchor(width, photo, content, visible.clone(), self.layout.width);
        let caption = caption.filter(|_| left + content <= visible.end);
        frame.child(
          row()
            .absolute()
            .left(px(left))
            .top_0()
            .h_full()
            .w(px(content))
            .gap(px(GAP))
            .child(
              div()
                .h_full()
                .w(px(photo))
                .flex_none()
                .child(monitor::still(image.clone())),
            )
            .children(caption.map(|(_, lines)| lines)),
        )
      };
      let mut y = 0.;
      if let Some(out) = &tile.outgoing {
        pictures = pictures.child(picture(out, y));
        y = height + 1.;
      }
      pictures = pictures.child(picture(&tile.incoming, y));
    }
    pictures
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_sample_owns_its_input_time_and_lens_even_when_the_input_stops() -> anyhow::Result<()> {
    use serde_json::json;
    let t = Time::millis;
    let size = json!({"width":640, "height":360});
    let edits: Vec<review_core::Edit> = serde_json::from_value(json!([
      {"op":"create","id":"plate","name":"Ridge","object":{
        "kind":"media","path":"ridge.png","media":{"kind":"image","size":size}}},
      {"op":"create","id":"still","name":"Still","object":{
        "kind":"shot","size":size,"source":"plate","duration":t(4000)}},
      {"op":"create","id":"selection","name":"Selection","object":{
        "kind":"clip","source":"plate","span":{"start":t(0),"duration":t(6000)}}},
      {"op":"create","id":"sweep","name":"Sweep","object":{
        "kind":"shot","size":size,"source":"selection","duration":t(4000),"offset":t(1000),
        "motion":{"kind":"inline","animation":{"duration":t(4000),"channels":[
          {"property":"zoom","keys":[{"at":t(1000),"value":1.25},{"at":t(1040),"value":1.35}]}
        ]}},
        "time_map":[{"at":t(0),"input":t(0)},{"at":t(1000),"input":t(2000)},
          {"at":t(2000),"input":t(2000)},{"at":t(4000),"input":t(4000)}]
      }}
    ]))?;
    let project = Project::default().edit(&edits)?;
    let read = |id: &str, ms| {
      let tile = Tile::live(id.parse().unwrap(), Some(t(ms)));
      Reading::at(&project, &tile).unwrap()
    };
    assert!(read("still", 1000).input.is_none());
    assert_eq!(read("sweep", 960).input, Some(("00:02.920".into(), false)));
    let a = read("sweep", 1000);
    let b = read("sweep", 1040);
    assert_eq!(a.input, Some(("00:03.000".into(), true)));
    assert_eq!(a.input, b.input);
    assert_eq!(a.zoom.as_deref(), Some("1.25×"));
    assert_eq!(b.zoom.as_deref(), Some("1.35×"));
    Ok(())
  }

  #[test]
  fn panning_keeps_an_entire_sample_in_its_slot() {
    let at = |view| anchor(250., 90., 150., view, 750.);
    assert_eq!(at(0. ..250.), 50.);
    assert_eq!(at(20. ..250.), 50.);
    assert_eq!(at(0. ..220.), 50.);
    assert_eq!(at(75. ..250.), 75.);
    assert_eq!(at(0. ..170.), 50.);
    assert_eq!(at(0. ..128.), 38.);
    assert_eq!(at(215. ..250.), 160.);
    assert_eq!(at(0. ..35.), 0.);
    assert_eq!(anchor(6000., 90., 150., 2300. ..3050., 750.), 2600.);
  }
}
