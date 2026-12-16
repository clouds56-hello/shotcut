//! The sole unsafe boundary of the compositor. Calls are synchronous, and
//! Metal copies the inputs before returning. The handle stays on one worker.
use super::{Camera, Grade, Guide, Input, Scene, TransitionKind, lut::Cube, size};
use std::{ffi::c_void, ptr::NonNull};

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Frame {
  width: u32,
  height: u32,
  pixels: *const u8,
}

type Params = [[f32; 4]; 8];

#[repr(C)]
#[derive(Default)]
struct Draw {
  inputs: [Frame; 2],
  layers: [Params; 3],
  transition: [f32; 4],
  width: u32,
  height: u32,
  has_global: u32,
  has_second: u32,
}

const _: () = assert!(size_of::<Draw>() == 448);

unsafe extern "C" {
  fn clip_metal_create(source: *const u8, length: usize, error: *mut u8, cap: usize)
  -> *mut c_void;
  fn clip_metal_destroy(handle: *mut c_void);
  fn clip_metal_upload(
    handle: *mut c_void,
    slot: usize,
    size: usize,
    rgba: *const f32,
    error: *mut u8,
    cap: usize,
  ) -> i32;
  fn clip_metal_draw(
    handle: *mut c_void,
    draw: *const Draw,
    pixels: *mut u8,
    error: *mut u8,
    cap: usize,
  ) -> i32;
}

fn message(buffer: &[u8]) -> String {
  let end = buffer
    .iter()
    .position(|&byte| byte == 0)
    .unwrap_or(buffer.len());
  String::from_utf8_lossy(&buffer[..end]).into_owned()
}

pub(super) struct Device(NonNull<c_void>);

impl Device {
  pub(super) fn new() -> Result<Self, String> {
    let source = include_str!("shader.metal");
    let mut error = [0; 4096];
    // SAFETY: The native constructor reads length bytes and writes at most
    // error.len() bytes. A non-null handle transfers one retain to Device.
    let handle = unsafe {
      clip_metal_create(
        source.as_ptr(),
        source.len(),
        error.as_mut_ptr(),
        error.len(),
      )
    };
    NonNull::new(handle)
      .map(Self)
      .ok_or_else(|| message(&error))
  }

  pub(super) fn upload_lut(&mut self, slot: usize, cube: &Cube) -> Result<(), String> {
    if !(2..=65).contains(&cube.size) || cube.rgba.len() != cube.size.pow(3) || slot >= 3 {
      return Err("Invalid LUT buffer.".into());
    }
    let mut error = [0; 4096];
    // SAFETY: The validated size covers every texel, and each texel is four
    // contiguous floats. The upload copies the table before returning.
    let ok = unsafe {
      clip_metal_upload(
        self.0.as_ptr(),
        slot,
        cube.size,
        cube.rgba.as_ptr().cast(),
        error.as_mut_ptr(),
        error.len(),
      )
    };
    if ok == 0 {
      Err(message(&error))
    } else {
      Ok(())
    }
  }

