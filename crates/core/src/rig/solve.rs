//! Evaluate local channels first. Solve rigid dependencies in topological
//! order, leaving the original painter order intact for equal-depth output.
use super::*;
use crate::{Camera, Object, Project, Projection, Property, Scene2D, Shot, Size};

impl Transform {
  pub fn point(self, uv: [f64; 2]) -> [f64; 3] {
    let [dx, dy] = self.vector(uv);
    [self.x + dx, self.y + dy, self.z]
  }

  fn vector(self, [u, v]: [f64; 2]) -> [f64; 2] {
    rotate(
      [(u - 0.5) * self.width, (v - 0.5) * self.height],
      self.rotation,
    )
  }

  fn align(&mut self, pivot: [f64; 2], at: [f64; 3]) {
    let [x, y] = self.vector(pivot);
    self.x = at[0] - x;
    self.y = at[1] - y;
    self.z = at[2];
  }
}

fn rotate([x, y]: [f64; 2], degrees: f64) -> [f64; 2] {
  let (s, c) = degrees.to_radians().sin_cos();
  [c * x - s * y, s * x + c * y]
}

impl Camera {
  pub fn plane_scale(self, z: f64) -> Option<f64> {
    match self.projection {
      Projection::Orthographic => Some(1.),
      Projection::Perspective { distance } if z < distance => Some(distance / (distance - z)),
      _ => None,
    }
  }

  /// Top-left normalized gate position. Outside the gate remains measurable.
  pub fn project(self, point: [f64; 3], source: Size, gate: Size) -> Option<[f64; 2]> {
    let scale = self.fit(source, gate) * self.plane_scale(point[2])?;
    let [x, y] = rotate([point[0] - self.x, point[1] - self.y], -self.roll);
    Some([
      0.5 + x * scale / f64::from(gate.width),
      0.5 + y * scale / f64::from(gate.height),
    ])
  }

  pub fn fit(self, source: Size, gate: Size) -> f64 {
    self.zoom
      * (f64::from(gate.width) / f64::from(source.width))
        .min(f64::from(gate.height) / f64::from(source.height))
  }
}

impl ScenePose {
  pub fn get(&self, id: &Id) -> Option<&LayerPose> {
    self.layers.iter().find(|l| l.layer == *id)
  }

  pub fn point(&self, target: &Anchor) -> Result<[f64; 3], Error> {
    self
      .get(&target.layer)
      .map(|l| l.world.point(target.uv))
      .ok_or_else(|| invalid(&self.scene, format!("missing pose for '{}'", target.layer)))
  }
}

impl Project {
  /// Includes disabled layers and held transforms outside visible spans.
  /// Controllers remain usable even when no artwork is drawn for them.
  pub fn scene_pose(&self, id: &Id, at: Time) -> Result<ScenePose, Error> {
    let Object::Scene2D(scene) = &self.get(id)?.object else {
      return Err(invalid(id, "expected a 2D scene"));
    };
    if at >= scene.duration {
      return Err(invalid(id, "time outside the scene"));
    }
    let mut out = ScenePose {
      scene: id.clone(),
      at,
      layers: Vec::with_capacity(scene.layers.len()),
      links: vec![],
    };
    for layer in &scene.layers {
      let local = layer.span.local(at)?;
      let sample = local.unwrap_or_else(|| {
        if at < layer.span.start {
          Time::ZERO
        } else {
          layer.span.duration
        }
      });
      let (animated, opacity, mesh) = self.layer_at(layer, sample)?;
      out.layers.push(LayerPose {
        layer: layer.id.clone(),
        local,
        visible: layer.visible,
        authored: layer.transform,
        animated,
        world: animated,
        opacity,
        mesh,
        cues: vec![],
      });
    }
    if let Some(plan) = self.rigs.get(id) {
      plan.animate(self, scene, &mut out)?;
      plan.solve(scene, &mut out)?;
    }
    Ok(out)
  }

  pub fn camera_at(&self, shot: &Shot, at: Time) -> Result<Camera, Error> {
    let pose = if shot.needs_pose() {
      Some(self.scene_pose(&shot.source, shot.offset.plus(at)?)?)
    } else {
      None
    };
    self.camera_with_pose(shot, at, pose.as_ref())
  }

