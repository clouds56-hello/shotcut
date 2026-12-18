mod audio;
mod music;
mod photo;
pub(crate) use photo::photo;

use crate::library::{Clip, Framing};
pub(crate) use audio::{AudioBuffer, WaveformInput};
use image::{Frame, RgbaImage};
pub(crate) use music::{MusicPlayer, read_music};
use objc2::{
  MainThreadMarker,
  rc::{Retained, autoreleasepool},
  runtime::{AnyObject, ProtocolObject},
};
use objc2_av_foundation::{
  AVAssetImageGenerator, AVAssetTrack, AVMediaTypeVideo, AVMutableVideoComposition,
  AVMutableVideoCompositionInstruction, AVMutableVideoCompositionLayerInstruction, AVPlayerItem,
  AVURLAsset, AVURLAssetPreferPreciseDurationAndTimingKey, AVVideoCompositionLayerInstruction,
};
use objc2_core_foundation::{CGAffineTransform, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
  CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo,
};
use objc2_core_media::{
  CMPersistentTrackID, CMTime, CMTimeFlags, CMTimeMapping, CMTimeRange, CMTimeRoundingMethod,
  kCMTimeZero,
};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, NSURL};
use std::{ffi::CString, fs, ops::Range, os::unix::ffi::OsStrExt, path::Path, ptr::NonNull};

#[derive(Clone)]
pub struct PreparedMedia {
  pub proxy: bool,
  pub start_ms: u64,
  pub end_ms: u64,
  pub aspect_ratio: f32,
  pub dimensions: [u32; 2],
  pub created_ms: Option<i64>,
  pub time_mappings: Vec<CMTimeMapping>,
  asset: Retained<AVURLAsset>,
  composition: Option<VideoComposition>,
}

#[derive(Clone)]
struct VideoComposition {
  track_id: CMPersistentTrackID,
  asset_duration: CMTime,
  frame_duration: CMTime,
  transform: CGAffineTransform,
  render_size: CGSize,
}

impl PreparedMedia {
  #[allow(deprecated)]
  pub fn video_track(&self) -> Option<Retained<AVAssetTrack>> {
    // The video tracks were loaded during background inspection. AVAssetTrack
    // must be obtained again on the thread that will use the sample cursor.
    unsafe {
      self
        .asset
        .tracksWithMediaType(AVMediaTypeVideo?)
        .firstObject()
    }
  }

  pub fn create_item(&self, mtm: MainThreadMarker) -> Retained<AVPlayerItem> {
    // The URL asset is preloaded. Playback state stays on the main thread.
    unsafe {
      let item = AVPlayerItem::playerItemWithAsset(&self.asset, mtm);
      if let Some(settings) = &self.composition {
        item.setVideoComposition(Some(&settings.build()));
      }
      item
    }
  }

  pub const SMALL_TILE: (u32, u32) = (240, 135);
  pub const LARGE_TILE: (u32, u32) = (640, 360);

  pub fn thumbnail(&self, at_ms: u64) -> Option<Frame> {
    self.image_at(at_ms, Self::SMALL_TILE)
  }

  pub fn large_thumbnail(&self, at_ms: u64) -> Option<Frame> {
    self.image_at(at_ms, Self::LARGE_TILE)
  }

  pub fn skim_frame(&self, at_ms: u64) -> Option<Frame> {
    let size = if self.aspect_ratio < 1. {
      (540, 960)
    } else {
      (960, 540)
    };
    self.image_at(at_ms, size)
  }

  // A paused native picture can be magnified far beyond a skim thumbnail.
  // Bound offscreen captures to a 4K long edge even at maximum zoom.
  #[cfg(feature = "visual-tests")]
  pub fn viewer_still(&self, at_ms: u64, projected_extent: u32) -> Option<Frame> {
    let max_edge = projected_extent.clamp(960, 3840);
    self.image_at(at_ms, (max_edge, max_edge))
  }

  /// Decode on a background executor. An absent probe selects the frame at
  /// the cut. A source-time probe selects the sample containing that instant.
  pub fn comparison_frame(
    &self,
    outgoing: bool,
    probe_ms: Option<u64>,
  ) -> Result<(Frame, Range<u64>), String> {
    let bounds = autoreleasepool(|_| self.comparison_bounds(outgoing, probe_ms))
      .ok_or_else(|| "No comparison frame is available at this source time.".to_owned())?;
    let size = if self.aspect_ratio < 1. {
      (900, 1440)
    } else {
      (1440, 900)
    };
    let at = probe_ms.unwrap_or(if outgoing {
      bounds.end - 1
    } else {
      bounds.start
    });
    let image = self
      .image_at(at, size)
      .ok_or_else(|| "Could not decode the comparison frame.".to_owned())?;
    Ok((image, bounds))
  }

