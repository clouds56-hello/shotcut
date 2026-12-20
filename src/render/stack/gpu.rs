//! The worker owns one mixer. Pixel spans live through the synchronous draw.
use crate::{
  render::Frame,
  scene::{Blend, Camera, Fit, Pose, Shape, Source, Surface},
};
use std::{
  ffi::{CString, c_char, c_void},
  ptr::NonNull,
};

#[repr(C)]
struct Plane {
  rows: [[f32; 4]; 10],
  pixels: *const u8,
  width: u32,
  height: u32,
  stride: u32,
  minify: u32,
  mode: u32,
  sigma: f32,
}
const _: () = assert!(size_of::<Plane>() == 192);

// Upload only the texels intersecting the crop. A filter that samples a
// coarse level near the boundary must never bring excluded pixels back.
// Fractional edges stay in the shader's continuous coordinates.
fn crop_axis(size: u32, uv: &mut [f32; 4], crop: &mut [f32; 4], axis: usize) -> (u32, u32) {
  let end = axis + 2;
  let first = ((crop[axis] * size as f32).floor() as u32).min(size - 1);
  let last = ((crop[end] * size as f32).ceil() as u32).clamp(first + 1, size);
  let length = last - first;
  if length == size {
    return (first, length);
  }
  let remap = |x: f32| (x * size as f32 - first as f32) / length as f32;
  uv[axis] = remap(uv[axis]);
  uv[end] *= size as f32 / length as f32;
  crop[axis] = remap(crop[axis]);
  crop[end] = remap(crop[end]);
  (first, length)
}

fn needs_mips(corners: &[[f32; 4]; 4], output: [u32; 2], span: [f32; 2]) -> bool {
  let origin = corners[0];
  // A tilted plane can be magnified in front and minified at the back.
  if corners.iter().any(|c| c[3] != origin[3]) {
    return true;
  }
  (0..2).any(|axis| {
    let tip = corners[axis + 1];
    let dx = (tip[0] - origin[0]) * output[0] as f32;
    let dy = (tip[1] - origin[1]) * output[1] as f32;
    dx.hypot(dy) < 2. * origin[3] * span[axis] - 0.001
  })
}

unsafe extern "C" {
  fn plane_create(code: *const u8, length: usize, w: u32, h: u32) -> *mut c_void;
  fn plane_release(handle: *mut c_void);
  fn plane_straight_alpha(pixels: *mut u8, length: usize, width: u32, height: u32) -> i32;
  fn plane_matte(bgra: *const u8, mask: *mut u8, pixels: usize);
  fn plane_draw(
    handle: *mut c_void,
    layers: *const Plane,
    count: usize,
    transparent: i32,
    dest: *mut u8,
    capacity: usize,
  ) -> i32;
  fn plane_text(
    value: *const c_char,
    font: *const c_char,
    size: f32,
    color: *const f32,
    dest: *mut u8,
    w: u32,
    h: u32,
  ) -> i32;
}

impl Frame {
  pub(crate) fn alpha_mask(width: u32, height: u32, source: &[u8]) -> Option<Self> {
    let pixels = (width as usize).checked_mul(height as usize)?;
    if pixels == 0 || pixels.checked_mul(4)? != source.len() {
      return None;
    }
    let mut bgra = vec![0; source.len()];
    // SAFETY: both spans contain exactly four bytes per pixel. The output
    // allocation is distinct and the bridge retains neither pointer.
    unsafe { plane_matte(source.as_ptr(), bgra.as_mut_ptr(), pixels) };
    Some(Self {
      width,
      height,
      bgra,
    })
  }

  pub(crate) fn into_straight_alpha(mut self) -> Result<Self, String> {
    // SAFETY: pixels covers the mutable span for this synchronous call.
    // The bridge checks that it contains exactly the specified image.
    let ok = unsafe {
      plane_straight_alpha(
        self.bgra.as_mut_ptr(),
        self.bgra.len(),
        self.width,
        self.height,
      )
    };
    if ok == 0 {
      return Err("Could not prepare the transparent input.".into());
    }
    Ok(self)
  }
}

pub(super) struct Mixer {
  handle: NonNull<c_void>,
  width: u32,
  height: u32,
}
pub(super) struct Item<'a> {
  pub surface: &'a Surface,
  pub pose: Pose,
  pub frame: Option<&'a Frame>,
  pub source: Option<&'a Source>,
}

