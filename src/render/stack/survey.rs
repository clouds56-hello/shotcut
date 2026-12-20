//! Reproject the current feeds. The observer passes its own clip coordinates
//! to the same Metal mixer that applies crop, fit, alpha, masks and blending.
use super::{gpu::Item, *};
use crate::{
  render::observer::{Drawing, Perspective, geometry::Space},
  scene::{Fit, Projection, Surface},
};

pub(in crate::render) struct Sample<'a> {
  pub stage: &'a Stage,
  pub at: u64,
  pub space: &'a Space,
  pub screen_slots: &'a [usize],
  pub source: Option<&'a Frame>,
  pub base: Option<&'a Frame>,
  pub mixer: Option<&'a Mixer<'a>>,
}

pub(in crate::render) struct Raster(gpu::Mixer);

struct Plane<'a> {
  item: Item<'a>,
  projection: Projection,
  sort: f32,
  slot: Option<usize>,
}

impl Raster {
  pub fn new(width: u32, height: u32) -> Result<Self, String> {
    Ok(Self(gpu::Mixer::new(width, height)?))
  }

  pub fn render(&mut self, sample: Sample<'_>, drawing: &mut Drawing) -> Result<Frame, String> {
    let Sample {
      stage,
      at,
      space,
      screen_slots,
      source,
      base,
      mixer,
    } = sample;
    let camera = stage.camera_at(at);
    let scene = space.lens.perspective == Perspective::Scene;
    let mut planes = Vec::new();
    let backing = Surface {
      fit: Fit::Stretch,
      ..Default::default()
    };
    if let Some(frame) = source {
      let projection = space.source(frame.width as f64 / frame.height as f64);
      planes.push(Plane {
        slot: None,
        projection,
        sort: f32::INFINITY,
        item: Item {
          surface: &backing,
          pose: backing.pose,
          frame: Some(frame),
          source: None,
        },
      });
    }

    // Screen layers have no world depth. Keep the backplate and foreground
    // on the camera rays. Spacing occurs only in observer coordinates.
    let depth = |slot: usize, pose, surface: &Surface| {
      let screen = if slot == 0 {
        if space.flat { 1. } else { 1.5 }
      } else if space.flat {
        1.
      } else {
        0.7
      };
      let p = space.plane(pose, surface.world, screen);
      let sort = if scene && space.lens.spread && slot != 0 && !surface.world {
        // Keep lifted graphics in track order, clear of world occlusion.
        f32::NEG_INFINITY
      } else if scene {
        p.depth
      } else {
        surface.sort_depth(&pose, camera, slot == 0)
      };
      (p, sort)
    };
    if let Some(frame) = base {
      let surface = &stage.primary;
      let pose = surface.pose_at(at);
      let (projection, sort) = depth(0, pose, surface);
      planes.push(Plane {
        slot: Some(0),
        projection,
        sort,
        item: Item {
          surface,
          pose,
          frame: Some(frame),
          source: None,
        },
      });
    }
    for (i, track) in stage.tracks.iter().enumerate() {
      let Some((placement, _, pose)) = track.active_at(at) else {
        continue;
      };
      let surface = &placement.surface;
      let frame = mixer.and_then(|m| m.current_input(&placement.id));
      if frame.is_none()
        && !matches!(
          placement.source,
          Source::Solid { .. } | Source::Light { .. }
        )
      {
        return Err("Missing a frame for the observer.".into());
      }
      let (projection, sort) = depth(i + 1, pose, surface);
      planes.push(Plane {
        slot: Some(i + 1),
        projection,
        sort,
        item: Item {
          surface,
          pose,
          frame,
          source: Some(&placement.source),
        },
      });
    }
    planes.sort_by(|a, b| b.sort.total_cmp(&a.sort));
    let (items, projections): (Vec<_>, Vec<_>) = planes
      .into_iter()
      .map(|p| {
        let projection = p.slot.map_or(p.projection, |slot| {
          drawing.add_layer(slot, p.item.surface.world, p.projection, screen_slots)
        });
        (p.item, projection)
      })
      .unzip();
    self
      .0
      .draw_projected(&items, true, |i, _| projections[i])
      .and_then(Frame::into_straight_alpha)
  }
}