  pub(super) fn draw(
    &mut self,
    scene: &Scene<'_>,
    luts: &[Option<Cube>; 3],
  ) -> Result<Vec<u8>, String> {
    let mut draw = Draw {
      width: scene.width,
      height: scene.height,
      has_global: u32::from(!scene.framing && scene.global != &Grade::default()),
      has_second: u32::from(!scene.framing && scene.second.is_some()),
      ..Draw::default()
    };
    let mode = match scene.transition {
      TransitionKind::Cut => 0.,
      TransitionKind::Dissolve => 1.,
      TransitionKind::Fade => 2.,
      TransitionKind::Whip => 3.,
      TransitionKind::Blur => 4.,
    };
    draw.transition = [mode, scene.progress as f32, 0., 0.];
    // Reuse the guide vector in Program. Apply a single input's fade
    // after the sequence look, keeping lifted shadows and grain out of
    // black. At a transition each shot must fade before blending.
    let fade_after_look = draw.has_global != 0 && draw.has_second == 0;
    let output_aspect = f64::from(scene.width) / f64::from(scene.height);
    for (i, frame) in std::iter::once(&scene.first)
      .chain(&scene.second)
      .enumerate()
    {
      let Input {
        width,
        height,
        bgra,
        layer,
      } = *frame;
      if size(width, height)? != bgra.len() {
        return Err("Invalid frame size.".into());
      }
      draw.inputs[i] = Frame {
        width,
        height,
        pixels: bgra.as_ptr(),
      };
      let aspect = f64::from(width) / f64::from(height);
      let camera = layer.camera.constrained(aspect);
      camera.validate_for_aspect(aspect)?;
      draw.layers[i] = params(&layer.grade, luts[i].as_ref(), scene.time_ms);
      set_camera(&mut draw.layers[i], camera, aspect, output_aspect);
      if !scene.framing && !fade_after_look {
        draw.layers[i][7][0] = layer.opacity as f32;
      }
      // Keep the matte in alpha until the sequence look has been applied.
      if draw.has_global != 0 {
        draw.layers[i][6][3] = 2.;
      }
    }
    if scene.framing {
      draw.layers[0][6][3] = 1.;
      if let Some(Guide { x, top_y, bottom_y }) = scene.guide {
        draw.layers[0][7] = [x as f32, top_y as f32, bottom_y as f32, 1.];
      }
    }
    if draw.has_global != 0 {
      draw.layers[2] = params(scene.global, luts[2].as_ref(), scene.time_ms);
      draw.layers[2][6][3] = 3.;
      if fade_after_look {
        draw.layers[2][7][0] = scene.first.layer.opacity as f32;
      }
      set_camera(
        &mut draw.layers[2],
        Camera::default(),
        output_aspect,
        output_aspect,
      );
    }
    let mut output = vec![0; size(scene.width, scene.height)?];
    let mut error = [0; 4096];
    // SAFETY: Every input and the output have exactly width*height*4 bytes.
    // Draw has the same C layout as device.m and references the input slices
    // only during this call. The retained device is exclusively borrowed.
    let ok = unsafe {
      clip_metal_draw(
        self.0.as_ptr(),
        &draw,
        output.as_mut_ptr(),
        error.as_mut_ptr(),
        error.len(),
      )
    };
    if ok == 0 {
      Err(message(&error))
    } else {
      Ok(output)
    }
  }
}

impl Drop for Device {
  fn drop(&mut self) {
    // SAFETY: Device owns exactly one native retain and has no outstanding draws.
    unsafe { clip_metal_destroy(self.0.as_ptr()) };
  }
}

fn set_camera(params: &mut Params, camera: Camera, source_aspect: f64, output_aspect: f64) {
  params[0] = camera.basis(source_aspect).map(|v| v as f32);
  params[1] = [
    camera.center_x as f32,
    camera.center_y as f32,
    (output_aspect / source_aspect).max(1.) as f32,
    (source_aspect / output_aspect).max(1.) as f32,
  ];
}

fn params(grade: &Grade, cube: Option<&Cube>, time_ms: u64) -> Params {
  let c = grade.color;
  let f = &grade.filters;
  let mut params = [[0.; 4]; 8];
  params[7][0] = 1.;
  params[2] = [c.exposure, c.temperature, c.tint, c.contrast].map(|v| v as f32);
  params[3] = [
    c.highlights as f32,
    c.shadows as f32,
    c.saturation as f32,
    0.,
  ];
  params[4] = [f.grain, f.glow, f.vignette, f.sharpen].map(|v| v as f32);
  if let Some(cube) = cube.filter(|_| f.lut.is_some()) {
    params[3][3] = f.lut_strength as f32;
    for i in 0..3 {
      params[5][i] = cube.min[i];
      params[6][i] = 1. / (cube.max[i] - cube.min[i]);
    }
  }
  // All integers in this range are exactly representable as floats.
  params[5][3] = (time_ms & 0xffffff) as f32;
  params
}