fn blank(width: u32, height: u32) -> Frame {
  Frame {
    width,
    height,
    bgra: vec![0; width as usize * height as usize * 4],
  }
}

pub(super) fn title(source: &Source, width: u32) -> Result<Frame, String> {
  let Source::Text {
    text,
    size,
    font,
    color,
  } = source
  else {
    return Err("Expected a title.".into());
  };
  let text = CString::new(text.as_str()).map_err(|_| "Invalid text.")?;
  let family =
    CString::new(font.as_deref().unwrap_or("HelveticaNeue-Medium")).map_err(|_| "Invalid font.")?;
  let mut frame = blank(width, width * 9 / 16);
  // SAFETY: NUL-terminated UTF-8 and the RGBA color live until the draw
  // returns. The destination contains exactly four bytes per pixel.
  let result = unsafe {
    plane_text(
      text.as_ptr(),
      family.as_ptr(),
      *size * width as f32 / 1920.,
      color.as_ptr(),
      frame.bgra.as_mut_ptr(),
      frame.width,
      frame.height,
    )
  };
  if result != 1 {
    return Err("Cannot draw the text layer.".into());
  }
  Ok(frame)
}

impl Mixer {
  pub fn new(width: u32, height: u32) -> Result<Self, String> {
    let code = include_bytes!("../../scene/plane.metal");
    // SAFETY: creation copies the shader bytes and returns a retained object.
    let ptr = unsafe { plane_create(code.as_ptr(), code.len(), width, height) };
    Ok(Self {
      handle: NonNull::new(ptr).ok_or("Cannot create the Metal scene mixer.")?,
      width,
      height,
    })
  }