  // The synchronous decoder only runs on a background executor.
  #[allow(deprecated)]
  fn image_at(&self, at_ms: u64, size: (u32, u32)) -> Option<Frame> {
    let at_ms = at_ms.clamp(self.start_ms, self.end_ms - 1);
    autoreleasepool(|_| unsafe {
      let generator = AVAssetImageGenerator::assetImageGeneratorWithAsset(&self.asset);
      if let Some(settings) = &self.composition {
        generator.setVideoComposition(Some(&settings.build()));
      } else {
        generator.setAppliesPreferredTrackTransform(true);
      }
      generator.setMaximumSize(CGSize::new(size.0.into(), size.1.into()));
      generator.setRequestedTimeToleranceBefore(kCMTimeZero);
      generator.setRequestedTimeToleranceAfter(kCMTimeZero);
      // Preparation checked that the clip's entire time range fits in i64.
      let time = CMTime::new(at_ms as i64, 1_000);
      let image = generator
        .copyCGImageAtTime_actualTime_error(time, std::ptr::null_mut())
        .ok()?;
      render_frame(&image, size)
    })
  }
}

fn render_frame(image: &CGImage, size: (u32, u32)) -> Option<Frame> {
  let width = CGImage::width(Some(image));
  let height = CGImage::height(Some(image));
  if !(1..=size.0 as usize).contains(&width) || !(1..=size.1 as usize).contains(&height) {
    return None;
  }
  let mut pixels = RgbaImage::new(width as u32, height as u32);
  let space = CGColorSpace::new_device_rgb()?;
  // GPUI's RenderImage interprets frame bytes as BGRA. The context borrows
  // this four-byte pixel buffer only until drawing completes.
  let context = unsafe {
    CGBitmapContextCreate(
      pixels.as_mut_ptr().cast(),
      width,
      height,
      8,
      width * 4,
      Some(&space),
      CGImageByteOrderInfo::Order32Little.0 | CGImageAlphaInfo::PremultipliedFirst.0,
    )?
  };
  let bounds = CGRect::new(CGPoint::default(), CGSize::new(width as f64, height as f64));
  CGContext::draw_image(Some(&context), bounds, Some(image));
  drop(context);
  Some(Frame::new(pixels))
}

impl VideoComposition {
  fn build(&self) -> Retained<AVMutableVideoComposition> {
    // All objects are created and configured on the calling thread. The
    // transform and render size were checked against the source track.
    unsafe {
      let layer = AVMutableVideoCompositionLayerInstruction::videoCompositionLayerInstruction();
      layer.setTrackID(self.track_id);
      layer.setTransform_atTime(self.transform, kCMTimeZero);
      let layer: &AVVideoCompositionLayerInstruction = &layer;

      let instruction = AVMutableVideoCompositionInstruction::videoCompositionInstruction();
      instruction.setTimeRange(CMTimeRange::new(kCMTimeZero, self.asset_duration));
      instruction.setLayerInstructions(&NSArray::from_slice(&[layer]));
      let instructions = NSArray::from_slice(&[ProtocolObject::from_ref(&*instruction)]);

      let composition = AVMutableVideoComposition::videoComposition();
      composition.setRenderSize(self.render_size);
      composition.setFrameDuration(self.frame_duration);
      composition.setSourceTrackIDForFrameTiming(self.track_id);
      composition.setInstructions(&instructions);
      composition
    }
  }
}

/// Only deliberate playback requests may generate a full viewing copy.
/// Indexing and individual thumbnails can sample without a viewing copy.
pub fn preview(root: &Path, path: &Path, clip: Option<&Clip>) -> Result<PreparedMedia, String> {
  match clip {
    Some(c) => prepare_clip(path, c, Some(root)),
    None => prepare_recording(path, Some(root)),
  }
}

pub fn prepare_media(source_dir: &Path, clip: &Clip) -> Result<PreparedMedia, String> {
  prepare_clip(source_dir, clip, None)
}

fn prepare_clip(
  source_dir: &Path,
  clip: &Clip,
  root: Option<&Path>,
) -> Result<PreparedMedia, String> {
  if clip.start_ms >= clip.end_ms || i64::try_from(clip.end_ms).is_err() {
    return Err("The clip time range is invalid.".into());
  }

  let source = fs::canonicalize(clip.media_path(source_dir)?)
    .ok()
    .filter(|path| path.is_file())
    .ok_or_else(|| {
      format!(
        "Source file {} was not found in the selected folder.",
        clip.source_file
      )
    })?;
  open_asset(&source, &clip.source_file, Some(clip), root)
}

