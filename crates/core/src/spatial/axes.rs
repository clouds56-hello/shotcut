//! Cameras and model transforms share the same handedness. Compute
//! rotations in scene units before mapping to the Y-up GPU clip volume.
use crate::{Camera, Transform};
use euclid::{
  Angle,
  default::{Rotation3D, Vector3D},
};

type V = Vector3D<f64>;
type R = Rotation3D<f64>;

fn rad(deg: f64) -> Angle<f64> {
  Angle::radians(deg.to_radians())
}

impl Transform {
  pub(crate) fn orientation(self) -> R {
    R::around_x(rad(self.pitch))
      .then(&R::around_y(rad(self.yaw)))
      .then(&R::around_z(rad(self.rotation)))
  }
  /// Model axes after scaling, in parent coordinates.
  pub fn axes(self) -> [[f64; 3]; 3] {
    let rot = self.orientation();
    [
      [self.width, 0., 0.],
      [0., self.height, 0.],
      [0., 0., self.depth],
    ]
    .map(|v| rot.transform_vector3d(V::from(v)).to_array())
  }
  pub fn position(self) -> [f64; 3] {
    [self.x, self.y, self.z]
  }
  pub fn point3(self, [u, v, w]: [f64; 3]) -> [f64; 3] {
    let delta = V::new(
      (u - 0.5) * self.width,
      (v - 0.5) * self.height,
      (w - 0.5) * self.depth,
    );
    (self.orientation().transform_vector3d(delta) + V::from(self.position())).to_array()
  }

  /// Compose orientations as quaternions, then expose XYZ Euler channels
  /// for the pose inspector. At a pole choose the equivalent zero-roll pose.
  pub(crate) fn inherit(&mut self, parent: Self) {
    if parent.pitch == 0. && parent.yaw == 0. {
      self.rotation += parent.rotation;
      return;
    }
    let r = self
      .orientation()
      .then(&parent.orientation())
      .to_transform();
    let horizontal = r.m11.hypot(r.m12);
    self.yaw = (-r.m13).atan2(horizontal).to_degrees();
    if horizontal > 1e-10 {
      self.pitch = r.m23.atan2(r.m33).to_degrees();
      self.rotation = r.m12.atan2(r.m11).to_degrees();
    } else {
      self.pitch = (-r.m32).atan2(r.m22).to_degrees();
      self.rotation = 0.;
    }
  }
}

impl Camera {
  pub fn pivot(self) -> [f64; 3] {
    [self.x, self.y, self.z]
  }
  /// Right, down and toward the eye. Positive pitch raises the eye.
  pub fn axes(self) -> [[f64; 3]; 3] {
    let orientation = R::around_z(rad(self.roll))
      .then(&R::around_x(rad(self.pitch)))
      .then(&R::around_y(rad(self.yaw)));
    [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]]
      .map(|v| orientation.transform_vector3d(V::from(v)).to_array())
  }
  pub fn local(self, point: [f64; 3]) -> [f64; 3] {
    let v = V::from(point) - V::from(self.pivot());
    self.axes().map(|axis| v.dot(V::from(axis)))
  }
  pub fn world(self, local: [f64; 3]) -> [f64; 3] {
    self
      .axes()
      .into_iter()
      .zip(local)
      .fold(V::from(self.pivot()), |v, (axis, k)| v + V::from(axis) * k)
      .to_array()
  }
}
