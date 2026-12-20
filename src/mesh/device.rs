use super::*;
mod artwork;
use crate::render::Frame;
pub(super) use artwork::Atlas;
use std::{
  collections::HashMap,
  ffi::{CString, c_char, c_void},
  os::unix::ffi::OsStrExt,
  ptr::NonNull,
};
#[repr(u32)]
enum Blend {
  Normal,
  Screen,
  Part,
  Overlap,
}

enum Pass {
  Picture,
  Pick([u32; 2]),
  Part(usize),
}

#[repr(C)]
struct Packet {
  texture: u32,
  first: u32,
  count: u32,
  mode: Blend,
  opacity: f32,
  wire: f32,
  gain: [f32; 3],
}
const _: () = assert!(size_of::<Packet>() == 36);

unsafe extern "C" {
  fn mesh_create(source: *const u8, length: usize, w: u32, h: u32) -> *mut c_void;
  fn mesh_release(object: *mut c_void);
  fn mesh_texture_bytes(object: *mut c_void) -> usize;
  fn mesh_upload(object: *mut c_void, pixels: *const u8, length: usize, w: u32, h: u32) -> i32;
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
  fn mesh_highlight(pixels: *mut u8, matte: *const u8, w: u32, h: u32, areas: *mut u64);
}

#[derive(Clone, Copy, Debug)]
pub struct Highlight {
  pub slot: usize,
  pub total: u64,
  pub exposed: u64,
}

impl Highlight {
  pub fn overlap(&self) -> Option<f64> {
    (self.total > 0).then(|| (self.total - self.exposed) as f64 / self.total as f64)
  }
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
  pub(super) fn texture_bytes(&self) -> usize {
    // SAFETY: the worker owns this live renderer for the entire read.
    unsafe { mesh_texture_bytes(self.handle.as_ptr()) }
  }

  pub fn load(shot: &Shot) -> Result<Self> {
    Self::with_size(shot, shot.reference_size, None)
  }

  pub(super) fn prepared(shot: &Shot, atlas: Atlas) -> Result<Self> {
    Self::with_size(shot, shot.reference_size, Some(atlas))
  }

  pub fn preview(shot: &Shot) -> Result<Self> {
    Self::with_size(shot, shot.preview_size(), None)
  }

  fn with_size(shot: &Shot, [w, h]: [u32; 2], mut atlas: Option<Atlas>) -> Result<Self> {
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
      let bytes = match atlas.as_mut().and_then(|a| a.take(&l.file)) {
        Some(pixels) => pixels,
        None => artwork::decode(l)?,
      };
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
    self.rasterize(shot, draw, animated, Pass::Picture)
  }

  // A separate pass keeps the diagnostic out of artwork bounds, the
  // reference picture, picking, pinned placements and exports.
  pub(super) fn highlight(
    &mut self,
    shot: &Shot,
    draw: &Draw,
    slot: usize,
    monitor: &mut Frame,
  ) -> Result<Highlight> {
    self.measure(shot, draw, slot, Some(monitor))
  }

  /// A null monitor asks the native pass for the same matte totals without a tint.
  pub(super) fn measure(
    &mut self,
    shot: &Shot,
    draw: &Draw,
    slot: usize,
    monitor: Option<&mut Frame>,
  ) -> Result<Highlight> {
    let mut areas = [0; 2];
    let [width, height] = self.size;
    if shot.layers[slot].active(slot, draw) {
      let matte = self.rasterize(shot, draw, true, Pass::Part(slot))?;
      let tint = if let Some(monitor) = monitor {
        ensure!(
          [monitor.width, monitor.height] == self.size && monitor.bgra.len() == matte.bgra.len(),
          "Mismatched motion monitor."
        );
        monitor.bgra.as_mut_ptr()
      } else {
        std::ptr::null_mut()
      };
      // SAFETY: rasterize owns a full BGRA image. tint is either null or
      // a distinct buffer of the same size. The call writes two totals.
      unsafe { mesh_highlight(tint, matte.bgra.as_ptr(), width, height, areas.as_mut_ptr()) };
    }
    let [total, exposed] = areas;
    Ok(Highlight {
      slot,
      total,
      exposed,
    })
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
    let samples = self.rasterize(shot, draw, true, Pass::Pick(pixel))?;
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

  fn rasterize(&mut self, shot: &Shot, draw: &Draw, animated: bool, pass: Pass) -> Result<Frame> {
    let sample = match pass {
      Pass::Pick(pixel) => Some(pixel),
      _ => None,
    };
    let wire = matches!(pass, Pass::Picture)
      && animated
      && draw.wire
      && shot.has_grid()
      && draw.backdrop != Backdrop::Alpha;
    let mut vertices = Vec::new();
    let mut layers = Vec::new();
    for (slot, l) in Self::active(shot, draw) {
      let mode = match pass {
        Pass::Part(selected) if selected == slot => Blend::Part,
        Pass::Part(_) if layers.is_empty() => continue,
        Pass::Part(_) => Blend::Overlap,
        _ if l.screen => Blend::Screen,
        _ => Blend::Normal,
      };
      let opacity = l.key(draw.frame).opacity;
      let first = vertices.len() as u32;
      l.vertices(shot, draw, animated, &mut vertices);
      layers.push(Packet {
        texture: self.textures[slot],
        first,
        count: vertices.len() as u32 - first,
        mode,
        opacity,
        gain: l.rgb_gain(shot, draw.frame, &draw.strengths),
        wire: if wire && l.grid().is_some() { 0.77 } else { 0. },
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
    let sigma = if wire || !matches!(pass, Pass::Picture) {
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
