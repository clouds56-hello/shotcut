//! Evaluate local channels first. Solve rigid dependencies in topological
//! order, leaving the original painter order intact for equal-depth output.
use super::*;
use crate::{Camera, Project, Projection, Property, Shot, Size, Stage};

impl Transform {
  pub fn point(self, uv: [f64; 2]) -> [f64; 3] {
    if self.pitch != 0. || self.yaw != 0. {
      return self.point3([uv[0], uv[1], 0.5]);
    }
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
    if self.pitch != 0. || self.yaw != 0. {
      let [x, y, z] = self.point(pivot);
      self.x += at[0] - x;
      self.y += at[1] - y;
      self.z += at[2] - z;
      return;
    }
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
    let [x, y, z] = self.local(point);
    let scale = self.fit(source, gate) * self.plane_scale(z)?;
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
      .ok_or_else(|| invalid(&self.scene, format!("missing pose for '{}'", target.layer)))?
      .anchor(target)
  }
}

impl Project {
  /// Local animation can be evaluated independently unless this
  /// particular layer receives a role or a solved constraint.
  pub fn rig_drives(&self, scene: &Id, layer: &Id) -> bool {
    let Some(plan) = self.rigs.get(scene) else {
      return false;
    };
    let Some(&i) = plan.indices.get(layer) else {
      return false;
    };
    let node = &plan.nodes[i];
    node.role
      || plan.morphs.contains_key(&i)
      || plan.vertices.contains_key(&i)
      || plan.opacity.contains_key(&i)
      || plan.poses.contains_key(&i)
      || node.attachment.is_some()
      || node.aim.is_some()
      || node.arm.is_some()
  }

  /// Sample a prospective rig or camera point without editing the scene.
  pub fn anchor_point(&self, id: &Id, at: Time, target: &Anchor) -> Result<[f64; 3], Error> {
    let owner = &self.get(id)?.object;
    let stage = owner
      .stage()
      .ok_or_else(|| invalid(id, "expected a scene"))?;
    let layer = stage
      .layers
      .iter()
      .find(|l| l.id == target.layer)
      .ok_or_else(|| invalid(id, format!("missing anchor target '{}'", target.layer)))?;
    target.check_position(id, owner.lighting().is_some(), layer)?;
    self.scene_pose(id, at)?.point(target)
  }

  /// Includes disabled layers and held transforms outside visible spans.
  /// Controllers remain usable even when no artwork is drawn for them.
  pub fn scene_pose(&self, id: &Id, at: Time) -> Result<ScenePose, Error> {
    self.pose_with_controls(id, at, None)
  }

  pub(crate) fn pose_with_controls(
    &self,
    id: &Id,
    at: Time,
    controls: Option<(&SceneOverrides, Time)>,
  ) -> Result<ScenePose, Error> {
    let object = &self.get(id)?.object;
    let Some(scene) = object.stage() else {
      return Err(invalid(id, "expected a scene"));
    };
    if at >= scene.duration {
      return Err(invalid(id, "time outside the scene"));
    }
    let mut out = ScenePose {
      scene: id.clone(),
      at,
      layers: Vec::with_capacity(scene.layers.len()),
      links: vec![],
      morphs: Vec::with_capacity(scene.rig.morphs.len()),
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
        vertex_blends: vec![],
        cues: vec![],
      });
    }
    if let Some(plan) = self.rigs.get(id) {
      plan.animate(self, scene, &mut out)?;
      plan.apply_morphs(&scene.rig, &mut out, controls);
      plan.solve(scene, &mut out, object.lighting().is_some())?;
    }
    Ok(out)
  }

  /// Effective magnification in shot time, including input retiming and
  /// the minimum zoom needed to cover a rotated gate. Tracking changes
  /// the camera position and focus changes the lens, so neither requires
  /// evaluating the stage when only magnification is requested.
  pub fn camera_zoom_at(&self, shot: &Shot, at: Time) -> Result<f64, Error> {
    let local = self.local_camera(shot, at)?;
    Ok(self.covered_camera(shot, local)?.zoom)
  }

  pub fn camera_at(&self, shot: &Shot, at: Time) -> Result<Camera, Error> {
    let pose = if shot.needs_pose() {
      Some(self.scene_pose(&shot.source, shot.timing(at)?.input)?)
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
      let Some(scene) = self.get(&shot.source)?.object.stage() else {
        return Err(invalid(&shot.source, "expected a scene for tracking"));
      };
      let target = pose.point(&tracking.target)?;
      let z = camera.local(target)[2];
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
      let offset = [
        (tracking.screen[0] - 0.5) * f64::from(shot.size.width) / scale,
        (tracking.screen[1] - 0.5) * f64::from(shot.size.height) / scale,
      ];
      // Slide parallel to the gate. This keeps the axial distance and
      // focus unchanged, including when observing the stage from above.
      let [right, down, _] = camera.axes();
      let dot = |axis: [f64; 3]| {
        axis
          .into_iter()
          .zip(target)
          .map(|(a, b)| a * b)
          .sum::<f64>()
      };
      let dx = dot(right) - offset[0];
      let dy = dot(down) - offset[1];
      let delta = |i: usize| right[i] * dx + down[i] * dy;
      camera.x += delta(0);
      camera.y += delta(1);
      camera.z += delta(2);
    }
    if let Some(target) = &shot.focus_target {
      let pose = pose.ok_or_else(|| invalid(&shot.source, "missing scene pose for focus"))?;
      let Projection::Perspective { distance } = camera.projection else {
        return Err(invalid(&shot.source, "expected perspective for focus"));
      };
      let axial = camera.local(pose.point(target)?)[2];
      let lens = camera
        .lens
        .as_mut()
        .ok_or_else(|| invalid(&shot.source, "missing lens for focus"))?;
      lens.focus_distance = distance - axial;
      if !lens.valid() {
        return Err(invalid(
          &shot.source,
          format!("focus target '{}' outside lens range", target.layer),
        ));
      }
    }
    self.covered_camera(shot, camera)
  }

  fn covered_camera(&self, shot: &Shot, mut camera: Camera) -> Result<Camera, Error> {
    if camera.keep_covered {
      camera.cover(self.flat_size(&shot.source, &shot.source)?, shot.size);
    }
    Ok(camera)
  }
}

