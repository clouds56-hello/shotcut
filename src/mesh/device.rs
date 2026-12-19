use super::*;
use crate::render::Frame;
use std::{
  collections::HashMap,
  ffi::{CString, c_char, c_void},
  os::unix::ffi::OsStrExt,
  ptr::NonNull,
};
#[repr(C)]
struct Packet {
  texture: u32,
  first: u32,
  count: u32,
  screen: u32,
  opacity: f32,
  wire: f32,
  gain: [f32; 3],
}
const _: () = assert!(size_of::<Packet>() == 36);

unsafe extern "C" {
  fn mesh_create(source: *const u8, length: usize, w: u32, h: u32) -> *mut c_void;
  fn mesh_release(object: *mut c_void);
  fn mesh_upload(object: *mut c_void, png: *const u8, length: usize, w: u32, h: u32) -> i32;
  fn mesh_draw(
    object: *mut c_void,
    vertices: *const [f32; 4],
    count: usize,
    draws: *const Packet,
    layers: usize,
    sigma: f32,
    sample: *const u32,
    pixels: *mut u8,
    capacity: usize,
  ) -> i32;
  fn mesh_reference(
    filename: *const c_char,
    fps: u32,
    frames: u32,
    w: u32,
    h: u32,
    dest: *mut u8,
    capacity: usize,
  ) -> i32;
  fn mesh_monitor(pixels: *mut u8, w: u32, h: u32, backdrop: u32, bounds: *mut u32);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
  pub slot: usize,
  pub alpha: u8,
}

impl Hit {
  pub fn faint(&self) -> bool {
    self.alpha < 8
  }
}

pub(super) struct Device {
  handle: NonNull<c_void>,
  size: [u32; 2],
  textures: Vec<u32>,
}

impl Drop for Device {
  fn drop(&mut self) {
    // SAFETY: a successful create transferred exactly one retain.
    unsafe { mesh_release(self.handle.as_ptr()) }
  }
}

impl Device {
  pub fn load(shot: &Shot) -> Result<Self> {
    Self::with_size(shot, shot.reference_size)
  }

  pub fn preview(shot: &Shot) -> Result<Self> {
    Self::with_size(shot, shot.preview_size())
  }

  fn with_size(shot: &Shot, [w, h]: [u32; 2]) -> Result<Self> {
    let code = include_bytes!("shader.metal");
    // SAFETY: the constructor copies the shader and owns its output surfaces.
    let handle = unsafe { mesh_create(code.as_ptr(), code.len(), w, h) };
    let mut device = Self {
      handle: NonNull::new(handle).context("Cannot start the Metal mesh renderer.")?,
      size: [w, h],
      textures: Vec::with_capacity(shot.layers.len()),
    };
    // Repeated sprites have independent poses but share one texture pyramid.
    let mut images = HashMap::new();
    for l in &shot.layers {
      let w = l.bounds.width;
      let h = l.bounds.height;
      if let Some(&(index, size)) = images.get(&l.file) {
        ensure!(size == [w, h], "Invalid PNG dimensions for {}.", l.id);
        device.textures.push(index);
        continue;
      }
      let bytes = read(&l.file, 32 << 20)?;
      ensure!(
        bytes.starts_with(b"\x89PNG\r\n\x1a\n")
          && bytes.get(16..20) == Some(&w.to_be_bytes())
          && bytes.get(20..24) == Some(&h.to_be_bytes()),
        "Invalid PNG dimensions for {}.",
        l.id
      );
      // SAFETY: upload copies the decoded pixels before releasing the borrowed data.
      let ok = unsafe { mesh_upload(device.handle.as_ptr(), bytes.as_ptr(), bytes.len(), w, h) };
      ensure!(ok == 1, "Cannot load artwork for {}.", l.id);
      let index = images.len() as u32;
      images.insert(&l.file, (index, [w, h]));
      device.textures.push(index);
    }
    Ok(device)
  }

  pub fn inspect(
    &mut self,
    shot: &Shot,
    draw: &Draw,
    animated: bool,
  ) -> Result<(Frame, Option<[f32; 4]>)> {
    let mut frame = self.render_alpha(shot, draw, animated)?;
    let bounds = composite_monitor(&mut frame, draw.backdrop);
    Ok((frame, bounds))
  }

  pub(super) fn render_alpha(&mut self, shot: &Shot, draw: &Draw, animated: bool) -> Result<Frame> {
    self.rasterize(shot, draw, animated, None)
  }

  // Test the posed sprites individually, before focus blur, wire overlays
  // and the monitor background. Keep the covered artwork for repeat picks.
  pub(super) fn pick(&mut self, shot: &Shot, draw: &Draw, point: [f32; 2]) -> Result<Vec<Hit>> {
    ensure!(
      point.iter().all(|c| (0.0..=1.0).contains(c)),
      "Point outside the picture."
    );
    let pixel =
      std::array::from_fn(|i| ((point[i] * self.size[i] as f32) as u32).min(self.size[i] - 1));
    let samples = self.rasterize(shot, draw, true, Some(pixel))?;
    let mut hits = Self::active(shot, draw)
      .zip(samples.bgra.as_chunks::<4>().0)
      .filter_map(|((slot, _), color)| {
        (color[3] != 0).then_some(Hit {
          slot,
          alpha: color[3],
        })
      })
      .collect::<Vec<_>>();
    // Avoid picking stray texture fringes over a clearer subject. Some
    // lights and translucent ink have only a few alpha levels everywhere.
    if hits.iter().any(|hit| !hit.faint()) {
      hits.retain(|hit| !hit.faint());
    }
    hits.reverse();
    Ok(hits)
  }

