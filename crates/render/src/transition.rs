use crate::{Gpu, Input, fullscreen::Fullscreen};
use review_core::{Blend, Direction};
use wgpu::util::DeviceExt;

fn parameters(blend: Blend, progress: f32) -> [f32; 4] {
  // A zero axis marks a dissolve. Only wipes need feathering, so
  // the fourth component can select the transfer on a dissolve.
  let [x, y, w] = match blend {
    Blend::Dissolve => [0., 0., 0.],
    Blend::DisplayDissolve => [0., 0., 1.],
    Blend::Wipe { direction, feather } => {
      let [x, y] = match direction {
        Direction::Left => [-1., 0.],
        Direction::Right => [1., 0.],
        Direction::Up => [0., -1.],
        Direction::Down => [0., 1.],
      };
      [x, y, feather as f32]
    }
  };
  [progress, x, y, w]
}

/// Incoming weight at the center of the rendered pixel containing
/// a normalized image coordinate. Matches the transition fragment pass,
/// including the first and last texel on a hard edge.
pub fn transition_weight(
  blend: Blend,
  progress: f64,
  at: [f64; 2],
  size: review_core::Size,
) -> f32 {
  let [t, x, y, feather] = parameters(blend, progress as f32);
  if x == 0. && y == 0. || t <= 0. || t >= 1. {
    return t.clamp(0., 1.);
  }
  let center = |p: f64, length: u32| {
    let n = f64::from(length.max(1));
    let pixel = (p * n).floor().clamp(0., n - 1.);
    (pixel as f32 + 0.5) / n as f32
  };
  let distance =
    (center(at[0], size.width) - 0.5) * x + (center(at[1], size.height) - 0.5) * y + 0.5;
  if feather <= 0. {
    return if distance < t { 1. } else { 0. };
  }
  let end = t * (1. + feather);
  let start = end - feather;
  if end == start {
    return if distance < end { 1. } else { 0. };
  }
  let w = ((distance - start) / (end - start)).clamp(0., 1.);
  1. - w * w * (3. - 2. * w)
}

pub(super) struct Transition(Fullscreen);

impl Transition {
  pub fn new(gpu: &Gpu) -> Self {
    Self(Fullscreen::with_transfer(
      gpu,
      "film transition",
      include_str!("transition.wgsl"),
    ))
  }

  pub fn draw(
    &self,
    gpu: &Gpu,
    encoder: &mut wgpu::CommandEncoder,
    target: &wgpu::Texture,
    inputs: [&Input; 2],
    blend: Blend,
    progress: f32,
  ) {
    let params = gpu
      .device
      .create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("transition parameters"),
        contents: bytemuck::cast_slice(&parameters(blend, progress)),
        usage: wgpu::BufferUsages::UNIFORM,
      });
    let views = inputs.map(|input| input.texture.create_view(&Default::default()));
    let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
      label: Some("transition inputs"),
      layout: &self.0.layout(),
      entries: &[
        wgpu::BindGroupEntry {
          binding: 0,
          resource: wgpu::BindingResource::TextureView(&views[0]),
        },
        wgpu::BindGroupEntry {
          binding: 1,
          resource: wgpu::BindingResource::TextureView(&views[1]),
        },
        wgpu::BindGroupEntry {
          binding: 2,
          resource: params.as_entire_binding(),
        },
      ],
    });
    self.0.draw(encoder, target, &group);
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use review_core::Size;

  #[test]
  fn read_the_same_pixel_through_a_cut_or_a_feather() {
    let size = Size {
      width: 8,
      height: 4,
    };
    let incoming =
      |direction, feather, at| transition_weight(Blend::Wipe { direction, feather }, 0.5, at, size);
    for (axis, forward, backward) in [
      (0, Direction::Right, Direction::Left),
      (1, Direction::Down, Direction::Up),
    ] {
      let mut p = [0.5, 0.5];
      p[axis] = 0.4999;
      assert_eq!(incoming(forward, 0., p), 1.);
      assert_eq!(incoming(backward, 0., p), 0.);
      let before = incoming(forward, 0.5, p);
      assert!(before > 0.5 && before < 1.);
      p[axis] = 0.50;
      assert_eq!(incoming(forward, 0., p), 0.);
      assert_eq!(incoming(backward, 0., p), 1.);
      assert_eq!(incoming(backward, 0.5, p), before);
    }
    for blend in [Blend::Dissolve, Blend::DisplayDissolve] {
      assert_eq!(transition_weight(blend, 0.25, [1., 0.], size), 0.25);
    }
  }
}