impl LayerPose {
  fn set(&mut self, property: Property, value: f64, mode: BindingMode) {
    let relative = mode == BindingMode::Relative;
    let shift = |base| if relative { base + value } else { value };
    let factor = |base| mode.factor(base, value);
    match property {
      Property::X => self.animated.x = shift(self.authored.x),
      Property::Y => self.animated.y = shift(self.authored.y),
      Property::Z => self.animated.z = shift(self.authored.z),
      Property::Rotation => self.animated.rotation = shift(self.authored.rotation),
      Property::Pitch => self.animated.pitch = shift(self.authored.pitch),
      Property::Yaw => self.animated.yaw = shift(self.authored.yaw),
      Property::Depth => self.animated.depth = factor(self.authored.depth),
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
  fn animate(&self, p: &Project, scene: &Stage, pose: &mut ScenePose) -> Result<(), Error> {
    for (b, indices) in scene.rig.bindings.iter().zip(&self.bindings) {
      let Some(local) = b.span.local(pose.at)? else {
        continue;
      };
      let animation = p.animation(&b.motion)?;
      let at = local.sample_plus(b.offset)?;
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

  fn solve(&self, scene: &Stage, pose: &mut ScenePose, spatial: bool) -> Result<(), Error> {
    let world = |pose: &ScenePose, id: &Id| pose.layers[self.indices[id]].world;
    let point =
      |pose: &ScenePose, anchor: &Anchor| pose.layers[self.indices[&anchor.layer]].anchor(anchor);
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
          let start = point(pose, root)?;
          let target = point(pose, goal)?;
          solve_arm(pose, i, to, start, target, *bend);
        }
        continue;
      }
      let mut t = pose.layers[i].animated;
      let mut pivot = center();
      let mut base = [t.x, t.y, t.z];
      if let Some(k) = node.attachment {
        let (target, origin, kind) = match &links[k] {
          Constraint::Parent { target, pivot, .. } => (target, *pivot, LinkKind::Parent),
          Constraint::Follow { target, pivot, .. } => (target, *pivot, LinkKind::Follow),
          _ => unreachable!(),
        };
        let at = point(pose, target)?;
        let delta = if kind == LinkKind::Parent {
          let parent = world(pose, &target.layer);
          t.inherit(parent);
          if parent.pitch == 0. && parent.yaw == 0. {
            let [dx, dy] = rotate([t.x, t.y], parent.rotation);
            [dx, dy, t.z]
          } else {
            parent
              .orientation()
              .transform_vector3d(t.position().into())
              .to_array()
          }
        } else {
          t.position()
        };
        base = std::array::from_fn(|i| at[i] + delta[i]);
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
        let at = point(pose, target)?;
        let dx = at[0] - base[0];
        let dy = at[1] - base[1];
        if spatial && (dx.hypot(dy) > 1e-9 || (at[2] - base[2]).abs() > 1e-9) {
          t.yaw = (base[2] - at[2]).atan2(dx.hypot(dy)).to_degrees();
        }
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
