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
  mode: u32,
  sigma: f32,
}
const _: () = assert!(size_of::<Plane>() == 184);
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
    static WHITE: [u8; 4] = [255; 4];
    let mut planes = Vec::with_capacity(items.len());
    let mut pixels = 0u64;
    for item in items {
      let s = item.surface;
      let p = &item.pose;
      let projection = p.project(camera, s.world, 16. / 9.);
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
      rows[4] = p.sampling(
        if kind > 0. { Fit::Stretch } else { s.fit },
        width as f32 / height as f32,
      );
      rows[5] = p.crop;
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
        width,
        height,
        pixels: bgra.as_ptr(),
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