  pub fn draw(
    &mut self,
    camera: Camera,
    items: &[Item<'_>],
    transparent: bool,
  ) -> Result<Frame, String> {
    self.draw_projected(items, transparent, |_, item| {
      item.pose.project(camera, item.surface.world, 16. / 9.)
    })
  }

  pub(super) fn draw_projected(
    &mut self,
    items: &[Item<'_>],
    transparent: bool,
    project: impl Fn(usize, &Item<'_>) -> crate::scene::Projection,
  ) -> Result<Frame, String> {
    static WHITE: [u8; 4] = [255; 4];
    let mut planes = Vec::with_capacity(items.len());
    let mut pixels = 0u64;
    for (index, item) in items.iter().enumerate() {
      let s = item.surface;
      let p = &item.pose;
      let projection = project(index, item);
      if p.opacity == 0. || projection.behind_camera() {
        continue;
      }
      let (width, height, bgra) = item.frame.map_or((1, 1, WHITE.as_slice()), |f| {
        (f.width, f.height, f.bgra.as_slice())
      });
      pixels += u64::from(width) * u64::from(height);
      if pixels > 128 * 1024 * 1024
        || width == 0
        || height == 0
        || bgra.len() != width as usize * height as usize * 4
      {
        return Err("Invalid scene pixel count or texture budget exceeded.".into());
      }
      let (kind, paint) = match item.source {
        Some(Source::Solid { color }) => (1., *color),
        Some(Source::Light { color }) => (2., *color),
        _ => (0., [1.; 4]),
      };
      let mut rows = [[0.; 4]; 10];
      rows[..4].copy_from_slice(&projection.corners);
      let mut uv = p.sampling(
        if kind > 0. { Fit::Stretch } else { s.fit },
        width as f32 / height as f32,
      );
      let minify = kind == 0.
        && (width > 1 || height > 1)
        && needs_mips(
          &projection.corners,
          [self.width, self.height],
          [width as f32 * uv[2], height as f32 * uv[3]],
        );
      let mut crop = p.crop;
      let (left, columns) = crop_axis(width, &mut uv, &mut crop, 0);
      let (top, lines) = crop_axis(height, &mut uv, &mut crop, 1);
      rows[4] = uv;
      rows[5] = crop;
      if let Some(mask) = s.mask {
        rows[6] = mask.rect;
        rows[7] = [
          if mask.shape == Shape::Ellipse { 2. } else { 1. },
          mask.feather,
          f32::from(mask.invert),
          kind,
        ];
      }
      rows[7][3] = kind;
      rows[8] = [p.opacity, p.exposure, p.saturation, p.glow];
      rows[9] = paint;
      let mode = match s.blend {
        Blend::Normal => 0,
        Blend::Screen => 1,
        Blend::Add => 2,
        Blend::Multiply => 3,
      };
      let sigma = (projection.blur * width as f32 / (1920. * p.width)).min(80.);
      planes.push(Plane {
        rows,
        width: columns,
        height: lines,
        stride: width * 4,
        minify: u32::from(minify && (columns > 1 || lines > 1)),
        pixels: bgra[((top * width + left) * 4) as usize..].as_ptr(),
        mode,
        sigma,
      });
    }
    let mut output = blank(self.width, self.height);
    // SAFETY: the planes borrow the caller's image buffers. The bridge checks
    // output length and waits for the GPU before returning.
    let ok = unsafe {
      plane_draw(
        self.handle.as_ptr(),
        planes.as_ptr(),
        planes.len(),
        transparent as i32,
        output.bgra.as_mut_ptr(),
        output.bgra.len(),
      )
    };
    if ok != 1 {
      return Err("Metal could not draw the sequence layers.".into());
    }
    Ok(output)
  }
}
impl Drop for Mixer {
  fn drop(&mut self) {
    // SAFETY: this releases the sole retain from plane_create.
    unsafe { plane_release(self.handle.as_ptr()) }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::scene::Mask;

  const WIDTH: u32 = 320;
  const HEIGHT: u32 = 180;

  fn pixel(frame: &Frame, x: u32, y: u32) -> &[u8] {
    let index = ((y * frame.width + x) * 4) as usize;
    &frame.bgra[index..index + 4]
  }

  fn draw(mixer: &mut Mixer, frame: &Frame, surface: &Surface) -> Frame {
    let item = Item {
      surface,
      pose: surface.pose,
      frame: Some(frame),
      source: None,
    };
    mixer.draw(Camera::default(), &[item], true).unwrap()
  }

  fn defocused() -> Surface {
    Surface {
      pose: Pose {
        blur: 30.,
        ..Pose::default()
      },
      ..Surface::default()
    }
  }

  #[test]
  fn fractional_crops_keep_the_same_source_coordinates() {
    for (width, height) in [(1, 1), (3, 5), (1919, 1079)] {
      let p = Pose {
        crop: [0.37, 0.002, 0.91, 0.837],
        ..Pose::default()
      };
      for fit in [Fit::Contain, Fit::Cover, Fit::Stretch] {
        let original = p.sampling(fit, width as f32 / height as f32);
        let mut uv = original;
        let mut crop = p.crop;
        for (i, n) in [width, height].into_iter().enumerate() {
          let (offset, length) = crop_axis(n, &mut uv, &mut crop, i);
          assert!(length > 0 && offset + length <= n);
          for k in [i, i + 2] {
            assert!((offset as f32 + length as f32 * crop[k] - p.crop[k] * n as f32).abs() < 0.001);
          }
          for t in [0., 0.3, 0.8, 1.] {
            let source = n as f32 * (original[i] + original[i + 2] * t);
            let upload = offset as f32 + length as f32 * (uv[i] + uv[i + 2] * t);
            assert!((source - upload).abs() < 0.001);
          }
        }
      }
    }
  }

  #[test]
  fn normal_video_skips_mips_until_the_projection_shrinks() {
    let output = [WIDTH, HEIGHT];
    let span = output.map(|x| x as f32);
    let test = |pose: Pose| {
      let plane = pose.project(Camera::default(), true, 16. / 9.);
      needs_mips(&plane.corners, output, span)
    };
    assert!(!test(Pose::default()));
    assert!(!test(Pose {
      rotation: [0., 0., 22.],
      ..Pose::default()
    }));
    assert!(test(Pose {
      rotation: [0., 7., 0.],
      ..Pose::default()
    }));
    assert!(test(Pose {
      height: 0.48,
      ..Pose::default()
    }));
    assert!(test(Pose {
      z: -0.63,
      ..Pose::default()
    }));
  }

  #[test]
  #[ignore = "checks mip and blur radii around cropped Metal textures"]
  fn small_moving_crops_exclude_pixels_beyond_all_four_edges() {
    let mut mixer = Mixer::new(WIDTH, HEIGHT).unwrap();
    let mut source = blank(257, 129);
    let mut surface = Surface {
      fit: Fit::Stretch,
      pose: Pose {
        width: 16. / WIDTH as f32,
        height: 8. / HEIGHT as f32,
        ..Pose::default()
      },
      ..Surface::default()
    };
    for (x, y, w, h, blur) in [
      (17, 3, 128, 64, 0.),
      (95, 59, 128, 64, 9.),
      (35, 15, 173, 81, 0.),
      (79, 7, 1, 121, 0.),
      (254, 126, 1, 1, 0.),
    ] {
      for (i, p) in source.bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        *p = if (x..x + w).contains(&(i % 257)) && (y..y + h).contains(&(i / 257)) {
          [30, 100, 10, 128]
        } else {
          [0, 0, 255, 255]
        };
      }
      surface.pose.blur = blur;
      surface.pose.crop = [
        x as f32 / 257.,
        y as f32 / 129.,
        (x + w) as f32 / 257.,
        (y + h) as f32 / 129.,
      ];
      let frame = draw(&mut mixer, &source, &surface);
      for row in 86..94 {
        for col in 152..168 {
          let p = pixel(&frame, col, row);
          assert!(
            p.iter()
              .zip([30, 100, 10, 128])
              .all(|(a, b)| a.abs_diff(b) <= 2),
            "crop {w}x{h} at ({x},{y}) produced {p:?} at ({col},{row})"
          );
        }
      }
    }
  }

  #[test]
  #[ignore = "checks contained and stretched silhouettes on Metal"]
  fn a_narrow_plane_has_the_same_coverage_inside_a_wider_surface() {
    let mut mixer = Mixer::new(WIDTH, HEIGHT).unwrap();
    let mut source = blank(1, 32);
    source.bgra.as_chunks_mut::<4>().0.fill([0, 0, 255, 255]);
    for (fit, width) in [(Fit::Stretch, 0.5), (Fit::Contain, 32.)] {
      let mut surface = Surface {
        fit,
        pose: Pose {
          width: width / WIDTH as f32,
          height: 16. / HEIGHT as f32,
          ..Pose::default()
        },
        ..Surface::default()
      };
      for phase in 0..=4 {
        surface.pose.x = 0.5 + phase as f32 / (4 * WIDTH) as f32;
        let frame = draw(&mut mixer, &source, &surface);
        let mut total = 0u16;
        for col in 158..163 {
          let p = pixel(&frame, col, HEIGHT / 2);
          assert_eq!(p, [0, 0, p[3], p[3]]);
          total += u16::from(p[3]);
        }
        assert!(
          total.abs_diff(128) <= 2,
          "{fit:?} at {phase} had alpha {total}"
        );
      }
    }
  }

  #[test]
  #[ignore = "checks coverage at the join between projected layers on Metal"]
  fn neighboring_panels_meet_inside_a_pixel_without_a_transparent_seam() {
    let mut mixer = Mixer::new(WIDTH, HEIGHT).unwrap();
    let mut red = blank(1, 1);
    let mut blue = blank(1, 1);
    red.bgra.copy_from_slice(&[0, 0, 255, 255]);
    blue.bgra.copy_from_slice(&[255, 0, 0, 255]);
    let surface = Surface {
      fit: Fit::Stretch,
      ..Surface::default()
    };
    let offset = 0.5 / WIDTH as f32;
    let panel = |frame, x| Item {
      surface: &surface,
      pose: Pose {
        x: x + offset,
        width: 0.5,
        ..Pose::default()
      },
      frame: Some(frame),
      source: None,
    };
    let items = [panel(&red, 0.25), panel(&blue, 0.75)];
    let frame = mixer.draw(Camera::default(), &items, true).unwrap();
    for y in [0, HEIGHT / 2, HEIGHT - 1] {
      assert_eq!(pixel(&frame, WIDTH / 2 - 1, y), [0, 0, 255, 255]);
      let edge = pixel(&frame, WIDTH / 2, y);
      assert!(edge[0].abs_diff(128) <= 1 && edge[2].abs_diff(128) <= 1);
      assert_eq!(edge[3], 255);
      assert_eq!(pixel(&frame, WIDTH / 2 + 1, y), [255, 0, 0, 255]);
    }
  }

  #[test]
  #[ignore = "checks minification of moving scene layers on Metal"]
  fn small_moving_layers_preserve_coverage_across_scale_changes() {
    let mut mixer = Mixer::new(WIDTH, HEIGHT).unwrap();
    let mut source = blank(128, 64);
    for (x, p) in source.bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
      if x % 8 < 4 {
        *p = [0, 64, 192, 192];
      }
    }
    let mut surface = Surface {
      fit: Fit::Stretch,
      ..Surface::default()
    };
    for step in [1, 8, 4, 8, 1] {
      surface.pose.width = 128. / (WIDTH * step) as f32;
      surface.pose.height = 64. / (HEIGHT * step) as f32;
      for phase in 0..step {
        surface.pose.x = 0.5 + phase as f32 / (WIDTH * step) as f32;
        let frame = draw(&mut mixer, &source, &surface);
        let p = pixel(&frame, WIDTH / 2, HEIGHT / 2);
        if step == 8 {
          assert!(
            p.iter()
              .zip([0, 32, 96, 96])
              .all(|(a, b)| a.abs_diff(b) <= 2),
            "phase {phase} has BGRA {p:?}"
          );
        } else if phase == 0 {
          assert_eq!(p, [0, 64, 192, 192]);
        }
      }
    }
  }

  #[test]
  #[ignore = "checks the blur boundaries of the Metal compositor"]
  fn blur_preserves_coverage_at_the_outer_frame() {
    let mut mixer = Mixer::new(WIDTH, HEIGHT).unwrap();
    let mut source = blank(WIDTH, HEIGHT);
    let surface = defocused();
    for color in [[220, 155, 98, 255], [110, 77, 49, 128]] {
      source.bgra.as_chunks_mut::<4>().0.fill(color);
      let picture = draw(&mut mixer, &source, &surface);
      for (x, y) in [
        (0, 0),
        (WIDTH / 2, 0),
        (WIDTH - 1, 0),
        (0, HEIGHT / 2),
        (WIDTH / 2, HEIGHT / 2),
        (WIDTH - 1, HEIGHT / 2),
        (0, HEIGHT - 1),
        (WIDTH / 2, HEIGHT - 1),
        (WIDTH - 1, HEIGHT - 1),
      ] {
        let actual = pixel(&picture, x, y);
        assert!(
          actual.iter().zip(color).all(|(a, b)| a.abs_diff(b) <= 2),
          "pixel ({x}, {y}) changed from {color:?} to {actual:?}"
        );
      }
    }
  }

  #[test]
  #[ignore = "checks premultiplied alpha and masking on Metal"]
  fn blur_respects_transparency_inside_the_source_and_the_output_mask() {
    let mut mixer = Mixer::new(WIDTH, HEIGHT).unwrap();
    let mut source = blank(WIDTH, HEIGHT);
    let pixels = source.bgra.as_chunks_mut::<4>().0;
    for line in pixels.as_chunks_mut::<{ WIDTH as usize }>().0 {
      line[WIDTH as usize / 4..].fill([0, 100, 200, 200]);
    }
    let mut surface = defocused();
    let picture = draw(&mut mixer, &source, &surface);
    assert_eq!(pixel(&picture, 0, 0), [0; 4]);
    assert_eq!(pixel(&picture, WIDTH / 8, HEIGHT / 2), [0; 4]);
    let edge = pixel(&picture, WIDTH / 4, HEIGHT / 2);
    assert!((80..140).contains(&edge[3]));
    assert!(edge[2].abs_diff(edge[3]) <= 2 && (2 * edge[1]).abs_diff(edge[3]) <= 3);

    surface.mask = Some(Mask {
      rect: [0.3, 0.1, 0.7, 0.9],
      ..Mask::default()
    });
    let picture = draw(&mut mixer, &source, &surface);
    assert_eq!(pixel(&picture, WIDTH - 1, HEIGHT / 2), [0; 4]);
    assert_eq!(pixel(&picture, WIDTH / 2, 0), [0; 4]);
    assert!(pixel(&picture, WIDTH / 2, HEIGHT / 2)[3].abs_diff(200) <= 2);
  }
}