/// Open the native track in its own time base, without any clip framing
/// or retained range. Only directory entries selected by the viewer are used.
pub fn prepare_file(path: &Path) -> Result<PreparedMedia, String> {
  prepare_recording(path, None)
}

fn prepare_recording(path: &Path, root: Option<&Path>) -> Result<PreparedMedia, String> {
  let name = path
    .file_name()
    .and_then(|s| s.to_str())
    .ok_or("Invalid media filename.")?;
  if !path.is_file() {
    return Err(format!("Source file {name} is offline."));
  }
  let absolute = std::path::absolute(path).map_err(|e| e.to_string())?;
  open_asset(&absolute, name, None, root)
}

#[allow(deprecated)]
fn open_asset(
  source: &Path,
  name: &str,
  clip: Option<&Clip>,
  root: Option<&Path>,
) -> Result<PreparedMedia, String> {
  autoreleasepool(|_| {
    let asset = precise_asset(&*file_url(source)?);
    if !unsafe { asset.isPlayable() }
      && let Some(path) = root.and_then(|dir| crate::render::proxy::movie(dir, source))
    {
      let mut preview = inspect_asset(precise_asset(&*file_url(&path)?), name, clip)?;
      preview.proxy = true;
      return Ok(preview);
    }
    inspect_asset(asset, name, clip)
  })
}

fn file_url(path: &Path) -> Result<Retained<NSURL>, String> {
  let source = CString::new(path.as_os_str().as_bytes())
    .map_err(|_| "The source path is invalid.".to_string())?;
  // The URL borrows the nul-terminated filesystem path during construction.
  Ok(unsafe {
    NSURL::fileURLWithFileSystemRepresentation_isDirectory_relativeToURL(
      NonNull::from(source.as_c_str()).cast(),
      false,
      None,
    )
  })
}

fn precise_asset(url: &NSURL) -> Retained<AVURLAsset> {
  // Request precise timing for both the video and the independent music track.
  unsafe {
    let precise = NSNumber::numberWithBool(true);
    let options = NSDictionary::<NSString, AnyObject>::from_slices(
      &[AVURLAssetPreferPreciseDurationAndTimingKey],
      &[&precise],
    );
    AVURLAsset::URLAssetWithURL_options(url, Some(&options))
  }
}

// The synchronous AVFoundation metadata getters are used only on the background executor.
#[allow(deprecated)]
fn inspect_asset(
  asset: Retained<AVURLAsset>,
  name: &str,
  clip: Option<&Clip>,
) -> Result<PreparedMedia, String> {
  unsafe {
    if !asset.isPlayable() {
      return Err(format!("macOS could not play source file {name}."));
    }
    let video_type =
      AVMediaTypeVideo.ok_or_else(|| "The video media type is unavailable.".to_string())?;
    let track = asset
      .tracksWithMediaType(video_type)
      .firstObject()
      .ok_or_else(|| format!("Source file {name} has no video track."))?;
    let asset_duration = asset.duration();
    let track_range = track.timeRange();
    let track_start = time_in_ms(
      track_range.start,
      CMTimeRoundingMethod::RoundTowardPositiveInfinity,
    );
    let track_end = time_in_ms(track_range.end(), CMTimeRoundingMethod::RoundTowardZero);
    let source_end = time_in_ms(asset_duration, CMTimeRoundingMethod::RoundTowardZero);
    let (Some(video_start), Some(video_end), Some(source_end)) =
      (track_start, track_end, source_end)
    else {
      return Err("Could not read the source video duration.".into());
    };
    let video_start = video_start.max(0) as u64;
    let video_end = video_end.min(source_end).max(0) as u64;
    let frame_duration = track.minFrameDuration();
    let frame_ms = time_in_ms(
      frame_duration,
      CMTimeRoundingMethod::RoundTowardPositiveInfinity,
    )
    .filter(|ms| *ms > 0);
    let frame_duration = if frame_ms.is_some() {
      frame_duration
    } else {
      CMTime::new(1, 30)
    };

    // Accept timestamps rounded at the source's edges by at most one frame.
    let tolerance = frame_ms.unwrap_or(34) as u64;
    let requested = clip.map_or(video_start..video_end, |c| c.start_ms..c.end_ms);
    let start_ms = requested.start.max(video_start);
    let end_ms = requested.end.min(video_end);
    if start_ms >= end_ms
      || start_ms - requested.start > tolerance
      || requested.end - end_ms > tolerance
    {
      return Err("The requested time range is outside the source video.".into());
    }

    let framing = clip
      .and_then(|c| c.framing.as_ref())
      .filter(|framing| framing.rotation_degrees.is_some() || framing.landscape_crop.is_some());
    let (transform, render_size) =
      video_framing(track.naturalSize(), track.preferredTransform(), framing)?;
    let composition = framing.map(|_| VideoComposition {
      track_id: track.trackID(),
      asset_duration,
      frame_duration,
      transform,
      render_size,
    });
    // The cursor reads media sample timestamps. Keep the track edits that
    // translate them to the asset timeline used by playback and clip files.
    let segments = track.segments();
    let time_mappings = (0..segments.count())
      .map(|index| segments.objectAtIndex(index))
      .filter(|segment| !segment.isEmpty())
      .map(|segment| segment.timeMapping())
      .collect();
    // Use the recording's embedded creation time. Folder timestamps
    // change when footage moves between cards, disks and backups.
    let created_ms = if clip.is_none() {
      asset
        .creationDate()
        .and_then(|item| item.dateValue())
        .map(|date| date.timeIntervalSince1970() * 1000.)
        .filter(|ms| ms.is_finite())
        .map(|ms| ms.round() as i64)
    } else {
      None
    };
    Ok(PreparedMedia {
      proxy: false,
      created_ms,
      start_ms,
      end_ms,
      aspect_ratio: (render_size.width / render_size.height) as f32,
      dimensions: [
        render_size.width.round() as u32,
        render_size.height.round() as u32,
      ],
      time_mappings,
      asset,
      composition,
    })
  }
}