  fn active<'a>(shot: &'a Shot, draw: &'a Draw) -> impl Iterator<Item = (usize, &'a Layer)> {
    shot
      .draw_order(draw.frame)
      .iter()
      .map(|&slot| (slot, &shot.layers[slot]))
      .filter(|(slot, l)| l.active(*slot, draw))
  }

  fn rasterize(
    &mut self,
    shot: &Shot,
    draw: &Draw,
    animated: bool,
    sample: Option<[u32; 2]>,
  ) -> Result<Frame> {
    let wire = sample.is_none()
      && animated
      && draw.wire
      && shot.has_grid()
      && draw.backdrop != Backdrop::Alpha;
    let mut vertices = Vec::new();
    let mut layers = Vec::new();
    for (slot, l) in Self::active(shot, draw) {
      let opacity = l.keys[draw.frame].opacity;
      let first = vertices.len() as u32;
      l.vertices(shot, draw, animated, &mut vertices);
      layers.push(Packet {
        texture: self.textures[slot],
        first,
        count: vertices.len() as u32 - first,
        screen: l.screen as u32,
        opacity,
        gain: l.rgb_gain(shot, draw.frame, &draw.strengths),
        wire: if wire && l.mesh.is_some() { 0.77 } else { 0. },
      });
    }
    let [width, height] = if sample.is_some() {
      [layers.len() as u32, 1]
    } else {
      self.size
    };
    let mut bgra = vec![0; width as usize * height as usize * 4];
    if bgra.is_empty() {
      return Ok(Frame {
        width,
        height,
        bgra,
      });
    }
    let sigma = if wire || sample.is_some() {
      0.
    } else {
      shot.blur(draw.frame, &draw.strengths, width)
    };
    // SAFETY: the synchronous bridge receives the length of every input span
    // and validates the destination capacity before copying the GPU output.
    let ok = unsafe {
      mesh_draw(
        self.handle.as_ptr(),
        vertices.as_ptr(),
        vertices.len(),
        layers.as_ptr(),
        layers.len(),
        sigma,
        sample.as_ref().map_or(std::ptr::null(), |p| p.as_ptr()),
        bgra.as_mut_ptr(),
        bgra.len(),
      )
    };
    ensure!(ok == 1, "Metal could not render the mesh.");
    Ok(Frame {
      width,
      height,
      bgra,
    })
  }
}

pub(super) fn composite_monitor(frame: &mut Frame, backdrop: Backdrop) -> Option<[f32; 4]> {
  let [w, h] = [frame.width, frame.height];
  let kind = match backdrop {
    Backdrop::Dark => 0,
    Backdrop::Light => 1,
    Backdrop::Checkerboard => 2,
    Backdrop::Alpha => 3,
  };
  let mut bounds = [0; 4];
  assert_eq!(frame.bgra.len(), 4 * w as usize * h as usize);
  // SAFETY: the worker owns an exact BGRA buffer. The function writes
  // four bounds and never retains either pointer.
  unsafe { mesh_monitor(frame.bgra.as_mut_ptr(), w, h, kind, bounds.as_mut_ptr()) };
  let [l, t, r, b] = bounds;
  (l < r && t < b).then(|| {
    [
      l as f32 / w as f32,
      t as f32 / h as f32,
      r as f32 / w as f32,
      b as f32 / h as f32,
    ]
  })
}

pub(super) fn reference(shot: &Shot) -> Result<Vec<u8>> {
  let [w, h] = shot.reference_size;
  let source = shot
    .reference
    .as_ref()
    .context("No original movie linked.")?;
  let file = source
    .resolve()
    .context("Original movie unavailable. Restore the MP4 in the motion folder.")?;
  let path = CString::new(file.as_os_str().as_bytes())?;
  let mut dest = vec![0; w as usize * h as usize * 4 * shot.frames];
  // SAFETY: both buffers live across the call. The decoder checks capacity,
  // row stride, dimensions, timestamps and frame count before success.
  let ok = unsafe {
    mesh_reference(
      path.as_ptr(),
      shot.rate as u32,
      shot.frames as u32,
      w,
      h,
      dest.as_mut_ptr(),
      dest.len(),
    )
  };
  match ok {
    1 => Ok(dest),
    -1 => anyhow::bail!("The original movie must be upright without a rotation tag."),
    -2 => anyhow::bail!("Expected a continuous original at {} fps.", shot.rate),
    -3 => anyhow::bail!("Expected {} frames in the original movie.", shot.frames),
    -4 => anyhow::bail!("Expected a {w} × {h} original movie."),
    _ => anyhow::bail!("Could not decode the original movie."),
  }
}
