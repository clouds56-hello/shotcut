//! A moving miniature. The lift, trees and lodge are independent stages
//! with no baked viewpoint and no dependence on an external DCC package.
use super::*;
mod assembly;
mod shoot;
mod textures;

const DURATION: Time = Time::seconds(9);
const FULL: Span = Span {
  start: Time::ZERO,
  duration: DURATION,
};

fn reflectance(rgb: u32) -> [f32; 3] {
  [16, 8, 0].map(|n| (((rgb >> n) & 255u32) as f32 / 255.).powf(2.2))
}

#[derive(Default)]
struct Parts(Vec<Layer>);

impl Parts {
  fn put(
    &mut self,
    key: &str,
    asset: &str,
    [x, y, z]: [f64; 3],
    [width, height, depth]: [f64; 3],
  ) -> &mut Layer {
    self.0.push(Layer {
      controls: None,
      name: None,
      blend: Default::default(),
      blend_space: Default::default(),
      time_map: Default::default(),
      id: id(key),
      source: id(asset),
      span: FULL,
      offset: Time::ZERO,
      visible: true,
      opacity: 1.,
      mesh: None,
      motion: None,
      material: None,
      transform: Transform {
        x,
        y,
        z,
        width,
        height,
        depth,
        ..Default::default()
      },
    });
    self.0.last_mut().unwrap()
  }
  fn solid(
    &mut self,
    key: &str,
    shape: &str,
    center: [f64; 3],
    dimensions: [f64; 3],
    color: u32,
  ) -> &mut Layer {
    let item = self.put(key, shape, center, dimensions);
    item.material = Some(Material {
      albedo: reflectance(color),
      ..Default::default()
    });
    item
  }
  fn block(&mut self, key: &str, center: [f64; 3], dimensions: [f64; 3], color: u32) -> &mut Layer {
    self.solid(key, "block", center, dimensions, color)
  }
  fn glow(&mut self, key: &str, center: [f64; 3], dimensions: [f64; 3], color: u32) -> &mut Layer {
    let item = self.block(key, center, dimensions, color);
    item.material.as_mut().unwrap().unlit = true;
    item
  }

  fn scene(self, size: Size, lighting: Lighting) -> Object {
    Object::Scene3D(Scene3D {
      stage: Stage {
        size,
        duration: DURATION,
        layers: self.0,
        rig: Rig::default(),
      },
      lighting,
    })
  }
  fn instance(self, [width, height]: [u32; 2]) -> Object {
    self.scene(
      Size { width, height },
      Lighting {
        use_parent: true,
        ..Default::default()
      },
    )
  }
}

pub(super) fn build(dir: &Path) -> Result<()> {
  textures::make(dir)?;
  let root = MediaRoot::new(dir)?;
  let mut edits = vec![
    media(&root, "dusk", "Evening sky", "dusk.png")?,
    media(&root, "bells", "Summit bells", "bells.wav")?,
    composition::lettering(
      "letters",
      "Trail lettering",
      "NORTH  04",
      Size {
        width: 616,
        height: 156,
      },
      90.,
      5.,
    ),
  ];
  edits.extend(assembly::templates());
  edits.push(object("station", "Summit station", assembly::station()));
  edits.extend(shoot::edits());
  let mut session = Session::open(dir)?;
  session.save(
    "assembly",
    "Build the miniature and follow the lift",
    &edits,
  )?;
  session.save(
    "winter",
    "Light the windows and focus on the crossing",
    &shoot::light(),
  )?;
  session.render(dir, root, 3830)
}