  pub(crate) fn camera_with_pose(
    &self,
    shot: &Shot,
    at: Time,
    pose: Option<&ScenePose>,
  ) -> Result<Camera, Error> {
    let mut camera = self.local_camera(shot, at)?;
    if let Some(tracking) = &shot.tracking {
      let pose = pose.ok_or_else(|| invalid(&shot.source, "missing scene pose for tracking"))?;
      let Object::Scene2D(scene) = &self.get(&shot.source)?.object else {
        return Err(invalid(&shot.source, "expected a scene for tracking"));
      };
      let [x, y, z] = pose.point(&tracking.target)?;
      let scale = camera.fit(scene.size, shot.size)
        * camera.plane_scale(z).ok_or_else(|| {
          invalid(
            &shot.source,
            format!(
              "tracking target '{}' lies at or behind the camera",
              tracking.target.layer
            ),
          )
        })?;
      let [dx, dy] = rotate(
        [
          (tracking.screen[0] - 0.5) * f64::from(shot.size.width) / scale,
          (tracking.screen[1] - 0.5) * f64::from(shot.size.height) / scale,
        ],
        camera.roll,
      );
      // Camera position channels remain a deliberate scene-space offset.
      camera.x += x - dx;
      camera.y += y - dy;
    }
    if let Some(target) = &shot.focus_target {
      let pose = pose.ok_or_else(|| invalid(&shot.source, "missing scene pose for focus"))?;
      let Projection::Perspective { distance } = camera.projection else {
        return Err(invalid(&shot.source, "expected perspective for focus"));
      };
      let lens = camera
        .lens
        .as_mut()
        .ok_or_else(|| invalid(&shot.source, "missing lens for focus"))?;
      lens.focus_distance = distance - pose.point(target)?[2];
      if !lens.valid() {
        return Err(invalid(
          &shot.source,
          format!("focus target '{}' outside lens range", target.layer),
        ));
      }
    }
    Ok(camera)
  }
}

impl LayerPose {
  fn set(&mut self, property: Property, value: f64, mode: BindingMode) {
    let relative = mode == BindingMode::Relative;
    let shift = |base| if relative { base + value } else { value };
    let factor = |base| if relative { base * value } else { value };
    match property {
      Property::X => self.animated.x = shift(self.authored.x),
      Property::Y => self.animated.y = shift(self.authored.y),
      Property::Z => self.animated.z = shift(self.authored.z),
      Property::Rotation => self.animated.rotation = shift(self.authored.rotation),
      Property::Width => self.animated.width = factor(self.authored.width),
      Property::Height => self.animated.height = factor(self.authored.height),
      Property::Opacity => self.opacity = factor(self.opacity),
      Property::Deformation => self.mesh.as_mut().expect("validated mesh").amount = value,
      Property::Roll | Property::Zoom | Property::Aperture | Property::FocusDistance => {
        unreachable!("validated layer channel")
      }
    }
    self.world = self.animated;
  }
}

impl Plan {
  fn animate(&self, p: &Project, scene: &Scene2D, pose: &mut ScenePose) -> Result<(), Error> {
    for (b, indices) in scene.rig.bindings.iter().zip(&self.bindings) {
      let Some(local) = b.span.local(pose.at)? else {
        continue;
      };
      let animation = p.animation(&b.motion)?;
      let at = local.plus(b.offset)?;
      for (channel, &i) in animation.channels.iter().zip(indices) {
        let role = channel.target.as_ref().expect("validated role");
        let layer = &mut pose.layers[i];
        let value = channel.sample(at).expect("validated keys");
        layer.set(channel.property, value, b.mode);
        if !layer
          .cues
          .iter()
          .any(|c| c.binding == b.id && c.target == *role)
        {
          layer.cues.push(Cue {
            binding: b.id.clone(),
            target: role.clone(),
            at,
          });
        }
      }
    }
    Ok(())
  }