fn time_in_ms(time: CMTime, rounding: CMTimeRoundingMethod) -> Option<i64> {
  if !time.flags.contains(CMTimeFlags::Valid)
    || time.flags.intersects(CMTimeFlags::ImpliedValueFlagsMask)
    || time.timescale <= 0
    || time.epoch != 0
  {
    return None;
  }
  let scaled = unsafe { time.convert_scale(1000, rounding) };
  (scaled.flags.contains(CMTimeFlags::Valid)
    && !scaled.flags.intersects(CMTimeFlags::ImpliedValueFlagsMask)
    && scaled.timescale == 1000)
    .then_some(scaled.value)
}

fn video_framing(
  size: CGSize,
  preferred: CGAffineTransform,
  framing: Option<&Framing>,
) -> Result<(CGAffineTransform, CGSize), String> {
  let mut transform = match framing
    .and_then(|f| f.rotation_degrees)
    .map(|angle| angle.rem_euclid(360))
  {
    None => preferred,
    Some(angle) => {
      let (a, b) = match angle {
        0 => (1.0, 0.0),
        90 => (0.0, 1.0),
        180 => (-1.0, 0.0),
        270 => (0.0, -1.0),
        _ => return Err("Rotation must be in 90-degree steps.".into()),
      };
      CGAffineTransform {
        a,
        b,
        c: -b,
        d: a,
        tx: 0.0,
        ty: 0.0,
      }
    }
  };
  // AVFoundation uses a top-left origin. Normalize the transformed video to that origin
  // before applying crop offsets in the display orientation.
  let mut x_min: f64 = 0.0;
  let mut x_max: f64 = 0.0;
  let mut y_min: f64 = 0.0;
  let mut y_max: f64 = 0.0;
  if ![size.width, size.height]
    .into_iter()
    .all(|side| side.is_finite() && side > 0.0)
  {
    return Err("The source video has invalid dimensions.".into());
  }
  for (x, y) in [
    (size.width, 0.0),
    (0.0, size.height),
    (size.width, size.height),
  ] {
    let x_offset = transform.a * x + transform.c * y;
    let y_offset = transform.b * x + transform.d * y;
    if !x_offset.is_finite() || !y_offset.is_finite() {
      return Err("The source video has an invalid rotation.".into());
    }
    x_min = x_min.min(x_offset);
    x_max = x_max.max(x_offset);
    y_min = y_min.min(y_offset);
    y_max = y_max.max(y_offset);
  }
  transform.tx = -x_min;
  transform.ty = -y_min;
  let mut render_size = CGSize::new((x_max - x_min).round(), (y_max - y_min).round());
  if render_size.width < 1.0 || render_size.height < 1.0 {
    return Err("The display orientation has invalid dimensions.".into());
  }
  if let Some(crop) = framing.and_then(|f| f.landscape_crop.as_ref()) {
    let x = f64::from(crop.x);
    let y = f64::from(crop.y);
    let width = f64::from(crop.width);
    let height = f64::from(crop.height);
    if width == 0.0
      || height == 0.0
      || x + width > render_size.width
      || y + height > render_size.height
    {
      return Err("The crop extends outside the oriented video frame.".into());
    }
    transform.tx -= x;
    transform.ty -= y;
    render_size = CGSize::new(width, height);
  }
  Ok((transform, render_size))
}
