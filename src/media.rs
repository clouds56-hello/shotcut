use crate::library::{Clip, Framing};
use objc2::{
  MainThreadMarker,
  rc::{Retained, autoreleasepool},
  runtime::{AnyObject, ProtocolObject},
};
use objc2_av_foundation::{
  AVMediaTypeVideo, AVMutableVideoComposition, AVMutableVideoCompositionInstruction,
  AVMutableVideoCompositionLayerInstruction, AVPlayerItem, AVURLAsset,
  AVURLAssetPreferPreciseDurationAndTimingKey, AVVideoCompositionLayerInstruction,
};
use objc2_core_foundation::{CGAffineTransform, CGSize};
use objc2_core_media::{
  CMPersistentTrackID, CMTime, CMTimeFlags, CMTimeRange, CMTimeRoundingMethod, kCMTimeZero,
};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, NSURL};
use std::{ffi::CString, fs, os::unix::ffi::OsStrExt, path::Path, ptr::NonNull};

pub struct PreparedMedia {
  pub start_ms: u64,
  pub end_ms: u64,
  asset: Retained<AVURLAsset>,
  composition: Option<VideoComposition>,
}

struct VideoComposition {
  track_id: CMPersistentTrackID,
  asset_duration: CMTime,
  frame_duration: CMTime,
  transform: CGAffineTransform,
  render_size: CGSize,
}

impl PreparedMedia {
  pub fn create_item(&self, mtm: MainThreadMarker) -> Retained<AVPlayerItem> {
    // The URL asset is preloaded. Playback state and composition stay on the main thread.
    unsafe {
      let item = AVPlayerItem::playerItemWithAsset(&self.asset, mtm);
      if let Some(settings) = &self.composition {
        let layer = AVMutableVideoCompositionLayerInstruction::videoCompositionLayerInstruction();
        layer.setTrackID(settings.track_id);
        layer.setTransform_atTime(settings.transform, kCMTimeZero);
        let layer: &AVVideoCompositionLayerInstruction = &layer;

        let instruction = AVMutableVideoCompositionInstruction::videoCompositionInstruction();
        instruction.setTimeRange(CMTimeRange::new(kCMTimeZero, settings.asset_duration));
        instruction.setLayerInstructions(&NSArray::from_slice(&[layer]));
        let instructions = NSArray::from_slice(&[ProtocolObject::from_ref(&*instruction)]);

        let composition = AVMutableVideoComposition::videoComposition();
        composition.setRenderSize(settings.render_size);
        composition.setFrameDuration(settings.frame_duration);
        composition.setSourceTrackIDForFrameTiming(settings.track_id);
        composition.setInstructions(&instructions);
        item.setVideoComposition(Some(&composition));
      }
      item
    }
  }
}

pub fn prepare_media(source_dir: &Path, clip: &Clip) -> Result<PreparedMedia, String> {
  if clip.start_ms >= clip.end_ms || i64::try_from(clip.end_ms).is_err() {
    return Err("The clip time range is invalid.".into());
  }

  let source = fs::canonicalize(source_dir.join(clip.source_basename()?))
    .ok()
    .filter(|path| path.is_file())
    .ok_or_else(|| {
      format!(
        "Source file {} was not found in the selected folder.",
        clip.source_file
      )
    })?;
  let source = CString::new(source.as_os_str().as_bytes())
    .map_err(|_| "The source path is invalid.".to_string())?;

  autoreleasepool(|_| inspect_asset(&source, clip))
}

// The synchronous AVFoundation metadata getters are used only on the background executor.
#[allow(deprecated)]
fn inspect_asset(source: &CString, clip: &Clip) -> Result<PreparedMedia, String> {
  // The URL borrows a live nul-terminated filesystem path during construction. Its options
  // dictionary holds Foundation objects, including the boolean requested by AVFoundation.
  unsafe {
    let file_url = NSURL::fileURLWithFileSystemRepresentation_isDirectory_relativeToURL(
      NonNull::from(source.as_c_str()).cast(),
      false,
      None,
    );
    let precise = NSNumber::numberWithBool(true);
    let options = NSDictionary::<NSString, AnyObject>::from_slices(
      &[AVURLAssetPreferPreciseDurationAndTimingKey],
      &[&precise],
    );
    let asset = AVURLAsset::URLAssetWithURL_options(&file_url, Some(&options));
    if !asset.isPlayable() {
      return Err(format!(
        "macOS could not play source file {}.",
        clip.source_file
      ));
    }
    let video_type =
      AVMediaTypeVideo.ok_or_else(|| "The video media type is unavailable.".to_string())?;
    let track = asset
      .tracksWithMediaType(video_type)
      .firstObject()
      .ok_or_else(|| format!("Source file {} has no video track.", clip.source_file))?;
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
    let start_ms = clip.start_ms.max(video_start);
    let end_ms = clip.end_ms.min(video_end);
    if start_ms >= end_ms
      || start_ms - clip.start_ms > tolerance
      || clip.end_ms - end_ms > tolerance
    {
      return Err("The clip time range is outside the source video.".into());
    }

    let composition = clip
      .framing
      .as_ref()
      .filter(|framing| framing.rotation_degrees.is_some() || framing.landscape_crop.is_some())
      .map(|framing| {
        let size = track.naturalSize();
        let preferred = track.preferredTransform();
        let (transform, render_size) = video_framing(size, preferred, framing)?;
        Ok::<_, String>(VideoComposition {
          track_id: track.trackID(),
          asset_duration,
          frame_duration,
          transform,
          render_size,
        })
      })
      .transpose()?;
    Ok(PreparedMedia {
      start_ms,
      end_ms,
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
  framing: &Framing,
) -> Result<(CGAffineTransform, CGSize), String> {
  let mut transform = match framing.rotation_degrees.map(|angle| angle.rem_euclid(360)) {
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
  if let Some(crop) = &framing.landscape_crop {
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