  fn solve(&self, scene: &Scene2D, pose: &mut ScenePose) -> Result<(), Error> {
    let world = |pose: &ScenePose, id: &Id| pose.layers[self.indices[id]].world;
    let point = |pose: &ScenePose, anchor: &Anchor| world(pose, &anchor.layer).point(anchor.uv);
    let links = &scene.rig.constraints;
    for &i in &self.order {
      let node = &self.nodes[i];
      if let Some(k) = node.arm {
        let Constraint::TwoBoneIk {
          upper,
          lower,
          root,
          goal,
          bend,
        } = &links[k]
        else {
          unreachable!()
        };
        if &pose.layers[i].layer == upper {
          let to = self.indices[lower];
          let start = point(pose, root);
          let target = point(pose, goal);
          solve_arm(pose, i, to, start, target, *bend);
        }
        continue;
      }
      let mut t = pose.layers[i].animated;
      let mut pivot = center();
      let mut base = [t.x, t.y, t.z];
      if let Some(k) = node.attachment {
        let (target, origin, rotation, kind) = match &links[k] {
          Constraint::Parent { target, pivot, .. } => (
            target,
            *pivot,
            world(pose, &target.layer).rotation,
            LinkKind::Parent,
          ),
          Constraint::Follow { target, pivot, .. } => (target, *pivot, 0., LinkKind::Follow),
          _ => unreachable!(),
        };
        let at = point(pose, target);
        let [dx, dy] = rotate([t.x, t.y], rotation);
        base = [at[0] + dx, at[1] + dy, at[2] + t.z];
        t.rotation += rotation;
        pivot = origin;
        pose.links.push(RigLink {
          layer: pose.layers[i].layer.clone(),
          kind,
          from: world(pose, &target.layer).point(center()),
          to: base,
        });
      }
      if let Some(k) = node.aim {
        let Constraint::LookAt { target, offset, .. } = &links[k] else {
          unreachable!()
        };
        let at = point(pose, target);
        let dx = at[0] - base[0];
        let dy = at[1] - base[1];
        if dx.hypot(dy) > 1e-9 {
          t.rotation = dy.atan2(dx).to_degrees() + offset;
        }
        pose.links.push(RigLink {
          layer: pose.layers[i].layer.clone(),
          kind: LinkKind::LookAt,
          from: base,
          to: at,
        });
      }
      t.align(pivot, base);
      pose.layers[i].world = t;
    }
    Ok(())
  }
}

/// Analytic planar reach with exact segment lengths. Clamp to the reachable
/// annulus and retain a diagnostic line to the requested goal.
fn solve_arm(
  pose: &mut ScenePose,
  upper: usize,
  lower: usize,
  start: [f64; 3],
  goal: [f64; 3],
  bend: Bend,
) {
  let a = pose.layers[upper].animated;
  let b = pose.layers[lower].animated;
  let [dx, dy] = [goal[0] - start[0], goal[1] - start[1]];
  let distance = dx.hypot(dy);
  let [ux, uy] = if distance > 0. {
    [dx / distance, dy / distance]
  } else {
    rotate([1., 0.], a.rotation)
  };
  let reach = distance.clamp((a.width - b.width).abs(), a.width + b.width);
  let along = if reach == 0. {
    0.
  } else {
    (0.5 * (reach + (a.width - b.width) * (a.width + b.width) / reach)).clamp(-a.width, a.width)
  };
  let across = ((a.width - along) * (a.width + along)).max(0.).sqrt()
    * (if bend == Bend::Clockwise { 1. } else { -1. });
  let joint = [
    start[0] + ux * along - uy * across,
    start[1] + uy * along + ux * across,
    start[2],
  ];
  let tip = [start[0] + ux * reach, start[1] + uy * reach, start[2]];
  for (i, from, to) in [(upper, start, joint), (lower, joint, tip)] {
    let layer = &mut pose.layers[i];
    let t = &mut layer.world;
    t.x = (from[0] + to[0]) * 0.5;
    t.y = (from[1] + to[1]) * 0.5;
    t.z += start[2];
    t.rotation = (to[1] - from[1]).atan2(to[0] - from[0]).to_degrees();
    pose.links.push(RigLink {
      layer: layer.layer.clone(),
      kind: LinkKind::Bone,
      from,
      to,
    });
  }
  if (reach - distance).abs() > 1e-8 {
    pose.links.push(RigLink {
      layer: pose.layers[lower].layer.clone(),
      kind: LinkKind::Unreachable,
      from: tip,
      to: goal,
    });
  }
}
